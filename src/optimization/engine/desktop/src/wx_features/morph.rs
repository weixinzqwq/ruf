use ruffle_core::wx_observer::{ModelRef, MorphRuleSnapshot, publish_morph_rules};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const LIMIT: usize = 500;
#[derive(Clone, Default)]
struct Rule {
    note: String,
    backpack: Option<ModelRef>,
    fight: Option<ModelRef>,
    portrait: Option<ModelRef>,
}
#[derive(Clone, Default)]
struct Rules {
    revision: u64,
    enabled: bool,
    enemy: bool,
    rows: BTreeMap<u32, Rule>,
}

fn id(v: &Value) -> Result<Option<u32>, String> {
    if v.is_null() || v.as_str().is_some_and(|s| matches!(s.trim(), "" | "/")) {
        return Ok(None);
    }
    let n = v
        .as_u64()
        .or_else(|| v.as_str()?.trim().parse::<u64>().ok())
        .filter(|n| (1..=i32::MAX as u64).contains(n))
        .ok_or("InvalidArguments: invalid asset ID")?;
    Ok(Some(n as u32))
}
fn model(v: &Value) -> Result<Option<ModelRef>, String> {
    if let Some(s) = v.as_str() {
        return match s.trim_ascii() {
            "" | "/" => Ok(None),
            raw => ModelRef::parse(raw).map(Some),
        };
    }
    id(v).map(|n| n.map(ModelRef::Aola))
}
impl Rules {
    fn parse(p: &Value, revision: u64) -> Result<Self, String> {
        let rules = p.get("rules").ok_or("InvalidArguments: rules")?;
        let rows = rules
            .as_array()
            .or_else(|| rules.get("skins")?.as_array())
            .filter(|a| a.len() <= LIMIT)
            .ok_or("InvalidArguments: expected up to 500 rules")?;
        let mut result = Self {
            revision,
            enabled: p["enabled"].as_bool().ok_or("InvalidArguments: enabled")?,
            enemy: p["enemy"].as_bool().ok_or("InvalidArguments: enemy")?,
            rows: BTreeMap::new(),
        };
        for (i, row) in rows.iter().enumerate() {
            let source = id(&row["originalId"])?
                .ok_or_else(|| format!("InvalidArguments: missing originalId at row {}", i + 1))?;
            let note = row
                .get("remark")
                .map(|v| v.as_str().ok_or("InvalidArguments: remark"))
                .transpose()?
                .unwrap_or("");
            if note.chars().count() > 128 {
                return Err("InvalidArguments: remark length".into());
            }
            let rule = Rule {
                note: note.into(),
                backpack: model(&row["backpackId"])?,
                fight: model(&row["fightId"])?,
                portrait: model(&row["spskiId"])?,
            };
            if result.rows.insert(source, rule).is_some() {
                return Err(format!("InvalidArguments: duplicate originalId {source}"));
            }
        }
        Ok(result)
    }
    fn file(&self) -> Value {
        let model = |v: &Option<ModelRef>| v.as_ref().map(ModelRef::canonical).unwrap_or_else(|| "/".into());
        let rules = self
            .rows
            .iter()
            .map(|(k, r)| {
                json!({"originalId":k.to_string(),"backpackId":model(&r.backpack),
            "fightId":model(&r.fight),"spskiId":model(&r.portrait),"remark":r.note})
            })
            .collect::<Vec<_>>();
        json!({"schemaVersion":2,"revision":self.revision,"rules":rules,"enabled":self.enabled,"enemy":self.enemy})
    }
}

