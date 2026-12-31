//! Shared Wx rules and desktop observations, without AVM references or request bodies.
use std::cmp::Ordering as VersionOrdering;
use std::collections::{BTreeMap, HashMap};
use std::sync::{
    Arc, LazyLock, OnceLock, RwLock,
    atomic::{AtomicBool, Ordering},
};

static SINK: OnceLock<fn(&str, &str, &str)> = OnceLock::new();
static RECORDING: AtomicBool = AtomicBool::new(false);
static BATTLE_INPUT_NORMAL_FPS: AtomicBool = AtomicBool::new(true);

pub fn install(sink: fn(&str, &str, &str)) { let _ = SINK.set(sink); }
pub fn set_recording(active: bool) { RECORDING.store(active, Ordering::Relaxed); }
pub fn recording() -> bool { RECORDING.load(Ordering::Relaxed) }
pub fn installed() -> bool { SINK.get().is_some() }

pub fn set_battle_input_normal_fps(enabled: bool) {
    BATTLE_INPUT_NORMAL_FPS.store(enabled, Ordering::Relaxed);
}

pub fn battle_input_normal_fps() -> bool {
    BATTLE_INPUT_NORMAL_FPS.load(Ordering::Relaxed)
}

pub fn observe(kind: &str, address: &str, class: &str) {
    if recording() && let Some(sink) = SINK.get() { sink(kind, address, class); }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchVersionMismatch {
    pub resource: String,
    pub official_version: String,
    pub local_version: Option<String>,
}

static PATCH_MISMATCHES: LazyLock<RwLock<BTreeMap<String, PatchVersionMismatch>>> =
    LazyLock::new(Default::default);

fn decimal_version_cmp(left: &str, right: &str) -> VersionOrdering {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

fn dated_patch_version(version: &str) -> Option<(u32, &str)> {
    for year_width in [4, 2] {
        if year_width == 4 && !version.starts_with("20") {
            continue;
        }
        let Some(date) = version.get(..year_width + 4) else { continue };
        let Some(year) = date.get(..year_width).and_then(|part| part.parse::<u32>().ok()) else { continue };
        let Some(month) = date.get(year_width..year_width + 2).and_then(|part| part.parse::<u32>().ok()) else { continue };
        let Some(day) = date.get(year_width + 2..).and_then(|part| part.parse::<u32>().ok()) else { continue };
        if (1..=12).contains(&month) && (1..=31).contains(&day) {
            let year = if year_width == 2 { 2000 + year } else { year };
            return Some((year * 10_000 + month * 100 + day, &version[date.len()..]));
        }
    }
    None
}

pub fn compare_patch_versions(left: &str, right: &str) -> VersionOrdering {
    if let (Some((left_day, left_revision)), Some((right_day, right_revision))) =
        (dated_patch_version(left), dated_patch_version(right))
    {
        left_day.cmp(&right_day).then_with(|| decimal_version_cmp(left_revision, right_revision))
    } else {
        decimal_version_cmp(left, right)
    }
}

pub fn observe_patch_version_mismatch(resource: &str, official_version: &str, local_version: Option<&str>) {
    if !matches!(resource, "battle" | "backpack" | "notice" | "control" | "start" | "traitUpgrade" | "traitBag")
        || official_version.is_empty() || !official_version.bytes().all(|byte| byte.is_ascii_digit())
    {
        return;
    }
    let mut mismatches = PATCH_MISMATCHES.write().unwrap();
    if let Some(previous) = mismatches.get(resource)
        && (compare_patch_versions(&previous.official_version, official_version).is_gt()
            || (previous.official_version == official_version
                && previous.local_version.as_deref() == local_version))
    {
        return;
    }
    mismatches.insert(resource.to_owned(), PatchVersionMismatch {
        resource: resource.to_owned(),
        official_version: official_version.to_owned(),
        local_version: local_version.map(str::to_owned),
    });
    drop(mismatches);
    tracing::warn!(target: "aola_weekly_patch", resource, official_version, local_version = ?local_version,
        "Official SWF returned after patch version mismatch");
}

pub fn clear_patch_version_mismatch(resource: &str, covered_version: &str) {
    let mut mismatches = PATCH_MISMATCHES.write().unwrap();
    if mismatches.get(resource).is_some_and(|previous| {
        compare_patch_versions(&previous.official_version, covered_version).is_le()
    }) {
        mismatches.remove(resource);
    }
}

pub fn patch_version_mismatches() -> Vec<PatchVersionMismatch> {
    PATCH_MISMATCHES.read().unwrap().values().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::compare_patch_versions;

    #[test]
    fn trait_panels_report_newer_official_version_until_covered() {
        for resource in ["traitUpgrade", "traitBag"] {
            let pending = || super::patch_version_mismatches().iter().any(|m| m.resource == resource);
            super::observe_patch_version_mismatch(resource, "20261231001", Some("20261230001"));
            assert!(pending());
            super::clear_patch_version_mismatch(resource, "20261231001");
            assert!(!pending());
        }
    }

    #[test]
    fn weekly_version_comparison_handles_both_official_date_spellings() {
        assert!(compare_patch_versions("261127000000000", "2026111953323155").is_gt());
        assert!(compare_patch_versions("20261127999", "2611271000").is_lt());
        assert!(compare_patch_versions("2107300001", "2021072975243068").is_gt());
        assert!(compare_patch_versions("8", "12").is_lt());
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ModelRef {
    Aola(u32),
    External { source: String, id: String, variant: Option<String> },
}

impl ModelRef {
    fn token(s: &str, max: usize) -> bool {
        let lower = s.to_ascii_lowercase();
        !s.is_empty() && s.len() <= max
            && s.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            && !matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
            && !matches!(lower.as_bytes(), [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9'])
    }

    pub fn external(source: &str, id: &str, variant: Option<&str>) -> Result<Self, String> {
        if !Self::token(source, 16) || source.len() < 2 || !source.as_bytes()[0].is_ascii_lowercase()
            || source.bytes().any(|c| c.is_ascii_uppercase()) || source == "aola"
            || !Self::token(id, 64) || variant.is_some_and(|v| !Self::token(v, 32)) {
            return Err("Invalid external model reference".into());
        }
        Ok(Self::External { source: source.into(), id: id.into(), variant: variant.map(str::to_owned) })
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let raw = raw.trim_ascii();
        let numeric = |s: &str| {
            s.parse::<u32>().ok().filter(|n| (1..=i32::MAX as u32).contains(n)
                && s.bytes().all(|c| c.is_ascii_digit())).map(Self::Aola)
                .ok_or_else(|| "Invalid Aola model ID".to_owned())
        };
        let Some((source, value)) = raw.split_once(':') else { return numeric(raw) };
        if source == "aola" { return numeric(value); }
        let (id, variant) = value.split_once('@').map_or((value, None), |(id, v)| (id, Some(v)));
        Self::external(source, id, variant)
    }

    pub fn canonical(&self) -> String {
        match self {
            Self::Aola(n) => n.to_string(),
            Self::External { source, id, variant: None } => format!("{source}:{id}"),
            Self::External { source, id, variant: Some(v) } => format!("{source}:{id}@{v}"),
        }
    }

    pub fn aola_id(&self) -> Option<u32> {
        match self { Self::Aola(n) => Some(*n), _ => None }
    }

    pub fn is_aola(&self) -> bool { matches!(self, Self::Aola(_)) }
}

#[cfg_attr(test, derive(Clone))]
#[derive(Default)]
pub struct MorphRuleSnapshot {
    pub enabled: bool,
    pub revision: u64,
    pub enemy_enabled: bool,
    pub backpack_map: HashMap<u32, u32>,
    // An empty map means battle replacement is disabled at the last boundary.
    pub battle_map: HashMap<u32, u32>,
    pub head_icon_map: HashMap<u32, u32>,
    pub spine_backpack_map: HashMap<u32, ModelRef>,
    pub spine_battle_map: HashMap<u32, ModelRef>,
    pub poster_map: HashMap<u32, u32>,
    pub custom_poster_map: HashMap<u32, ModelRef>,
}

static MORPH_RULES: LazyLock<RwLock<Arc<MorphRuleSnapshot>>> = LazyLock::new(Default::default);

pub fn publish_morph_rules(rules: MorphRuleSnapshot) {
    let mut current = MORPH_RULES.write().unwrap();
    let changed = current.backpack_map != rules.backpack_map || current.spine_backpack_map != rules.spine_backpack_map || current.custom_poster_map != rules.custom_poster_map || current.enabled != rules.enabled;
    let battle_changed = current.battle_map != rules.battle_map || current.spine_battle_map != rules.spine_battle_map || current.enemy_enabled != rules.enemy_enabled;
    *current = Arc::new(rules);
    drop(current);
    if changed {
        crate::aola_h5_pet::bump_morph_epoch();
    } else if battle_changed {
        crate::aola_h5_pet::invalidate_visuals();
    }
}

pub fn morph_rule_snapshot() -> Arc<MorphRuleSnapshot> {
    MORPH_RULES.read().unwrap().clone()
}

#[cfg(test)]
mod model_ref_tests {
    use super::ModelRef;

    #[test]
    fn model_names_are_canonical_and_safe_path_components() {
        for (raw, expected) in [(" 6044 ", "6044"), ("aola:0006044", "6044"),
            ("aoqi:6592@scene", "aoqi:6592@scene"), ("custom:My_pet", "custom:My_pet")] {
            assert_eq!(ModelRef::parse(raw).unwrap().canonical(), expected);
        }
        for raw in ["", "/", "0", "2147483648", "../bad", "cu:../bad", "con:foo", "cu:COM9",
            "cu:X@lPt1", "aola:1@a", "aoqi:a@b@c", "cu:a:b", "Aoqi:1", "a:x", "cu:@a", "cu:a@"] {
            assert!(ModelRef::parse(raw).is_err(), "{raw}");
        }
    }
}
