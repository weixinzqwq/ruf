use ruffle_core::aola_h5_pet::{self, Epochs};
use ruffle_core::aola_spine::{
    AssetKey, DecodedAsset, LoadError, PendingSpineAsset, Source, SpineEvent, SpineRequest,
    decode_static_poster_with_meta, PosterFit, decode_spine, decode_spine_with_meta, parse_atlas_page_filenames, LocalModelSlot, ModelTransformMeta, SpineSourceSpec,
};
use ruffle_core::backend::navigator::OwnedFuture;
use ruffle_core::loader::Error;
use ruffle_core::wx_observer::ModelRef;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

const JSON: usize = 8 * 1024 * 1024;
const ATLAS: usize = 512 * 1024;
const PNG: usize = 32 * 1024 * 1024;
const MAX_GROUP: usize = 128 * 1024 * 1024;

pub(super) struct Observer {
    serial: u64,
    epochs: Option<Epochs>,
    url: String,
    sender: Sender<SpineEvent>,
}
impl Observer {
    pub fn record(&self, source: Source) {
        if self
            .sender
            .send(SpineEvent::Source {
                url: self.url.clone(),
                source,
                serial: self.serial,
                epochs: self.epochs,
            })
            .is_ok()
        {
            aola_h5_pet::wake();
        }
    }
}

pub(super) struct SpineSource {
    serial: std::cell::Cell<u64>,
    directory: PathBuf,
    models_dir: PathBuf,
    client: Option<reqwest::Client>,
    in_flight: HashMap<AssetKey, Epochs>,
    sender: Sender<SpineEvent>,
    receiver: Receiver<SpineEvent>,
}
impl SpineSource {
    pub fn new(directory: PathBuf, models_dir: PathBuf, client: Option<reqwest::Client>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            serial: Default::default(),
            directory,
            models_dir,
            client,
            in_flight: Default::default(),
            sender,
            receiver,
        }
    }
    pub fn observer(&self, url: String, battle: bool) -> Observer {
        self.serial.set(self.serial.get() + 1);
        Observer {
            serial: self.serial.get(),
            epochs: Epochs::current(battle),
            url,
            sender: self.sender.clone(),
        }
    }
    pub fn job(&mut self, request: SpineRequest, epochs: Epochs) -> Option<OwnedFuture<(), Error>> {
        if self.in_flight.insert(request.key.clone(), epochs) == Some(epochs) {
            return None;
        }
        let directory = self.directory.clone();
        let models_dir = self.models_dir.clone();
        let sender = self.sender.clone();
        let client = self.client.clone();
        Some(Box::pin(async move {
            let result = match request.source.clone() {
                SpineSourceSpec::OfficialAola { target_id, stem, base_url } => {
                    let dir = directory.join(request.key.spine_key.replace(':', "-")).join(&stem);
                    prepare(dir, client, target_id, &stem, &base_url, request.is_battle).await
                }
                SpineSourceSpec::LocalModel { source, id, variant, slot } => {
                    tokio::task::spawn_blocking(move || {
                        load_local(&models_dir, &source, &id, variant.as_deref(), slot)
                    }).await.map_err(fetch_error).and_then(|asset| asset)
                }
            };
            if sender
                .send(SpineEvent::Decoded(PendingSpineAsset {
                    request,
                    epochs,
                    result,
                }))
                .is_ok()
            {
                aola_h5_pet::wake();
            }
            Ok(())
        }))
    }

    pub fn poll(&mut self) -> Option<SpineEvent> {
        let event = self.receiver.try_recv().ok()?;
        if let SpineEvent::Decoded(pending) = &event
            && self.in_flight.get(&pending.request.key) == Some(&pending.epochs)
        {
            self.in_flight.remove(&pending.request.key);
        }
        Some(event)
    }
}
fn fetch_error(e: impl std::fmt::Display) -> LoadError {
    LoadError::Fetch(e.to_string())
}
fn read(path: &Path, (name, limit): (&str, usize)) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path.join(name))?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Oversized cached Spine resource",
        ));
    }
    Ok(bytes)
}