struct State {
    desired: Arc<Rules>,
    battle_rules: Arc<Rules>,
    in_battle: bool,
    battle_id: Option<u64>,
    stage: &'static str,
    error: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            desired: Default::default(),
            battle_rules: Default::default(),
            in_battle: false,
            battle_id: None,
            stage: "loading",
            error: None,
        }
    }
}
impl State {
    fn publish(&mut self, r: Rules) {
        self.desired = Arc::new(r);
        if !self.in_battle {
            self.battle_rules = self.desired.clone();
        }
        self.stage = "ready";
        self.error = None;
    }
    fn boundary(&mut self, in_battle: bool) {
        self.in_battle = in_battle;
        self.battle_rules = self.desired.clone();
        if !in_battle {
            self.battle_id = None;
        }
    }
    fn rule_snapshot(&self) -> MorphRuleSnapshot {
        let mappings = |rules: &Rules, target: fn(&Rule) -> Option<u32>| {
            rules
                .rows
                .iter()
                .filter(|_| rules.enabled)
                .filter_map(|(&source, rule)| {
                    target(rule).filter(|&id| id != source).map(|id| (source, id))
                })
                .collect()
        };
        let spine = |rules: &Rules, target: fn(&Rule) -> Option<&ModelRef>| {
            rules.rows.iter().filter(|_| rules.enabled).filter_map(|(&source, row)| {
                target(row).filter(|m| m.aola_id() != Some(source)).map(|m| (source, m.clone()))
            }).collect()
        };
        MorphRuleSnapshot {
            enabled: self.desired.enabled,
            revision: self.desired.revision,
            enemy_enabled: self.battle_rules.enabled && self.battle_rules.enemy,
            backpack_map: mappings(&self.desired, |r| r.backpack.as_ref().and_then(ModelRef::aola_id)),
            battle_map: mappings(&self.battle_rules, |r| r.fight.as_ref().and_then(ModelRef::aola_id)),
            head_icon_map: mappings(&self.battle_rules, |r| r.fight.as_ref().or(r.backpack.as_ref()).and_then(ModelRef::aola_id)),
            spine_backpack_map: spine(&self.desired, |r| r.backpack.as_ref()),
            spine_battle_map: spine(&self.battle_rules, |r| r.fight.as_ref()),
            custom_poster_map: spine(&self.desired, |r| r.portrait.as_ref().filter(|m| !m.is_aola())),
            poster_map: self.desired.rows.iter()
                .filter(|_| self.desired.enabled)
                .filter_map(|(&source, row)| row.portrait.as_ref().and_then(ModelRef::aola_id).map(|skin| (source, skin)))
                .collect(),
        }
    }

    fn snapshot(&self) -> Value {
        let mut result = self.desired.file();
        let o = result.as_object_mut().unwrap();
        o.insert("activeRevision".into(), json!(self.battle_rules.revision));
        o.insert("battleBound".into(), json!(self.in_battle));
        o.insert("battleId".into(), json!(self.battle_id));
        o.insert("stage".into(), json!(self.stage));
        o.insert("error".into(), json!(self.error));
        result
    }
}

static CURRENT: OnceLock<Mutex<State>> = OnceLock::new();
fn state() -> &'static Mutex<State> {
    CURRENT.get_or_init(Default::default)
}
pub(super) fn session() {
    let mut s = state().lock().unwrap();
    let was_in_battle = s.in_battle;
    s.boundary(false);
    publish_morph_rules(s.rule_snapshot());
    if was_in_battle { ruffle_core::aola_h5_pet::on_battle_exit(); }
}
pub(super) fn battle(enter: bool, id: u64) {
    let mut s = state().lock().unwrap();
    if s.in_battle == enter && s.battle_id == enter.then_some(id) { return; }
    s.boundary(enter);
    s.battle_id = enter.then_some(id);
    publish_morph_rules(s.rule_snapshot());
    if enter { ruffle_core::aola_h5_pet::on_battle_enter(); }
    else { ruffle_core::aola_h5_pet::on_battle_exit(); }
}

