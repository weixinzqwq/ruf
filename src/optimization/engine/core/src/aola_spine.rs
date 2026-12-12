//! Player-owned native Spine models. Workers only produce CPU-side assets.
mod asset;
mod battle;
pub(crate) use battle::BattleConfig;
mod decode;
mod registration;
pub(crate) use registration::bitmap_bounds;
#[cfg(test)]
mod tests;

use crate::aola_h5_pet::{self, Epochs};
use crate::backend::navigator::NavigatorBackend;
use crate::wx_observer::ModelRef;
use asset::{EvalScratch, SpineAsset};
use decode::DecodedPage;
pub use decode::{decode_spine, decode_spine_with_meta, decode_static_poster_with_meta, parse_atlas_page_filenames};
use ruffle_render::backend::RenderBackend;
use ruffle_render::bitmap::{Bitmap, BitmapFormat, BitmapHandle};
use ruffle_render::commands::{
    CommandHandler, CommandList, RenderBlendMode, TexturedMesh, TexturedMeshLimits,
};
use ruffle_render::transform::Transform;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::Duration;
use swf::{BlendMode, Color, ColorTransform, Fixed8};
use web_time::Instant;

#[derive(Debug)]
pub enum LoadError {
    Fetch(String),
    UnsupportedVersion,
    InvalidAsset(String),
    CpuBudget,
    ExceedsCpuBudget,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    #[default]
    Unavailable,
    Official,
    Custom,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fetch(reason) | Self::InvalidAsset(reason) => f.write_str(reason),
            Self::UnsupportedVersion => f.write_str("Unsupported Spine version"),
            Self::ExceedsCpuBudget => f.write_str("Spine asset exceeds decode budget"),
            Self::CpuBudget => f.write_str("Spine decode budget exhausted"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NativeSpineStats {
    pub enabled: bool,
    pub resident_bytes: u64,
    pub reserved_bytes: u64,
    pub loaded_models: usize,
    pub loaded_pages: usize,
    pub uploaded_pages: u64,
    pub takeover_draws: u64,
    pub fallback_pending_upload: u64,
    pub fallback_exceeds_budget: u64,
    pub fallback_cpu_budget: u64,
    pub pressure: bool,
    pub pressure_trims: u64,
    pub pressure_evictions: u64,
    pub upload_deferrals: u64,
    pub minimum_commit_available: Option<u64>,
    pub fallback_unsupported_version: u64,
    pub fallback_fetch_failed: u64,
    pub fallback_custom_model: u64,
    pub fallback_mesh_limit_exceeded: u64,
    pub fallback_render_context: u64,
    pub filtered_cache_redraws: u64,
    pub pose_ns: u64,
    pub upload_ns: u64,
    pub switch_windows: u64,
    pub switch_samples: u64,
    pub switch_max_gap_ns: u64,
}

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
pub struct AssetKey {
    pub spine_key: String,
    pub target: ModelRef,
}

impl AssetKey {
    fn source_id(&self) -> Option<u32> {
        self.spine_key.split_once(':')?.1.parse().ok()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LocalModelSlot { Backpack, Battle, Poster }

impl LocalModelSlot {
    pub fn name(self) -> &'static str {
        match self { Self::Backpack => "backpack", Self::Battle => "battle", Self::Poster => "poster" }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SpineSourceSpec {
    OfficialAola { target_id: u32, base_url: String, stem: String },
    LocalModel { source: String, id: String, variant: Option<String>, slot: LocalModelSlot },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpineRequest {
    pub key: AssetKey,
    pub source: SpineSourceSpec,
    pub is_battle: bool,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

fn build_spine_request(battle: bool, source: u32, face: Option<&str>) -> SpineRequest {
    let rules = crate::wx_observer::morph_rule_snapshot();
    request_from_rules(battle, source, face, &rules)
}

fn request_from_rules(battle: bool, source: u32, face: Option<&str>, rules: &crate::wx_observer::MorphRuleSnapshot) -> SpineRequest {
    let target = if !battle {
        rules.spine_backpack_map.get(&source).filter(|_| rules.enabled)
    } else if face == Some("2") || rules.enemy_enabled {
        rules.spine_battle_map.get(&source)
    } else {
        None
    };
    let target = target.cloned().unwrap_or(ModelRef::Aola(source));
    let (prefix, folder, group) = if battle {
        ("pet", "petfightassets/spine", "fight")
    } else {
        ("petmovie", "peticon/newbreath", "petmovie")
    };
    let spec = match &target {
        ModelRef::Aola(target_id) => {
            let stem = format!("{prefix}{target_id}");
            SpineSourceSpec::OfficialAola { target_id: *target_id, base_url: format!("https://aola.100bt.com/h5/{folder}/{stem}"), stem }
        }
        ModelRef::External { source, id, variant } => SpineSourceSpec::LocalModel {
            source: source.clone(), id: id.clone(), variant: variant.clone(),
            slot: if battle { LocalModelSlot::Battle } else { LocalModelSlot::Backpack },
        },
    };
    SpineRequest {
        key: AssetKey {
            spine_key: format!("{group}:{source}"),
            target,
        },
        source: spec,
        is_battle: battle,
    }
}

fn parse_spine_request_with_face(url: &url::Url) -> Option<(SpineRequest, Option<u8>)> {
    if url.scheme() != "https"
        || url.host_str() != Some("aola.100bt.com")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let path = url.path().strip_suffix(".swf")?;
    let (dir, file) = path.rsplit_once('/')?;
    let name = match file.split_once('~') {
        Some((name, version)) if digits(version) => name,
        Some(_) => return None,
        None => file,
    };
    let (stem, suffix) = name.split_once('_')?;
    let (battle, id, face) = if let Some(rest) = dir.strip_prefix("/play/peticon/movie/type") {
        let (kind, group) = rest.split_once('/')?;
        if !digits(kind) || group != stem || !digits(suffix) {
            return None;
        }
        (false, stem.strip_prefix("petmovie")?, None)
    } else {
        let rest = dir.strip_prefix("/play/fightassets/bitmap")?;
        if !rest.is_empty() && rest.strip_prefix('/') != Some(stem) {
            return None;
        }
        let face = match suffix.split_once('_') {
            Some((face, part)) if digits(part) => face,
            Some(_) => return None,
            None => suffix,
        };
        if !digits(face) {
            return None;
        }
        (true, stem.strip_prefix("pet")?, Some(face))
    };
    if !digits(id) {
        return None;
    }
    let source = id.parse::<u32>().ok()?;
    let face_num = face.map(str::parse::<u8>).transpose().ok()?;
    Some((build_spine_request(battle, source, face), face_num))
}

pub fn parse_spine_request(url: &url::Url) -> Option<SpineRequest> {
    parse_spine_request_with_face(url).map(|(req, _)| req)
}

/// Live game loads pet SWFs via `URLLoader` + `Loader.loadBytes`, so `SwfMovie::url()`
/// becomes `https://aola.100bt.com/play/.../[[DYNAMIC]]/1` instead of the asset SWF URL.
pub fn spine_request_for_dynamic_movie(url: &str, binding: &ClassBinding) -> Option<SpineRequest> {
    if !url.contains("/[[DYNAMIC]]/") {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "https" | "http")
        || parsed.host_str() != Some("aola.100bt.com")
        || parsed.port().is_some()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    let (_, id) = binding.spine_key.split_once(':')?;
    let source = id.parse::<u32>().ok()?;
    let face = if binding.is_battle {
        binding.animation.split('_').next()
    } else {
        None
    };
    Some(build_spine_request(binding.is_battle, source, face))
}

#[derive(Debug, Eq, PartialEq)]
pub struct ClassBinding {
    pub spine_key: String,
    pub animation: String,
    pub is_battle: bool,
    pub is_poster: bool,
    pub frame_idx: Option<u32>,
}

impl ClassBinding {
    fn battle_face(&self) -> Option<u8> {
        self.is_battle
            .then(|| self.animation.split('_').next()?.parse::<u8>().ok())
            .flatten()
    }
}

pub fn resolve_custom_poster_request(name: &str) -> Option<(String, SpineRequest, ClassBinding)> {
    let ids = name.strip_prefix("__aola_wx_poster__")?;
    let (view, skin) = match ids.split_once("__") {
        Some((v, s)) if digits(s) => (v, Some(s.parse::<u32>().ok()?)),
        Some(_) => return None,
        None => (ids, None),
    };
    if !digits(view) || aola_h5_pet::forced_off() { return None; }
    let view: u32 = view.parse().ok()?;
    let rules = crate::wx_observer::morph_rule_snapshot();
    if !rules.enabled { return None; }
    let target = rules.custom_poster_map.get(&view).or_else(|| rules.custom_poster_map.get(&skin?))?;
    let ModelRef::External { source, id, variant } = target else { return None };
    let spine_key = format!("poster:{view}");
    let request = SpineRequest {
        key: AssetKey { spine_key: spine_key.clone(), target: target.clone() },
        source: SpineSourceSpec::LocalModel {
            source: source.clone(), id: id.clone(), variant: variant.clone(), slot: LocalModelSlot::Poster,
        },
        is_battle: false,
    };
    Some((format!("aola-wx://custom-poster/{view}"), request, ClassBinding {
        spine_key, animation: "0".into(), is_battle: false, is_poster: true, frame_idx: None,
    }))
}

pub fn resolve_class_binding(name: &str) -> Option<ClassBinding> {
    let name = name.rsplit(['.', ':']).next()?;
    if let Some(rest) = name.strip_prefix("PetMovie") {
        let (id, frame) = rest.split_once('_')?;
        if !digits(id) || frame.is_empty() {
            return None;
        }
        return Some(ClassBinding {
            spine_key: format!("petmovie:{id}"),
            animation: "0".into(),
            is_battle: false,
            is_poster: false,
            frame_idx: None,
        });
    }
    let mut parts = name.strip_prefix("pet")?.split('_');
    let (id, act, dir) = (parts.next()?, parts.next()?, parts.next()?);
    if ![id, act, dir].iter().all(|s| digits(s)) {
        return None;
    }
    let frame_idx = match parts.next() {
        Some(s) if digits(s) => Some(s.parse().ok()?),
        Some(_) => return None,
        None => None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some(ClassBinding {
        spine_key: format!("fight:{id}"),
        animation: format!("{act}_{dir}"),
        is_battle: true,
        is_poster: false,
        frame_idx,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PosterFit { #[default] Cover, Contain }

#[derive(Clone, Debug, PartialEq)]
pub struct ModelTransformMeta {
    pub fit: PosterFit,
    pub scale: f32,
    pub offset_x: f32,
    pub offset_y: f32,
    pub animation: Option<String>,
}

impl Default for ModelTransformMeta {
    fn default() -> Self {
        Self { fit: PosterFit::Cover, scale: 1.0, offset_x: 0.0, offset_y: 0.0, animation: None }
    }
}

impl ModelTransformMeta {
    fn clamped(mut self) -> Self {
        let bound = |n: f32, min, max, default| if n.is_finite() { n.clamp(min, max) } else { default };
        self.scale = bound(self.scale, 0.1, 5.0, 1.0);
        self.offset_x = bound(self.offset_x, -2000.0, 2000.0, 0.0);
        self.offset_y = bound(self.offset_y, -2000.0, 2000.0, 0.0);
        self
    }

    fn apply(&self, base: (f32, f32, f32), target: registration::Bounds, battle: bool) -> (f32, f32, f32) {
        if self.scale == 1.0 && self.offset_x == 0.0 && self.offset_y == 0.0 { return base; }
        let (left, top, right, bottom) = target;
        let (x, y) = ((left+right)*0.5, if battle { bottom } else { (top+bottom)*0.5 });
        let shift = |value, anchor| if self.scale == 1.0 { value } else { anchor + (value-anchor)*self.scale };
        (base.0*self.scale, shift(base.1,x)+self.offset_x, shift(base.2,y)+self.offset_y)
    }
}

pub struct DecodedAsset {
    pub meta: ModelTransformMeta,
    model: SpineAsset,
    pages: VecDeque<DecodedPage>,
}

pub struct PendingSpineAsset {
    pub request: SpineRequest,
    pub epochs: Epochs,
    pub result: Result<DecodedAsset, LoadError>,
}

/// Source observations refer to the exact movie, including side and version.
pub enum SpineEvent {
    Source {
        url: String,
        source: Source,
        serial: u64,
        epochs: Option<Epochs>,
    },
    Decoded(PendingSpineAsset),
}

#[derive(Default)]
pub(crate) struct NativeSpineManager {
    posters_enabled: bool,
    frame: u64,
    visual_epoch: u64,
    battle_epochs: Option<Epochs>,
    battle_hosts: HashMap<(usize, bool), BattleHost>,
    sources: HashMap<String, (Source, u64)>,
    group_sources: HashMap<(String, Option<u8>), (Source, u64)>,
    entries: HashMap<AssetKey, Entry>,
    wanted: HashMap<AssetKey, (SpineRequest, Epochs)>,
    pending_since: HashMap<AssetKey, Instant>,
    scratch: EvalScratch,
    limits: Option<TexturedMeshLimits>,
    profiling: bool,
    visible_previous_frame: HashSet<AssetKey>,
    visible_this_frame: HashSet<AssetKey>,
    cold_window: Option<Instant>,
    last_commit_check: Option<Instant>,
    last_pressure_trim: Option<Instant>,
    pub stats: NativeSpineStats,
}

struct Entry {
    started_at: Instant,
    hide_expired: bool,
    poster: bool,
    epochs: Epochs,
    battle: bool,
    state: State,
    last_used_frame: u64,
    last_used_at: Instant,
}

enum State {
    Loading,
    Waiting(DecodedAsset),
    Admitted(GpuModel),
    Failed,
    ExceedsBudget,
    Retry(Instant),
}

struct BattleHost {
    key: AssetKey,
    target: FlashTarget,
    config: BattleConfig,
}

struct FlashTarget {
    action: String,
    action_since: Instant,
    bounds: registration::Bounds,
    x: swf::Twips,
    y: swf::Twips,
    anchor_rank: u8,
    last_frame: u64,
}

fn battle_anchor_rank(binding: &ClassBinding) -> u8 {
    if !binding.is_battle {
        return 3;
    }
    let is_idle = matches!(binding.animation.as_str(), "1_0" | "1_1" | "2_0" | "2_1");
    let is_first_frame = matches!(binding.frame_idx, None | Some(0));
    match (is_idle, is_first_frame) {
        (true, true) => 3,
        (true, false) => 2,
        (false, true) => 1,
        (false, false) => 0,
    }
}

struct GpuModel {
    mip_levels: u32,
    page_bytes: Box<[u64]>,
    targets: HashMap<(usize, bool), FlashTarget>,
    asset: DecodedAsset,
    textures: Vec<BitmapHandle>,
    reserved: u64,
    resident: u64,
    since: Instant,
}

impl Entry {
    fn current_epochs(&self) -> Option<Epochs> {
        if self.poster { Epochs::poster() } else { Epochs::current(self.battle) }
    }
}

impl SpineRequest {
    fn is_cross_target(&self) -> bool {
        match self.key.target {
            ModelRef::External { .. } => true,
            ModelRef::Aola(target) => self.key.source_id().is_some_and(|id| id != target),
        }
    }

    fn poster(&self) -> bool {
        matches!(self.source, SpineSourceSpec::LocalModel { slot: LocalModelSlot::Poster, .. })
    }
    fn current_epochs(&self) -> Option<Epochs> {
        if self.poster() { Epochs::poster() } else { Epochs::current(self.is_battle) }
    }
}

impl NativeSpineManager {
    pub fn records_draws(&self) -> bool {
        self.stats.enabled || self.posters_enabled || self.profiling
    }

    pub fn profiles_switches(&self) -> bool {
        self.profiling
    }

    pub fn observe_draw(&mut self, key: &AssetKey) {
        if !self.visible_this_frame.contains(key) {
            self.visible_this_frame.insert(key.clone());
        }
    }

    pub fn end_render(&mut self) {
        if self.profiling
            && !self
                .visible_this_frame
                .is_subset(&self.visible_previous_frame)
        {
            self.stats.switch_windows += 1;
            self.stats.switch_samples = 0;
            self.stats.switch_max_gap_ns = 0;
            self.cold_window = Some(Instant::now());
        }
        std::mem::swap(
            &mut self.visible_previous_frame,
            &mut self.visible_this_frame,
        );
    }

    pub fn presented(&mut self, gap_ns: u64) {
        if let Some(start) = self.cold_window {
            if start.elapsed() < Duration::from_secs(2) {
                self.stats.switch_samples += 1;
                self.stats.switch_max_gap_ns = self.stats.switch_max_gap_ns.max(gap_ns);
            } else {
                self.cold_window = None;
            }
        }
    }

    fn receive(&mut self, pending: PendingSpineAsset) {
        let Some(entry) = self.entries.get_mut(&pending.request.key) else {
            return;
        };
        if entry.epochs != pending.epochs
            || Some(entry.epochs) != entry.current_epochs()
            || !matches!(entry.state, State::Loading)
        {
            return;
        }
        entry.state = match pending.result {
            Ok(asset) => State::Waiting(asset),
            Err(LoadError::ExceedsCpuBudget) => {
                self.stats.fallback_exceeds_budget += 1;
                State::ExceedsBudget
            }
            Err(LoadError::CpuBudget) => {
                self.stats.fallback_cpu_budget += 1;
                State::Retry(Instant::now() + Duration::from_secs(1))
            }
            Err(LoadError::UnsupportedVersion) => {
                self.stats.fallback_unsupported_version += 1;
                State::Failed
            }
            Err(error) => {
                tracing::debug!(%error, "Spine asset unavailable");
                self.stats.fallback_fetch_failed += 1;
                State::Retry(Instant::now() + Duration::from_secs(30))
            }
        };
        if !matches!(entry.state, State::Waiting(_)) {
            self.pending_since.remove(&pending.request.key);
        }
    }

    fn remove(&mut self, key: &AssetKey) {
        self.pending_since.remove(key);
        if let Some(Entry {
            state: State::Admitted(gpu),
            ..
        }) = self.entries.remove(key)
        {
            self.stats.reserved_bytes -= gpu.reserved;
            self.stats.resident_bytes -= gpu.resident;
        }
    }

    fn admit(&mut self, key: &AssetKey, budget: u64, renderer: &dyn RenderBackend) {
        let Some(Entry {
            state: State::Waiting(asset),
            ..
        }) = self.entries.get(key)
        else {
            return;
        };
        let mip_levels = aola_h5_pet::mip_levels();
        let page_bytes: Box<[_]> = asset.pages.iter()
            .map(|p| renderer.mipmapped_bitmap_bytes(p.width, p.height, mip_levels))
            .collect();
        let group = page_bytes.iter().sum::<u64>();
        if group > budget {
            self.entries.get_mut(key).unwrap().state = State::ExceedsBudget;
            self.pending_since.remove(key);
            self.stats.fallback_exceeds_budget += 1;
            return;
        }
        while self.stats.resident_bytes + self.stats.reserved_bytes > budget - group {
            let victim = self.entries.iter()
                .filter(|(_, entry)| {
                    entry.last_used_frame < self.frame.saturating_sub(1)
                        && matches!(&entry.state, State::Admitted(gpu) if gpu.asset.pages.is_empty())
                })
                .min_by_key(|(_, entry)| entry.last_used_frame)
                .map(|(key, _)| key.clone());
            let Some(victim) = victim else { return };
            self.remove(&victim);
        }
        let entry = self.entries.get_mut(key).unwrap();
        let State::Waiting(asset) = std::mem::replace(&mut entry.state, State::Loading) else {
            unreachable!()
        };
        self.stats.reserved_bytes += group;
        entry.last_used_frame = self.frame;
        entry.last_used_at = Instant::now();
        entry.state = State::Admitted(GpuModel {
            mip_levels,
            page_bytes,
            targets: HashMap::new(),
            asset,
            textures: Vec::new(),
            reserved: group,
            resident: 0,
            since: Instant::now(),
        });
    }

    fn upload(&mut self, renderer: &mut dyn RenderBackend, limit: usize) -> bool {
        self.upload_with_budget(renderer, limit, crate::aola_memory::system_commit)
    }

    fn upload_with_budget(&mut self, renderer: &mut dyn RenderBackend, limit: usize,
                          mut sample: impl FnMut() -> Option<crate::aola_memory::Commit>) -> bool {
        let mut changed = false;
        let mut left = limit;
        let mut errors = Vec::new();
        for (key, entry) in &mut self.entries {
            let State::Admitted(gpu) = &mut entry.state else {
                continue;
            };
            while left > 0
                && let Some(page) = gpu.asset.pages.pop_front()
            {
                left -= 1;
                let bytes = gpu.page_bytes[gpu.textures.len()];
                // Texture and staging memory can overlap until the GPU submission retires.
                if sample().is_some_and(|s| !s.admits(bytes.saturating_add(page.rgba.len() as u64))) {
                    errors.push((key.clone(), true));
                    break;
                }
                let bitmap = Bitmap::new(page.width, page.height, BitmapFormat::Rgba, page.rgba);
                let started = Instant::now();
                let result = renderer.register_bitmap_mipmapped(bitmap, gpu.mip_levels);
                self.stats.upload_ns += started.elapsed().as_nanos() as u64;
                match result {
                    Ok(texture) => {
                        entry.last_used_frame = self.frame;
                        entry.last_used_at = Instant::now();
                        gpu.textures.push(texture);
                        gpu.reserved -= bytes;
                        self.stats.reserved_bytes -= bytes;
                        gpu.resident += bytes;
                        self.stats.resident_bytes += bytes;
                        self.stats.uploaded_pages += 1;
                        if gpu.asset.pages.is_empty() {
                            self.pending_since.remove(key);
                            changed = true;
                            gpu.since = entry.last_used_at;
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error,"Spine page upload failed");
                        errors.push((key.clone(), false));
                        break;
                    }
                }
            }
        }
        for (key, deferred) in errors {
            self.pending_since.remove(&key);
            let entry = self.entries.get_mut(&key).unwrap();
            let state = if deferred {
                self.stats.upload_deferrals += 1;
                State::Retry(Instant::now() + Duration::from_secs(1))
            } else {
                self.stats.fallback_fetch_failed += 1;
                State::Failed
            };
            if let State::Admitted(gpu) = std::mem::replace(&mut entry.state, state) {
                self.stats.reserved_bytes -= gpu.reserved;
                self.stats.resident_bytes -= gpu.resident;
            }
            changed = true;
        }
        if self.stats.reserved_bytes > 0 {
            aola_h5_pet::wake();
        }
        changed
    }

    fn source_for(&self, url: &str, binding: &ClassBinding) -> Source {
        if binding.is_poster { return Source::Official; }
        if let Some((source, _)) = self.sources.get(url) {
            return *source;
        }
        if url.contains("/[[DYNAMIC]]/")
            && let Some((source, _)) = self
                .group_sources
                .get(&(binding.spine_key.clone(), binding.battle_face()))
        {
            return *source;
        }
        Source::Unavailable
    }

    fn needed(&mut self, request: &SpineRequest) {
        let retry = matches!(self.entries.get(&request.key).map(|e| &e.state),Some(State::Retry(t)) if Instant::now()>=*t);
        if retry {
            self.remove(&request.key);
        }
        if !self.entries.contains_key(&request.key)
            && !self.wanted.contains_key(&request.key)
            && let Some(epochs) = request.current_epochs()
        {
            self.wanted
                .insert(request.key.clone(), (request.clone(), epochs));
            aola_h5_pet::wake();
        }
    }

    pub fn active(&mut self, url: &str, req: &SpineRequest, binding: &ClassBinding) -> bool {
        if !(self.stats.enabled || binding.is_poster && self.posters_enabled)
            || self.limits.is_none()
            || self.source_for(url, binding) != Source::Official
        {
            return false;
        }
        self.needed(req);
        if !req.is_battle && !req.poster() && self.stats.enabled {
            self.prewarm_battle(req);
        }
        self.entries
            .get(&req.key)
            .is_some_and(|e| matches!(&e.state,State::Admitted(g) if g.asset.pages.is_empty()))
    }

    // Some(false) counts a pending draw that should still show Flash (same pet or timed out).
    fn pending_draw(&mut self, source: Source, req: &SpineRequest) -> Option<bool> {
        if source != Source::Official || self.limits.is_none()
            || !(self.stats.enabled || req.poster() && self.posters_enabled)
        {
            return None;
        }
        if let Some(entry) = self.entries.get(&req.key) {
            if Some(entry.epochs) != req.current_epochs() || !matches!(entry.state,
                State::Loading | State::Waiting(_) | State::Admitted(_))
            {
                return None;
            }
            if entry.hide_expired { return Some(false); }
        } else {
            let (_, epochs) = self.wanted.get(&req.key)?;
            if Some(*epochs) != req.current_epochs() { return None; }
        }
        let timeout = aola_h5_pet::pending_hide_timeout();
        if timeout.is_zero() || !req.is_cross_target() {
            return Some(false);
        }
        let since = self.pending_since.entry(req.key.clone()).or_insert_with(Instant::now);
        Some(since.elapsed() <= timeout)
    }

    pub fn bypass_host_cache(&mut self, url: &str, req: &SpineRequest, binding: &ClassBinding) -> bool {
        self.active(url, req, binding)
            || self.pending_draw(self.source_for(url, binding), req) == Some(true)
    }

    fn prewarm_battle(&mut self, backpack: &SpineRequest) {
        if self.stats.pressure { return; }
        let Some(source) = backpack.key.source_id() else { return };
        let rules = crate::wx_observer::morph_rule_snapshot();
        if !rules.enabled || !matches!(rules.spine_battle_map.get(&source), Some(ModelRef::External { .. })) {
            return;
        }
        let used = self.stats.resident_bytes + self.stats.reserved_bytes;
        if u128::from(used) * 100 >= u128::from(aola_h5_pet::gpu_budget()) * 70 {
            return;
        }
        let battle = request_from_rules(true, source, Some("2"), &rules);
        if self.entries.contains_key(&battle.key) || self.wanted.contains_key(&battle.key) {
            return;
        }
        let count = self.entries.values().filter(|e| e.battle).count()
            + self.wanted.values().filter(|(req, _)| req.is_battle).count();
        if count < aola_h5_pet::retained_battle_models() {
            self.needed(&battle);
        }
    }

    fn trim_battle(&mut self, epochs: Epochs, rules: &crate::wx_observer::MorphRuleSnapshot) {
        let mut battle: Vec<_> = self.entries.iter().filter(|(_, e)| e.battle).map(|(key, e)| {
            let eligible = rules.enabled && e.epochs.toggle == epochs.toggle
                && matches!(&e.state, State::Admitted(gpu) if gpu.asset.pages.is_empty())
                && key.source_id().and_then(|id| rules.spine_battle_map.get(&id)) == Some(&key.target);
            (key.clone(), eligible, e.last_used_frame, e.started_at)
        }).collect();
        battle.sort_unstable_by_key(|(_, eligible, frame, start)| std::cmp::Reverse((*eligible, *frame, *start)));
        for (index, (key, eligible, _, _)) in battle.into_iter().enumerate() {
            if eligible && index < aola_h5_pet::retained_battle_models() {
                self.entries.get_mut(&key).unwrap().epochs = epochs;
            } else {
                self.remove(&key);
            }
        }
    }

    fn trim_non_battle(&mut self, now: Instant, ttl: Duration, cap: usize) -> bool {
        let uploaded = |entry: &Entry| !entry.battle
            && matches!(&entry.state, State::Admitted(gpu) if gpu.asset.pages.is_empty());
        let protected_frame = self.frame.saturating_sub(1);
        let mut victims = Vec::new();
        let mut retained = 0;
        for (key, entry) in self.entries.iter().filter(|(_, e)| uploaded(e)) {
            if entry.last_used_frame < protected_frame && !ttl.is_zero()
                && now.saturating_duration_since(entry.last_used_at) >= ttl
            {
                victims.push(key.clone());
            } else {
                retained += 1;
            }
        }
        let mut changed = !victims.is_empty();
        for key in victims { self.remove(&key); }
        if cap > 0 && retained > cap {
            let mut idle: Vec<_> = self.entries.iter()
                .filter(|(_, e)| uploaded(e) && e.last_used_frame < protected_frame)
                .map(|(key, e)| (e.last_used_frame, key.clone())).collect();
            idle.sort_unstable_by_key(|(frame, _)| *frame);
            for (_, key) in idle.into_iter().take(retained - cap) {
                self.remove(&key);
                changed = true;
            }
        }
        changed
    }

    fn relieve_pressure(&mut self, now: Instant, sample: crate::aola_memory::Commit,
                        renderer: &mut dyn RenderBackend) -> bool {
        let low = &mut self.stats.minimum_commit_available;
        *low = Some(low.map_or(sample.available(), |v| v.min(sample.available())));
        self.stats.pressure = sample.pressure(self.stats.pressure);
        if !self.stats.pressure || self.last_pressure_trim.is_some_and(|last|
            now.saturating_duration_since(last) < Duration::from_secs(5)) {
            return false;
        }
        self.last_pressure_trim = Some(now);
        self.stats.pressure_trims += 1;
        renderer.trim_idle_caches();
        let idle: Vec<_> = self.entries.iter().filter(|(key, entry)| {
            entry.last_used_frame < self.frame.saturating_sub(1)
                && !self.visible_previous_frame.contains(*key)
                && now.saturating_duration_since(entry.last_used_at) >= Duration::from_secs(2)
                && matches!(&entry.state, State::Admitted(gpu) if gpu.asset.pages.is_empty())
        }).map(|(k, _)| k.clone()).collect();
        self.stats.pressure_evictions += idle.len() as u64;
        let changed = !idle.is_empty();
        for key in idle { self.remove(&key); }
        changed
    }

    pub fn begin_render(
        &mut self,
        navigator: &mut dyn NavigatorBackend,
        renderer: &mut dyn RenderBackend,
    ) -> bool {
        static PROFILE: OnceLock<bool> = OnceLock::new();
        self.profiling =
            *PROFILE.get_or_init(|| std::env::var("AOLA_SPINE_PROFILE").as_deref() == Ok("1"));
        self.visible_this_frame.clear();
        self.frame += 1;
        self.limits = renderer.textured_mesh_limits();
        self.stats.enabled = aola_h5_pet::generation().is_some();
        let clear = aola_h5_pet::PENDING_CLEAR_ALL_GPU.swap(false, Ordering::AcqRel);
        let trim = aola_h5_pet::PENDING_TRIM_BATTLE_GPU.swap(false, Ordering::AcqRel);
        let battle_epochs = Epochs::current(true);
        let rules = crate::wx_observer::morph_rule_snapshot();
        self.posters_enabled = rules.enabled && !rules.custom_poster_map.is_empty() && !aola_h5_pet::forced_off();
        let pending_before = self.pending_since.len();
        if clear || trim || self.battle_epochs != battle_epochs {
            self.battle_hosts.clear();
        }
        if !clear && let Some(epochs) = battle_epochs
            && (trim || self.battle_epochs != battle_epochs)
        {
            self.trim_battle(epochs, &rules);
        }
        self.battle_epochs = battle_epochs;
        let visual = aola_h5_pet::visual_epoch();
        let mut changed = self.visual_epoch != visual;
        self.visual_epoch = visual;
        if ruffle_render::backend::aola_long_run_maintenance()
            && self.last_commit_check.is_none_or(|t| t.elapsed() >= Duration::from_millis(500))
        {
            let now = Instant::now();
            self.last_commit_check = Some(now);
            if let Some(sample) = crate::aola_memory::system_commit() {
                changed |= self.relieve_pressure(now, sample, renderer);
            } else {
                self.stats.pressure = false;
            }
        }
        let stale: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| {
                (clear && !e.poster) || Some(e.epochs) != e.current_epochs()
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            self.remove(&key);
            changed = true;
        }
        if clear || trim {
            self.wanted
                .retain(|_, (req, _)| (!clear || req.poster()) && !(trim && req.is_battle));
        }
        while let Some(event) = navigator.poll_aola_spine_results() {
            match event {
                SpineEvent::Source {
                    url,
                    source,
                    serial,
                    epochs,
                } => {
                    if self
                        .sources
                        .get(&url)
                        .is_some_and(|(_, seen)| *seen > serial)
                    {
                        continue;
                    }
                    let source_changed = self
                        .sources
                        .insert(url.clone(), (source, serial))
                        .map(|x| x.0)
                        != Some(source);
                    if let Some((req, face)) = url
                        .parse()
                        .ok()
                        .and_then(|u| parse_spine_request_with_face(&u))
                    {
                        let group_key = (req.key.spine_key.clone(), face);
                        if !self
                            .group_sources
                            .get(&group_key)
                            .is_some_and(|(_, seen)| *seen > serial)
                        {
                            self.group_sources.insert(group_key, (source, serial));
                        }
                    }
                    if source_changed {
                        changed = true;
                        if source == Source::Custom
                            && let Some(req) =
                                url.parse().ok().and_then(|u| parse_spine_request(&u))
                            && !self.sources.iter().any(|(u, s)| {
                                s.0 == Source::Official
                                    && u.parse()
                                        .ok()
                                        .and_then(|v| parse_spine_request(&v))
                                        .is_some_and(|r| r.key == req.key)
                            })
                        {
                            self.remove(&req.key);
                            self.wanted.remove(&req.key);
                        }
                    }
                    if source == Source::Official
                        && self.stats.enabled
                        && !self.stats.pressure
                        && self.limits.is_some()
                        && let Some(req) = url.parse().ok().and_then(|u| parse_spine_request(&u))
                        && epochs == req.current_epochs()
                    {
                        self.needed(&req);
                    }
                }
                SpineEvent::Decoded(pending) => {
                    self.receive(pending);
                }
            }
        }
        for (key, (req, epochs)) in self.wanted.drain() {
            if Some(epochs) == req.current_epochs() && self.limits.is_some() {
                self.entries.insert(
                    key,
                    Entry {
                        started_at: Instant::now(),
                        hide_expired: false,
                        epochs,
                        battle: req.is_battle,
                        poster: req.poster(),
                        state: State::Loading,
                        last_used_frame: self.frame,
                        last_used_at: Instant::now(),
                    },
                );
                navigator.request_aola_spine(req, epochs);
            }
        }
        let waiting: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| matches!(e.state, State::Waiting(_)))
            .map(|(k, _)| k.clone())
            .collect();
        for key in waiting {
            self.admit(&key, aola_h5_pet::gpu_budget(), renderer);
        }
        let uploads = if self.stats.pressure { 1 } else { aola_h5_pet::uploads_per_frame() };
        if self.upload(renderer, uploads) {
            aola_h5_pet::invalidate_visuals();
            changed = true;
        }
        changed |= self.trim_non_battle(Instant::now(), aola_h5_pet::non_battle_idle_ttl(),
            aola_h5_pet::retained_non_battle_models());
        // Repaint cached blank hosts on failure, cancellation and timeout as well as on upload.
        self.pending_since.retain(|key, since| {
            let Some(entry) = self.entries.get_mut(key) else { return false };
            entry.hide_expired = since.elapsed() > aola_h5_pet::pending_hide_timeout();
            !entry.hide_expired && self.limits.is_some()
        });
        changed |= self.pending_since.len() != pending_before;
        let previous_count = self.stats.loaded_models;
        self.stats.loaded_models = 0;
        self.stats.loaded_pages = 0;
        for e in self.entries.values() {
            if let State::Admitted(g) = &e.state {
                self.stats.loaded_pages += g.textures.len();
                self.stats.loaded_models += usize::from(g.asset.pages.is_empty());
            }
        }
        changed || previous_count != self.stats.loaded_models
    }

    pub fn draw(
        &mut self,
        url: &str,
        req: &SpineRequest,
        binding: &ClassBinding,
        size: (u32, u32),
        visible_bounds: impl FnOnce() -> Option<registration::Bounds>,
        battle_config: impl FnOnce() -> Option<BattleConfig>,
        parent: usize,
        local: ruffle_render::matrix::Matrix,
        commands: &mut CommandList,
        mut root: Transform,
    ) -> bool {
        let source = self.source_for(url, binding);
        if source == Source::Custom {
            self.stats.fallback_custom_model += 1;
            return false;
        }
        if !self.active(url, req, binding) {
            if let Some(hide) = self.pending_draw(source, req) {
                self.stats.fallback_pending_upload += 1;
                return hide;
            }
            return false;
        }
        let entry = self.entries.get_mut(&req.key).unwrap();
        if Some(entry.epochs) != entry.current_epochs() {
            return false;
        }
        entry.last_used_frame = self.frame;
        let State::Admitted(gpu) = &mut entry.state else {
            return false;
        };
        if commands.drawing_mask() || root.perspective_projection.is_some() {
            self.stats.fallback_render_context += 1;
            return false;
        }
        if root.color_transform.a_multiply == Fixed8::ZERO && root.color_transform.a_add <= 0 {
            self.stats.takeover_draws += 1;
            return true;
        }
        let model = &gpu.asset.model;
        let animation = if binding.is_battle {
            Some(binding.animation.as_str())
        } else {
            gpu.asset.meta.animation.as_deref().filter(|a| model.duration(a).is_some())
                .or_else(|| model.duration(&binding.animation).map(|_| binding.animation.as_str()))
                .or_else(|| model.default_backpack_animation())
        };
        let Some((animation, duration)) = animation.and_then(|a| model.duration(a).map(|d| (a, d))) else {
            return false;
        };
        if size.0 == 0 || size.1 == 0 {
            return false;
        }
        let Some(inverse) = local.inverse() else {
            return false;
        };
        // The Bitmap crop can change on every Flash frame. Retain the canonical rectangle
        // in the owning container and still follow that container's current transform.
        let side = binding.is_battle && binding.animation.starts_with("2_");
        let rank = battle_anchor_rank(binding);
        let new_target = |idle: Option<(swf::Twips, swf::Twips, registration::Bounds)>| {
            let (x, y, bounds) = idle.unwrap_or_else(|| (
                local.tx,
                local.ty,
                visible_bounds().unwrap_or((0.0, 0.0, size.0 as f32, size.1 as f32)),
            ));
            FlashTarget {
                action: binding.animation.clone(),
                action_since: Instant::now(),
                bounds,
                x,
                y,
                anchor_rank: if idle.is_some() { 3 } else { rank },
                last_frame: self.frame,
            }
        };
        let (target, action_time) = if binding.is_battle {
            // Ownership follows the Flash host across GPU eviction and re-upload.
            let external = matches!(req.key.target, ModelRef::External { .. });
            let host = match self.battle_hosts.entry((parent, side)) {
                std::collections::hash_map::Entry::Occupied(slot) if slot.get().key == req.key => {
                    let host = slot.into_mut();
                    if rank > host.target.anchor_rank {
                        // An attack-only SWF can load before the part containing the idle data.
                        if host.target.anchor_rank < 2 && rank >= 2
                            && let Some(config) = battle_config()
                        {
                            host.config = config;
                        }
                        host.target = new_target(host.config.idle);
                    }
                    host
                }
                slot => {
                    let config = if external || rank < 3 {
                        battle_config().unwrap_or_default()
                    } else {
                        BattleConfig::default()
                    };
                    let target = new_target(config.idle);
                    slot.insert_entry(BattleHost { key: req.key.clone(), target, config }).into_mut()
                }
            };
            let time = if external { host.config.action_time(binding, duration) } else { None };
            (&mut host.target, time)
        } else {
            gpu.targets.retain(|_, t| self.frame.saturating_sub(t.last_frame) <= 1);
            (gpu.targets.entry((parent, side)).or_insert_with(|| new_target(None)), None)
        };
        target.last_frame = self.frame;
        root.matrix = root.matrix
            * inverse
            * ruffle_render::matrix::Matrix {
                tx: target.x,
                ty: target.y,
                ..local
            };
        let source_bounds = if binding.is_battle && target.anchor_rank == 3 && !req.is_cross_target() {
            model.battle_bounds(side, target.bounds)
        } else {
            model.registration_bounds(binding.is_battle, side)
        };
        let base = if binding.is_poster {
            registration::fit_poster(source_bounds, target.bounds, gpu.asset.meta.fit == PosterFit::Cover)
        } else {
            registration::fit(source_bounds, target.bounds, binding.is_battle)
        };
        let (scale, dx, dy) = gpu.asset.meta.apply(base, target.bounds, binding.is_battle);
        let time = if binding.is_battle {
            if target.action != binding.animation {
                target.action.clone_from(&binding.animation);
                target.action_since = Instant::now();
            }
            match binding.frame_idx {
                Some(frame) => action_time.unwrap_or_else(|| (frame as f32 / model.fps).min(duration)),
                None => target.action_since.elapsed().as_secs_f32() % duration.max(0.001),
            }
        } else {
            gpu.since.elapsed().as_secs_f32() % duration.max(0.001)
        };
        let started = Instant::now();
        let batches = self.scratch.evaluate(model, animation, time);
        self.stats.pose_ns += started.elapsed().as_nanos() as u64;
        if batches.is_empty() {
            return false;
        }
        let Some(limits) = self.limits else {
            return false;
        };
        if batches
            .iter()
            .any(|b| b.vertices.len() > limits.vertices || b.indices.len() > limits.indices)
        {
            self.stats.fallback_mesh_limit_exceeded += 1;
            return false;
        }
        let needs_layer = batches.iter().any(|b| b.blend != BlendMode::Normal)
            || root.color_transform.a_multiply != Fixed8::ONE || root.color_transform.a_add != 0;
        let mut group = needs_layer.then(CommandList::new);
        let output = group.as_mut().unwrap_or(commands);
        for b in batches {
            let [r, g, blue, a] = b.color;
            let mut transform = root.clone();
            transform.color_transform *= ColorTransform::multiply_from(Color { r, g, b: blue, a });
            let mut bounds = [
                f32::INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::NEG_INFINITY,
            ];
            let vertices = b
                .vertices
                .iter()
                .map(|&[x, y, u, v]| {
                    let (x, y) = (x * scale + dx, y * scale + dy);
                    bounds = [
                        bounds[0].min(x),
                        bounds[1].min(y),
                        bounds[2].max(x),
                        bounds[3].max(y),
                    ];
                    [x, y, u, v]
                })
                .collect();
            output.render_textured_mesh(TexturedMesh {
                bitmap: gpu.textures[b.page].clone(),
                vertices,
                indices: b.indices.clone(),
                bounds,
                transform,
                blend_mode: b.blend,
            });
        }
        if let Some(group) = group {
            commands.blend(group, RenderBlendMode::Builtin(BlendMode::Layer));
        }
        entry.last_used_at = Instant::now();
        self.stats.takeover_draws += 1;
        true
    }
}