async fn get(
    client: &reqwest::Client,
    base: &str,
    (name, limit): (&str, usize),
) -> Result<Vec<u8>, LoadError> {
    let url = url::Url::parse(&format!("{base}/{name}")).map_err(fetch_error)?;
    if url.origin().ascii_serialization() != "https://aola.100bt.com"
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(fetch_error("Unexpected Spine resource origin"));
    }
    let mut response = client
        .get(url.clone())
        .timeout(Duration::from_secs(7))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(fetch_error)?;
    if !response.status().is_success()
        || response.url() != &url
        || response
            .content_length()
            .is_some_and(|len| len > limit as u64)
    {
        return Err(LoadError::Fetch(
            "Unexpected Spine resource response".into(),
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(fetch_error)? {
        if bytes.len() + chunk.len() > limit {
            return Err(LoadError::Fetch("Oversized Spine resource response".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn page_names(atlas: &str) -> Result<Vec<String>, LoadError> {
    let names = parse_atlas_page_filenames(atlas);
    let mut unique = std::collections::HashSet::new();
    if names.is_empty()
        || names.len() > 64
        || names.iter().any(|n| {
            let name = n.to_ascii_lowercase();
            let stem = name.split('.').next().unwrap_or("");
            matches!(stem, "con" | "prn" | "aux" | "nul")
                || ["com", "lpt"].iter().any(|p| {
                    stem.strip_prefix(p)
                        .is_some_and(|d| matches!(d.as_bytes(), [b'1'..=b'9']))
                })
                || !unique.insert(name.clone())
                || n.len() > 200
                || !name.ends_with(".png")
                || !n
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-' | ' ' | '(' | ')'))
                || n.starts_with('.')
        })
    {
        return Err(fetch_error("Invalid atlas page name or count"));
    }
    Ok(names)
}

struct Files {
    json: Vec<u8>,
    atlas: String,
    pages: Vec<Vec<u8>>,
}
impl Files {
    fn read(dir: &Path, stem: &str) -> Result<Self, LoadError> {
        Self::read_pair(dir, &format!("{stem}.json"), &format!("{stem}.atlas"), false)
    }
    fn read_pair(dir: &Path, json_name: &str, atlas_name: &str, local: bool) -> Result<Self, LoadError> {
        let json = read(dir, (json_name, JSON)).map_err(fetch_error)?;
        let atlas = String::from_utf8(read(dir, (atlas_name, ATLAS)).map_err(fetch_error)?)
            .map_err(fetch_error)?;
        let mut pages = Vec::new();
        let mut remaining = if local { MAX_GROUP - json.len() - atlas.len() } else { MAX_GROUP };
        for name in page_names(&atlas)? {
            let bytes = read(dir, (&name, PNG.min(remaining))).map_err(fetch_error)?;
            remaining -= bytes.len();
            pages.push(bytes);
        }
        Ok(Self { json, atlas, pages })
    }
    fn publish(&self, dir: &Path, stem: &str) -> io::Result<()> {
        let parent = dir.parent().unwrap();
        std::fs::create_dir_all(parent)?;
        let temp = tempfile::tempdir_in(parent)?;
        std::fs::write(temp.path().join(format!("{stem}.json")), &self.json)?;
        std::fs::write(temp.path().join(format!("{stem}.atlas")), &self.atlas)?;
        for (name, bytes) in parse_atlas_page_filenames(&self.atlas)
            .iter()
            .zip(&self.pages)
        {
            std::fs::write(temp.path().join(name), bytes)?;
        }
        // The directory appears complete even if another player fetches the same group.
        match std::fs::rename(temp.path(), dir) {
            Err(_) if dir.is_dir() => {
                // An existing group reached this path after a cache miss or decode failure.
                // Move the old directory aside so a subsequent offline launch can use the repair.
                let old = tempfile::tempdir_in(parent)?;
                let previous = old.path().join("previous");
                std::fs::rename(dir, &previous)?;
                match std::fs::rename(temp.path(), dir) {
                    Ok(()) => Ok(()),
                    Err(_) if dir.is_dir() => Ok(()),
                    Err(e) => {
                        std::fs::rename(previous, dir)?;
                        Err(e)
                    }
                }
            }
            other => other,
        }
    }
}

fn invalid(reason: impl std::fmt::Display) -> LoadError {
    LoadError::InvalidAsset(reason.to_string())
}

fn metadata(dir: &Path) -> Result<Map<String, Value>, LoadError> {
    read_metadata(dir, "meta.json")
}

fn read_metadata(dir: &Path, name: &str) -> Result<Map<String, Value>, LoadError> {
    match read(dir, (name, 64 * 1024)) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(invalid),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(invalid(error)),
    }
}

fn local_pair(dir: &Path) -> Result<(String, String), LoadError> {
    if dir.join("model.json").is_file() && dir.join("model.atlas").is_file() {
        return Ok(("model.json".into(), "model.atlas".into()));
    }
    let mut json = Vec::new();
    let mut atlases = Vec::new();
    for file in dir.read_dir().map_err(fetch_error)? {
        let file = file.map_err(fetch_error)?;
        if !file.file_type().map_err(fetch_error)?.is_file() { continue; }
        let Ok(name) = file.file_name().into_string() else { continue };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".atlas") { atlases.push(name); }
        else if lower.ends_with(".json") && lower != "meta.json" { json.push(name); }
    }
    let [json] = json.as_slice() else { return Err(invalid("Expected one Spine JSON")); };
    let matching = Path::new(json).with_extension("atlas");
    let atlas = if dir.join(&matching).is_file() { matching.to_string_lossy().into_owned() }
        else if let [atlas] = atlases.as_slice() { atlas.clone() }
        else { return Err(invalid("Expected one Spine atlas")); };
    Ok((json.clone(), atlas))
}

// Return the selected file and its optional metadata sidecar. A directory is a Spine slot.
fn poster_files(root: &Path, base: &str) -> Option<(PathBuf, PathBuf)> {
    let dir = root.join(base);
    if dir.is_dir() && local_pair(&dir).is_ok() { return Some((dir.clone(), dir.join("meta.json"))); }
    let named = |parent: &Path, stem: &str| ["png","jpg","jpeg"].iter()
        .map(|ext| parent.join(format!("{stem}.{ext}"))).find(|p| p.is_file());
    if let Some(image) = named(root, base) { return Some((image, root.join(format!("{base}.meta.json")))); }
    let image = named(&dir, "poster").or_else(|| {
        let mut images = dir.read_dir().ok()?.flatten().map(|entry| entry.path()).filter(|p| {
            p.is_file() && p.extension().and_then(|e| e.to_str()).is_some_and(|e|
                ["png","jpg","jpeg"].iter().any(|ext| e.eq_ignore_ascii_case(ext)))
        });
        let first = images.next()?;
        images.next().is_none().then_some(first)
    })?;
    Some((image, dir.join("meta.json")))
}

pub fn has_local_poster(root: &Path, base: &str) -> bool { poster_files(root, base).is_some() }

fn load_local(models: &Path, source: &str, id: &str, variant: Option<&str>, slot: LocalModelSlot) -> Result<DecodedAsset, LoadError> {
    ModelRef::external(source, id, variant).map_err(invalid)?;
    let root = models.join(source).join(id);
    let root_meta = metadata(&root)?;
    let name = slot.name();
    let poster = slot == LocalModelSlot::Poster;
    let bare_exists = || if poster { has_local_poster(&root, name) } else { root.join(name).is_dir() };
    let variant = match variant {
        None if !bare_exists() => {
            let key = match slot { LocalModelSlot::Poster => "defaultPosterVariant", LocalModelSlot::Battle => "defaultBattleVariant", LocalModelSlot::Backpack => "defaultBackpackVariant" };
            root_meta.get(key).map(|v| v.as_str().ok_or_else(|| invalid(key))).transpose()?
        }
        other => other,
    };
    let base = if let Some(v) = variant {
        ModelRef::external(source, id, Some(v)).map_err(invalid)?;
        format!("{name}@{v}")
    } else { name.to_owned() };
    let mut dir = root.join(&base);
    let overrides = if poster {
        let (selected, sidecar) = poster_files(&root, &base)
            .ok_or_else(|| invalid("Missing poster"))?;
        dir = selected;
        read_metadata(sidecar.parent().unwrap(), sidecar.file_name().unwrap().to_str().unwrap())?
    } else { metadata(&dir)? };
    // A slot-level generic value also overrides a root-level slot-specific value.
    let field = |specific: &str, generic: &str| {
        [&overrides, &root_meta].into_iter().find_map(|m| m.get(specific).or_else(|| m.get(generic)))
    };
    let number = |suffix, generic, default| field(&format!("{name}{suffix}"), generic)
        .and_then(Value::as_f64).map_or(default, |v| v as f32);
    let meta = ModelTransformMeta {
        scale: number("Scale", "scale", 1.0),
        offset_x: number("OffsetX", "offsetX", 0.0),
        offset_y: number("OffsetY", "offsetY", 0.0),
        fit: if poster && field("posterFit", "fit").and_then(Value::as_str) == Some("contain") { PosterFit::Contain } else { PosterFit::Cover },
        animation: if slot != LocalModelSlot::Battle {
            field(&format!("{name}Animation"), "animation").and_then(Value::as_str).map(str::to_owned)
        } else { None },
    };
    if poster && dir.is_file() {
        let bytes = read(dir.parent().unwrap(), (dir.file_name().unwrap().to_str().ok_or_else(|| invalid("Invalid poster filename"))?, PNG)).map_err(fetch_error)?;
        return decode_static_poster_with_meta(&bytes, meta);
    }
    let (json, atlas) = local_pair(&dir)?;
    let files = Files::read_pair(&dir, &json, &atlas, true)?;
    decode_spine_with_meta(&files.json, &files.atlas, &files.pages, meta)
}

async fn prepare(
    dir: PathBuf,
    client: Option<reqwest::Client>,
    target_id: u32,
    stem: &str,
    base: &str,
    is_battle: bool,
) -> Result<DecodedAsset, LoadError> {
    let cache = dir.clone();
    let cached_stem = stem.to_owned();
    let legacy = (!is_battle)
        .then(|| {
            dir.parent()?
                .parent()
                .map(|root| root.join(target_id.to_string()))
        })
        .flatten();
    let cached = tokio::task::spawn_blocking(move || {
        let f = Files::read(&cache, &cached_stem).or_else(|e| match legacy {
            Some(path) => Files::read(&path, &cached_stem),
            None => Err(e),
        })?;
        decode_spine(&f.json, &f.atlas, &f.pages)
    })
    .await
    .map_err(fetch_error)?;
    match cached {
        Ok(asset) => return Ok(asset),
        Err(err @ (LoadError::CpuBudget | LoadError::ExceedsCpuBudget)) => return Err(err),
        Err(_) => {}
    }
    let client = client.ok_or_else(|| fetch_error("H5 cache miss, HTTPS unavailable"))?;
    let stem = stem.to_owned();
    let json = get(&client, base, (&format!("{stem}.json"), JSON)).await?;
    let atlas = String::from_utf8(get(&client, base, (&format!("{stem}.atlas"), ATLAS)).await?)
        .map_err(fetch_error)?;
    let mut pages = Vec::new();
    let mut remaining = MAX_GROUP;
    for name in page_names(&atlas)? {
        let bytes = get(&client, base, (&name, PNG.min(remaining))).await?;
        remaining -= bytes.len();
        pages.push(bytes);
    }
    tokio::task::spawn_blocking(move || {
        let f = Files { json, atlas, pages };
        let asset = decode_spine(&f.json, &f.atlas, &f.pages)?;
        if let Err(error) = f.publish(&dir, &stem) {
            tracing::warn!(%error,"Could not cache Spine model");
        }
        Ok(asset)
    })
    .await
    .map_err(fetch_error)?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aola_spine_cache_accepts_only_page_basenames() {
        for name in [
            "../other.png",
            r"..\other.png",
            "C:/temp/a.png",
            "https://other/a.png",
            "other%2Fa.png",
            ".hidden.png",
        ] {
            assert!(page_names(&format!("{name}\nsize: 4,4")).is_err());
        }
        assert_eq!(
            page_names("a.png\nr.png\n  size: 2,2\n\nb.png\n").unwrap(),
            ["a.png", "b.png"]
        );
    }

    #[test]
    fn aola_spine_source_reports_custom_and_deduplicates_in_flight_epochs() {
        let root = tempfile::tempdir().unwrap();
        let mut source = SpineSource::new(root.path().into(), root.path().join("models"), None);
        let url = "https://aola.100bt.com/play/fightassets/bitmap/pet99_2_0.swf";
        source.observer(url.into(), true).record(Source::Custom);
        assert!(
            matches!(source.poll(),Some(SpineEvent::Source{url:u,source:Source::Custom,..}) if u==url)
        );
        let req = ruffle_core::aola_spine::parse_spine_request(&url.parse().unwrap()).unwrap();
        let epoch = Epochs {
            toggle: 1,
            rules: 1,
        };
        assert!(source.job(req.clone(), epoch).is_some());
        assert!(source.job(req.clone(), epoch).is_none());
        assert!(source.job(req, Epochs { rules: 2, ..epoch }).is_some());
    }

    #[tokio::test]
    async fn aola_spine_over_budget_disk_hit_stays_offline() {
        // The budget is cached process-wide. Isolate the override from parallel tests.
        const BUDGET: &str = "AOLA_SPINE_CPU_PENDING_BUDGET_MIB";
        if std::env::var(BUDGET).as_deref() != Ok("0") {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env(BUDGET, "0")
                .output().unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
            return;
        }

        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("pet411");
        Files {
            json: br#"{"skeleton":{"spine":"4.1"},"bones":[{"name":"root"}],"slots":[{"name":"body","bone":"root","attachment":"body"}],"skins":[{"name":"default","attachments":{"body":{"body":{"width":1,"height":1}}}}],"animations":{"0":{}}}"#.to_vec(),
            atlas: "page.png\nsize: 1,1\nbody\nbounds: 0,0,1,1\n".into(),
            pages: vec![PIXEL.to_vec()],
        }.publish(&dir, "pet411").unwrap();
        let result = prepare(dir.clone(), None, 411, "pet411", "", false).await;
        assert!(matches!(result, Err(LoadError::ExceedsCpuBudget)));

        let mut corrupt = PIXEL.to_vec();
        corrupt[16] ^= 0x40;
        // Valid 1x1 indexed IHDR and IDAT (one zero index), with the required palette absent.
        let missing_palette: &[u8] = &[
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82,
            0, 0, 0, 1, 0, 0, 0, 1, 8, 3, 0, 0, 0, 40, 203, 52,
            187, 0, 0, 0, 10, 73, 68, 65, 84, 120, 156, 99, 96, 0, 0, 0,
            2, 0, 1, 72, 175, 164, 113, 0, 0, 0, 0, 73, 69, 78, 68, 174,
            66, 96, 130,
        ];
        for damaged in [corrupt.as_slice(), missing_palette] {
            std::fs::write(dir.join("page.png"), damaged).unwrap();
            let result = prepare(dir.clone(), None, 411, "pet411", "", false).await;
            assert!(matches!(result, Err(LoadError::Fetch(message)) if message.contains("HTTPS unavailable")));
        }
    }

    #[tokio::test]
    async fn aola_spine_disk_groups_decode_both_kinds_and_post_epoch_tagged_results() {
        let tmp = tempfile::tempdir().unwrap();
        let mut source = SpineSource::new(tmp.path().into(), tmp.path().join("models"), None);
        for path in [
            "peticon/movie/type2/petmovie411/petmovie411_0.swf",
            "fightassets/bitmap/pet712_2_0.swf",
        ] {
            let url = format!("https://aola.100bt.com/play/{path}");
            let req = ruffle_core::aola_spine::parse_spine_request(&url.parse().unwrap()).unwrap();
            let SpineSourceSpec::OfficialAola { stem, .. } = &req.source else { panic!() };
            let dir = tmp
                .path()
                .join(req.key.spine_key.replace(':', "-"))
                .join(stem);
            let files=Files {json:br#"{"skeleton":{"spine":"4.1"},"bones":[{"name":"root"}],"slots":[{"name":"body","bone":"root","attachment":"body"}],"skins":[{"name":"default","attachments":{"body":{"body":{"width":1,"height":1}}}}],"animations":{"0":{},"2_0":{}}}"#.to_vec(),
                atlas:"page.png\nsize: 1,1\nbody\nbounds: 0,0,1,1\n\nextra.png\nsize: 1,1\n".into(),
                pages:vec![PIXEL.to_vec();2]};
            std::fs::create_dir_all(&dir).unwrap(); // repair an incomplete group
            files.publish(&dir, stem).unwrap();
            let epochs = Epochs {
                toggle: 5,
                rules: 3,
            };
            source.job(req.clone(), epochs).unwrap().await.unwrap();
            assert!(
                matches!(source.poll(),Some(SpineEvent::Decoded(PendingSpineAsset {request, epochs:e,result:Ok(_) })) if request==req && e==epochs)
            );
        }
    }
    #[tokio::test]
    async fn local_models_use_disk_for_all_slot_selections() {
        let tmp = tempfile::tempdir().unwrap();
        let models = tmp.path().join("models");
        let root = models.join("aoqi/6592");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("meta.json"), br#"{"defaultBattleVariant":"back","battleScale":4,"backpackAnimation":"idle"}"#).unwrap();
        let mut loader = SpineSource::new(tmp.path().join("cache"), models.clone(), None);
        for (slot, variant, directory, scale) in [
            (LocalModelSlot::Backpack, None, "backpack", 1.),
            (LocalModelSlot::Battle, Some("scene"), "battle@scene", 2.),
            (LocalModelSlot::Poster, Some("animated"), "poster@animated", 2.),
            (LocalModelSlot::Battle, None, "battle@back", 3.),
        ] {
            let dir = root.join(directory);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("body.json"), br#"{"skeleton":{"spine":"4.1","width":1,"height":1},"bones":[{"name":"root"}],"slots":[],"skins":[],"animations":{"idle":{}}}"#).unwrap();
            std::fs::write(dir.join("other.atlas"), "pixel.png\nsize: 1,1\nbody\nbounds: 0,0,1,1\n").unwrap();
            std::fs::write(dir.join("pixel.png"), PIXEL).unwrap();
            std::fs::write(dir.join("meta.json"), format!(r#"{{"scale":{scale}}}"#)).unwrap();
            let request = SpineRequest {
                key: AssetKey { spine_key: slot.name().into(), target: ModelRef::external("aoqi","6592",variant).unwrap() },
                source: SpineSourceSpec::LocalModel { source:"aoqi".into(), id:"6592".into(), variant:variant.map(str::to_owned), slot },
                is_battle: slot == LocalModelSlot::Battle,
            };
            loader.job(request, Epochs { toggle: 1, rules: 1 }).unwrap().await.unwrap();
            let Some(SpineEvent::Decoded(pending)) = loader.poll() else { panic!() };
            let meta = pending.result.unwrap().meta;
            assert_eq!(meta.scale, scale);
            assert_eq!(meta.animation.as_deref(), (slot == LocalModelSlot::Backpack).then_some("idle"));
        }
        std::fs::write(root.join("meta.json"), br#"{"defaultBattleVariant":"back","defaultPosterVariant":"static","posterFit":"cover"}"#).unwrap();
        std::fs::write(root.join("poster@static.png"), PIXEL).unwrap();
        std::fs::write(root.join("poster@static.meta.json"), br#"{"fit":"contain","animation":"0"}"#).unwrap();
        let static_asset = load_local(&models, "aoqi", "6592", None, LocalModelSlot::Poster).unwrap();
        assert_eq!(static_asset.meta.fit, PosterFit::Contain);
        assert_eq!(static_asset.meta.animation.as_deref(), Some("0"));
        let image_dir = root.join("poster");
        std::fs::create_dir(&image_dir).unwrap();
        std::fs::write(image_dir.join("photo.jpg"), include_bytes!("poster-test.jpg")).unwrap();
        std::fs::write(image_dir.join("meta.json"), r#"{"posterScale":2}"#).unwrap();
        assert_eq!(load_local(&models, "aoqi", "6592", None, LocalModelSlot::Poster).unwrap().meta.scale, 2.);
        std::fs::write(root.join("poster.jpeg"), include_bytes!("poster-test.jpg")).unwrap();
        assert_eq!(load_local(&models, "aoqi", "6592", None, LocalModelSlot::Poster).unwrap().meta.scale, 1.);
        // A stray file at the bare slot path is not an installed slot directory.
        std::fs::write(root.join("battle"), "").unwrap();
        let fallback = load_local(&models, "aoqi", "6592", None, LocalModelSlot::Battle).unwrap();
        assert_eq!(fallback.meta.scale, 3.0);
        assert!(!tmp.path().join("cache").exists());
        assert!(load_local(tmp.path(), "../bad", "x", None, LocalModelSlot::Battle).is_err());
        std::fs::write(root.join("meta.json"), "{").unwrap();
        assert!(matches!(load_local(&models, "aoqi", "6592", None, LocalModelSlot::Backpack), Err(LoadError::InvalidAsset(_))));
    }
    const PIXEL: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
}