fn load(root: &Path) -> Result<Rules, String> {
    let file = match fs::File::open(root.join("morph.json")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Rules::default()),
        other => other.map_err(|e| e.to_string())?,
    };
    let mut data = Vec::new();
    file.take(1_048_577)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() > 1_048_576 {
        return Err("InvalidArguments: morph file size".into());
    }
    let v: Value = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    if !matches!(v["schemaVersion"].as_u64(), Some(1 | 2)) {
        return Err("InvalidArguments: morph file version".into());
    }
    Rules::parse(
        &v,
        v["revision"].as_u64().ok_or("InvalidArguments: revision")?,
    )
}
fn persist(root: &Path, r: &Rules) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("morph.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock().map_err(|_| "Busy: morph rules")?;
    if load(root)?.revision.checked_add(1) != Some(r.revision) {
        return Err("StaleContext: morph revision".into());
    }
    let tmp = root.join(format!("morph-{}.tmp", std::process::id()));
    let path = root.join("morph.json");
    let write = || -> io::Result<()> {
        let mut f = fs::File::create(&tmp)?;
        serde_json::to_writer_pretty(&mut f, &r.file())?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        drop(f);
        if path.exists() {
            fs::copy(&path, root.join("morph.previous.json"))?;
        }
        fs::rename(&tmp, &path)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.map_err(|e| e.to_string())
}
fn finish(result: Result<Rules, String>) {
    let mut s = state().lock().unwrap();
    match result {
        Ok(r) => {
            s.publish(r);
            publish_morph_rules(s.rule_snapshot());
        }
        Err(e) => {
            s.stage = "failed";
            s.error = Some(e);
        }
    }
}
pub(super) fn init(root: PathBuf) {
    std::thread::spawn(move || finish(load(&root)));
}
fn models_dir(root: &Path) -> PathBuf {
    root.parent().unwrap_or(root).join("models")
}

fn has_spine(dir: &Path) -> bool {
    let Ok(entries) = dir.read_dir() else { return false };
    let (mut json, mut atlas) = (false, false);
    for file in entries.flatten().filter(|e| e.file_type().is_ok_and(|ty| ty.is_file())) {
        let name = file.file_name().to_string_lossy().to_ascii_lowercase();
        json |= name.ends_with(".json") && name != "meta.json";
        atlas |= name.ends_with(".atlas");
        if json && atlas { return true; }
    }
    false
}

fn model_entry(root: &Path, source: &str, id: &str) -> Option<Value> {
    let bare = format!("{source}:{id}");
    let mut backpack = Vec::new();
    let mut battle = Vec::new();
    let mut poster = Vec::new();
    for entry in root.read_dir().ok()?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let stem = if entry.file_type().ok()?.is_dir() { name }
            else if let Some((stem, "png" | "jpg" | "jpeg")) = name.rsplit_once('.') { stem } else { continue };
        let (slot, variant) = stem.split_once('@').map_or((stem,None), |(s,v)| (s,Some(v)));
        let options = match slot { "backpack" => &mut backpack, "battle" => &mut battle, "poster" => &mut poster, _ => continue };
        if let Ok(model) = ModelRef::external(source, id, variant) && if slot == "poster" { ruffle_frontend_utils::backends::navigator::has_local_poster(root, stem) } else { has_spine(&entry.path()) } {
            options.push(model.canonical());
        }
    }
    if backpack.is_empty() && battle.is_empty() && poster.is_empty() { return None; }
    let mut bytes = Vec::new();
    let meta: Value = fs::File::open(root.join("meta.json")).ok()
        .and_then(|f| f.take(65537).read_to_end(&mut bytes).ok())
        .filter(|n| *n <= 65536).and_then(|_| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    for (list, field) in [(&mut backpack,"defaultBackpackVariant"), (&mut battle,"defaultBattleVariant"), (&mut poster,"defaultPosterVariant")] {
        if let Some(v) = meta[field].as_str() && list.contains(&format!("{bare}@{v}")) {
            list.push(bare.clone());
        }
        list.sort();
        list.dedup();
    }
    Some(json!({"source":source, "id":id, "name":meta["name"].as_str().unwrap_or(id), "backpack":backpack, "battle":battle, "poster":poster}))
}

fn list_models(dir: &Path) -> Result<Value, String> {
    let mut models = BTreeMap::new();
    let mut scanned = 0;
    match dir.read_dir() {
        Ok(sources) => 'sources: for source in sources.flatten().filter(|e| e.file_type().is_ok_and(|ty| ty.is_dir())) {
            let Ok(name) = source.file_name().into_string() else { continue };
            if ModelRef::external(&name, "0", None).is_err() { continue; }
            let Ok(ids) = source.path().read_dir() else { continue };
            for entry in ids.flatten().filter(|e| e.file_type().is_ok_and(|ty| ty.is_dir())) {
                let Ok(id) = entry.file_name().into_string() else { continue };
                if ModelRef::external(&name, &id, None).is_err() { continue; }
                scanned += 1;
                if let Some(model) = model_entry(&entry.path(), &name, &id) {
                    models.insert((name.clone(), id), model);
                }
                if scanned == LIMIT { break 'sources; }
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.to_string()),
    }
    Ok(json!({"root":dir.to_string_lossy(), "models":models.into_values().collect::<Vec<_>>() }))
}

fn import_poster(dir: &Path, payload: &Value) -> Result<Value, String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use image::{ImageFormat, ImageReader};
    const LIMIT_BYTES: usize = 24 * 1024 * 1024;
    let target = ModelRef::parse(payload["target"].as_str().ok_or("Missing poster target")?)?;
    let ModelRef::External { source, id, variant } = &target else { return Err("Expected an external poster target".into()) };
    let encoded = payload["pngBase64"].as_str().ok_or("Missing PNG")?;
    if encoded.len() > LIMIT_BYTES / 3 * 4 { return Err("PNG exceeds 24 MiB".into()); }
    let bytes = STANDARD.decode(encoded).map_err(|e| e.to_string())?;
    let (w, h) = ImageReader::with_format(io::Cursor::new(&bytes), ImageFormat::Png)
        .into_dimensions().map_err(|e| e.to_string())?;
    if !(1..=8192).contains(&w) || !(1..=8192).contains(&h) { return Err("Invalid poster dimensions".into()); }
    image::load_from_memory_with_format(&bytes, ImageFormat::Png).map_err(|e| e.to_string())?;
    let root = dir.join(source).join(id);
    let stem = variant.as_ref().map_or_else(|| "poster".into(), |v| format!("poster@{v}"));
    let default = payload["default"].as_bool().unwrap_or(false);
    if default && variant.is_none() { return Err("A default variant requires @variant".into()); }
    let install = || -> io::Result<()> {
        fs::create_dir_all(&root)?;
        // The staging CLI takes the same per-model lock before touching slot or root metadata.
        let lock = root.join(".stage-lock");
        fs::create_dir(&lock)?;
        let result = (|| {
            if has_spine(&root.join(&stem)) {
                return Err(io::Error::other("This target contains a Spine poster. Choose another variant."));
            }
            let meta_path = root.join("meta.json");
            let mut meta: serde_json::Map<String, Value> = match fs::File::open(&meta_path) {
                Ok(f) => serde_json::from_reader(f.take(65537))?,
                Err(e) if e.kind() == io::ErrorKind::NotFound => Default::default(),
                Err(e) => return Err(e),
            };
            if let Some(name) = payload["name"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                meta.insert("name".into(), json!(name));
            }
            if default { meta.insert("defaultPosterVariant".into(), json!(variant)); }
            let meta_bytes = serde_json::to_vec_pretty(&meta)?;
            if meta_bytes.len() > 65536 { return Err(io::Error::other("Model metadata exceeds 64 KiB")); }
            fs::write(lock.join("meta.json"), meta_bytes)?;
            fs::write(lock.join("image"), bytes)?;
            let dest = root.join(format!("{stem}.png"));
            if dest.exists() { fs::copy(&dest, lock.join("previous"))?; }
            fs::rename(lock.join("image"), &dest)?;
            if let Err(e) = fs::rename(lock.join("meta.json"), meta_path) {
                if lock.join("previous").exists() { fs::rename(lock.join("previous"), dest)?; }
                else { fs::remove_file(dest)?; }
                return Err(e);
            }
            for ext in ["jpg", "jpeg"] {
                match fs::remove_file(root.join(format!("{stem}.{ext}"))) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => (),
                }
            }
            Ok(())
        })();
        let cleanup = fs::remove_dir_all(lock);
        result.and(cleanup)
    };
    install().map_err(|e| e.to_string())?;
    ruffle_core::aola_h5_pet::bump_morph_epoch();
    let mut result = list_models(dir)?;
    result["installed"] = json!(target.canonical());
    Ok(result)
}

fn open_models(dir: &Path) -> Result<Value, String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    std::process::Command::new("explorer.exe").arg(dir).spawn().map_err(|e| e.to_string())?;
    Ok(json!({"opened":true,"root":dir.to_string_lossy()}))
}

pub(super) fn command(root: &Path, name: &str, p: &Value) -> Option<Result<Value, String>> {
    match name {
        "morph.models.list" => Some(list_models(&models_dir(root))),
        "morph.models.importPoster" => Some(import_poster(&models_dir(root), p)),
        "morph.models.openDir" => Some(open_models(&models_dir(root))),
        "morph.rules.read" => Some(Ok(state().lock().unwrap().snapshot())),
        "morph.rules.replace" | "morph.restore" => Some(change(root, name, p)),
        _ => None,
    }
}
fn change(root: &Path, name: &str, p: &Value) -> Result<Value, String> {
    let mut s = state().lock().unwrap();
    if matches!(s.stage, "loading" | "saving") {
        return Err("Busy: morph rules".into());
    }
    if p["expectedRevision"].as_u64() != Some(s.desired.revision) {
        return Err("StaleContext: morph revision".into());
    }
    let rev = s
        .desired
        .revision
        .checked_add(1)
        .ok_or("InvalidArguments: revision")?;
    let next = if name == "morph.restore" {
        let mut r = (*s.desired).clone();
        r.enabled = false;
        r.revision = rev;
        r
    } else {
        Rules::parse(p, rev)?
    };
    s.stage = "saving";
    let pending = s.snapshot();
    drop(s);
    let root = root.to_owned();
    std::thread::spawn(move || {
        let result = persist(&root, &next).map(|()| next);
        if result
            .as_ref()
            .err()
            .is_some_and(|e| e.starts_with("StaleContext"))
            && let Ok(latest) = load(&root)
        {
            finish(Ok(latest));
        }
        finish(result)
    });
    Ok(pending)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aola_wx_morph_keeps_identity_and_battle_binding() {
        let p = json!({"enabled":true,"enemy":true,"rules":{"skins":[
            {"originalId":"4","fightId":7,"backpackId":12,"spskiId":45},
            {"originalId":7,"fightId":"9"},
            {"originalId":8,"backpackId":10,"spskiId":8}
        ]}});
        let mut s = State::default();
        s.publish(Rules::parse(&p, 1).unwrap());
        s.boundary(true);

        let active = s.rule_snapshot();
        assert!(active.enabled);
        assert!(active.enemy_enabled);
        assert_eq!(active.battle_map.get(&4), Some(&7));
        assert_eq!(active.head_icon_map.get(&4), Some(&7));
        assert_eq!(active.head_icon_map.get(&8), Some(&10));
        assert_eq!(active.backpack_map.get(&4), Some(&12));
        assert_eq!(active.poster_map.get(&4), Some(&45));
        assert_eq!(active.poster_map.get(&8), Some(&8));

        s.publish(Rules {
            revision: 2,
            ..Default::default()
        });
        let restored = s.rule_snapshot();
        assert_eq!(restored.revision, 2);
        assert!(!restored.enabled);
        assert!(restored.enemy_enabled);
        assert_eq!(restored.battle_map.get(&4), Some(&7));
        assert_eq!(restored.head_icon_map.get(&8), Some(&10));
        assert!(restored.backpack_map.is_empty());
        assert!(restored.poster_map.is_empty());

        s.boundary(false);
        assert!(s.rule_snapshot().battle_map.is_empty());
        assert!(s.rule_snapshot().head_icon_map.is_empty());
        assert!(!s.rule_snapshot().enemy_enabled);
        let mut invalid = p;
        invalid["rules"]["skins"][1]["originalId"] = json!("4");
        assert!(Rules::parse(&invalid, 3).is_err());
    }

    #[test]
    fn migrates_v1_and_freezes_external_battle_targets() {
        let root = std::env::temp_dir().join(format!("aola-model-migrate-{}",std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let mut doc = json!({"schemaVersion":1,"enabled":true,"enemy":true,"revision":1,
            "rules":[{"originalId":5512,"backpackId":6044,"fightId":6044,"spskiId":9}]});
        fs::write(root.join("morph.json"), doc.to_string()).unwrap();
        let mut s = State::default();
        s.publish(load(&root).unwrap());
        s.boundary(true);
        doc["rules"][0]["backpackId"] = json!("custom:my_pet");
        doc["rules"][0]["fightId"] = json!("aoqi:6592@scene");
        let rules = Rules::parse(&doc,2).unwrap();
        persist(&root,&rules).unwrap();
        s.publish(load(&root).unwrap());
        assert_eq!(s.desired.file(), rules.file());
        assert_eq!(s.desired.file()["schemaVersion"], 2);
        let snap = s.rule_snapshot();
        assert!(snap.backpack_map.is_empty());
        assert_eq!(snap.spine_backpack_map[&5512].canonical(),"custom:my_pet");
        assert_eq!(snap.battle_map[&5512],6044);
        assert_eq!(snap.spine_battle_map[&5512],ModelRef::Aola(6044));
        s.boundary(false);
        let snap = s.rule_snapshot();
        assert!(snap.battle_map.is_empty() && snap.head_icon_map.is_empty());
        assert_eq!(snap.spine_battle_map[&5512].canonical(),"aoqi:6592@scene");
        assert_eq!(snap.poster_map[&5512],9);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn imports_static_poster_and_roundtrips_rules() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let root = std::env::temp_dir().join(format!("wx-poster-test-{}",std::process::id()));
        let mut img = io::Cursor::new(Vec::new());
        image::RgbaImage::new(3,2).write_to(&mut img,image::ImageFormat::Png).unwrap();
        let target = "aoqi:7600@static";
        let p = json!({"target":target,"default":true,"name":"Poster","pngBase64":STANDARD.encode(img.get_ref())});
        let folder = root.join("aoqi/7600");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("poster@static.jpeg"), b"old").unwrap();
        fs::write(folder.join("poster@other.jpg"), b"keep").unwrap();
        let res = import_poster(&root, &p).unwrap();
        assert!(!folder.join("poster@static.jpeg").exists());
        assert!(folder.join("poster@other.jpg").is_file());
        assert_eq!(res["installed"],target);
        assert_eq!(res["models"][0]["poster"],json!(["aoqi:7600","aoqi:7600@other",target]));
        assert_eq!(fs::read(root.join("aoqi/7600/poster@static.png")).unwrap(), *img.get_ref());
        assert!(import_poster(&root,&json!({"target":target,"pngBase64":"bad!"})).is_err());
        assert!(import_poster(&root,&json!({"target":"6045"})).is_err());
        let mut s = State::default();
        s.publish(Rules::parse(&json!({"enabled":true,"enemy":false,"rules":[
            {"originalId":10,"spskiId":target},{"originalId":6045,"spskiId":"aola:6045"}]}),1).unwrap());
        assert_eq!(s.desired.file()["rules"][0]["spskiId"], target);
        let snapshot = s.rule_snapshot();
        assert_eq!(snapshot.custom_poster_map[&10].canonical(),target);
        assert_eq!(snapshot.poster_map.len(),1);
        assert_eq!(snapshot.poster_map[&6045],6045);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lists_model_slots_and_default_aliases() {
        let root = std::env::temp_dir().join(format!("aola-model-list-{}",std::process::id()));
        let model = root.join("models/aoqi/6592");
        for slot in ["backpack","battle@scene","battle@plan-a","battle@bad@x","unknown"] {
            let dir = model.join(slot);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("sample.JSON"), "{}").unwrap();
            fs::write(dir.join("sample.atlas"), "").unwrap();
        }
        fs::write(model.join("meta.json"), r#"{"name":"Test","defaultBattleVariant":"scene"}"#).unwrap();
        let result = command(&root.join("wx"),"morph.models.list",&Value::Null).unwrap().unwrap();
        assert_eq!(result["models"],json!([{"name":"Test","id":"6592","source":"aoqi","backpack":["aoqi:6592"],
            "poster":[],"battle":["aoqi:6592","aoqi:6592@plan-a","aoqi:6592@scene"]}]));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn aola_wx_legacy_rules_roundtrip_and_restore_keeps_user_entries() {
        let root = std::env::temp_dir().join(format!(
            "aola-wx-rule-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let v = json!({"rules":[{"originalId":"17","backpackId":22,"fightId":"/","spskiId":null,"remark":"展示"}],"enabled":true,"enemy":false});
        let r = Rules::parse(&v, 1).unwrap();
        persist(&root, &r).unwrap();
        assert_eq!(load(&root).unwrap().file(), r.file());
        let disabled = Rules {
            enabled: false,
            revision: 2,
            ..r.clone()
        };
        persist(&root, &disabled).unwrap();
        assert!(persist(&root, &r).is_err());
        let stored = load(&root).unwrap().file();
        assert_eq!(stored["rules"][0], r.file()["rules"][0]);
        assert_eq!(stored["enabled"], false);
        assert_eq!(
            Rules::parse(
                &serde_json::from_slice(&fs::read(root.join("morph.previous.json")).unwrap())
                    .unwrap(),
                1
            )
            .unwrap()
            .file(),
            r.file()
        );
        fs::remove_dir_all(root).unwrap();
    }
}
