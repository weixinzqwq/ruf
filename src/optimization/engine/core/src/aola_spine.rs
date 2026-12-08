//! Player-owned native Spine models. Workers only produce CPU-side assets.
mod asset;
mod decode;
mod registration;
pub(crate) use registration::bitmap_bounds;
#[cfg(test)]
mod tests;

use crate::aola_h5_pet::{self, Epochs};
use crate::backend::navigator::NavigatorBackend;
use asset::{EvalScratch, SpineAsset};
use decode::DecodedPage;
pub use decode::{decode_spine, parse_atlas_page_filenames};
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
use swf::{BlendMode, Color, ColorTransform};
use web_time::Instant;

#[derive(Debug)]
pub enum LoadError {
    Fetch(String),
    UnsupportedVersion,
    InvalidAsset(String),
    CpuBudget,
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
    pub target_id: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpineRequest {
    pub key: AssetKey,
    pub base_url: String,
    pub stem: String,
    pub is_battle: bool,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

pub fn parse_spine_request(url: &url::Url) -> Option<SpineRequest> {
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
        let (face, part) = suffix.split_once('_')?;
        if !digits(face) || !digits(part) {
            return None;
        }
        (true, stem.strip_prefix("pet")?, Some(face))
    };
    if !digits(id) {
        return None;
    }
    let source = id.parse::<u32>().ok()?;
    let rules = crate::wx_observer::morph_rule_snapshot();
    let target = if !battle {
        rules.backpack_map.get(&source).filter(|_| rules.enabled)
    } else if face == Some("2") || rules.enemy_enabled {
        rules.battle_map.get(&source)
    } else {
        None
    };
    let target_id = target.copied().unwrap_or(source);
    let (prefix, folder, group) = if battle {
        ("pet", "petfightassets/spine", "fight")
    } else {
        ("petmovie", "peticon/newbreath", "petmovie")
    };
    let stem = format!("{prefix}{target_id}");
    Some(SpineRequest {
        key: AssetKey {
            spine_key: format!("{group}:{source}"),
            target_id,
        },
        base_url: format!("https://aola.100bt.com/h5/{folder}/{stem}"),
        stem,
        is_battle: battle,
    })
}

#[derive(Debug, Eq, PartialEq)]
pub struct ClassBinding {
    pub spine_key: String,
    pub animation: String,
    pub is_battle: bool,
    pub frame_idx: Option<u32>,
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
        frame_idx,
    })
}

pub struct DecodedAsset {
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
    frame: u64,
    visual_epoch: u64,
    sources: HashMap<String, (Source, u64)>,
    entries: HashMap<AssetKey, Entry>,
    wanted: HashMap<AssetKey, (SpineRequest, Epochs)>,
    scratch: EvalScratch,
    limits: Option<TexturedMeshLimits>,
    profiling: bool,
    visible_previous_frame: HashSet<AssetKey>,
    visible_this_frame: HashSet<AssetKey>,
    cold_window: Option<Instant>,
    pub stats: NativeSpineStats,
}

struct Entry {
    epochs: Epochs,
    battle: bool,
    state: State,
    last_used_frame: u64,
}

enum State {
    Loading,
    Waiting(DecodedAsset),
    Admitted(GpuModel),
    Failed,
    ExceedsBudget,
    Retry(Instant),
}

struct FlashTarget {
    action: String,
    action_since: Instant,
    bounds: registration::Bounds,
    x: swf::Twips,
    y: swf::Twips,
    last_frame: u64,
}

struct GpuModel {
    targets: HashMap<(usize, bool), FlashTarget>,
    asset: DecodedAsset,
    textures: Vec<BitmapHandle>,
    reserved: u64,
    resident: u64,
    since: Instant,
}

impl NativeSpineManager {
    pub fn records_draws(&self) -> bool {
        self.stats.enabled || self.profiling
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
            || Some(entry.epochs) != Epochs::current(entry.battle)
            || !matches!(entry.state, State::Loading)
        {
            return;
        }
        entry.state = match pending.result {
            Ok(asset) => State::Waiting(asset),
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
    }

    fn remove(&mut self, key: &AssetKey) {
        if let Some(Entry {
            state: State::Admitted(gpu),
            ..
        }) = self.entries.remove(key)
        {
            self.stats.reserved_bytes -= gpu.reserved;
            self.stats.resident_bytes -= gpu.resident;
        }
    }

    fn admit(&mut self, key: &AssetKey, budget: u64) {
        let Some(Entry {
            state: State::Waiting(asset),
            ..
        }) = self.entries.get(key)
        else {
            return;
        };
        let group = asset.pages.iter().map(|p| p.rgba.len() as u64).sum::<u64>();
        if group > budget {
            self.entries.get_mut(key).unwrap().state = State::ExceedsBudget;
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
        entry.state = State::Admitted(GpuModel {
            targets: HashMap::new(),
            asset,
            textures: Vec::new(),
            reserved: group,
            resident: 0,
            since: Instant::now(),
        });
    }

    fn upload(&mut self, renderer: &mut dyn RenderBackend, limit: usize) -> bool {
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
                let bytes = page.rgba.len() as u64;
                let bitmap = Bitmap::new(page.width, page.height, BitmapFormat::Rgba, page.rgba);
                let started = Instant::now();
                let result = renderer.register_bitmap(bitmap);
                self.stats.upload_ns += started.elapsed().as_nanos() as u64;
                match result {
                    Ok(texture) => {
                        gpu.textures.push(texture);
                        gpu.reserved -= bytes;
                        self.stats.reserved_bytes -= bytes;
                        gpu.resident += bytes;
                        self.stats.resident_bytes += bytes;
                        self.stats.uploaded_pages += 1;
                        if gpu.asset.pages.is_empty() {
                            changed = true;
                            gpu.since = Instant::now();
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error,"Spine page upload failed");
                        errors.push(key.clone());
                        break;
                    }
                }
            }
        }
        for key in errors {
            let entry = &mut self.entries.get_mut(&key).unwrap();
            if let State::Admitted(gpu) = std::mem::replace(&mut entry.state, State::Failed) {
                self.stats.reserved_bytes -= gpu.reserved;
                self.stats.resident_bytes -= gpu.resident;
            }
            self.stats.fallback_fetch_failed += 1;
        }
        if self.stats.reserved_bytes > 0 {
            aola_h5_pet::wake();
        }
        changed
    }

    fn official(&self, url: &str) -> bool {
        matches!(self.sources.get(url), Some((Source::Official, _)))
    }

    fn needed(&mut self, request: &SpineRequest) {
        let retry = matches!(self.entries.get(&request.key).map(|e| &e.state),Some(State::Retry(t)) if Instant::now()>=*t);
        if retry {
            self.remove(&request.key);
        }
        if !self.entries.contains_key(&request.key)
            && !self.wanted.contains_key(&request.key)
            && let Some(epochs) = Epochs::current(request.is_battle)
        {
            self.wanted
                .insert(request.key.clone(), (request.clone(), epochs));
            aola_h5_pet::wake();
        }
    }

    pub fn active(&mut self, url: &str, req: &SpineRequest) -> bool {
        if !self.stats.enabled || self.limits.is_none() || !self.official(url) {
            return false;
        }
        self.needed(req);
        self.entries
            .get(&req.key)
            .is_some_and(|e| matches!(&e.state,State::Admitted(g) if g.asset.pages.is_empty()))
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
        let visual = aola_h5_pet::visual_epoch();
        let mut changed = self.visual_epoch != visual;
        self.visual_epoch = visual;
        let stale: Vec<_> = self
            .entries
            .iter()
            .filter(|(_, e)| {
                clear || trim && e.battle || Some(e.epochs) != Epochs::current(e.battle)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            self.remove(&key);
            changed = true;
        }
        if clear || trim {
            self.wanted
                .retain(|_, (req, _)| !clear && !(trim && req.is_battle));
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
                        && self.limits.is_some()
                        && let Some(req) = url.parse().ok().and_then(|u| parse_spine_request(&u))
                        && epochs == Epochs::current(req.is_battle)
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
            if Some(epochs) == Epochs::current(req.is_battle) && self.limits.is_some() {
                self.entries.insert(
                    key,
                    Entry {
                        epochs,
                        battle: req.is_battle,
                        state: State::Loading,
                        last_used_frame: self.frame,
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
            self.admit(&key, aola_h5_pet::gpu_budget());
        }
        if self.upload(renderer, aola_h5_pet::uploads_per_frame()) {
            aola_h5_pet::invalidate_visuals();
            changed = true;
        }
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
        parent: usize,
        local: ruffle_render::matrix::Matrix,
        commands: &mut CommandList,
        mut root: Transform,
    ) -> bool {
        if matches!(self.sources.get(url), Some((Source::Custom, _))) {
            self.stats.fallback_custom_model += 1;
            return false;
        }
        if !self.active(url, req) {
            if self.official(url)
                && self.entries.get(&req.key).is_none_or(|e| {
                    matches!(
                        &e.state,
                        State::Loading | State::Waiting(_) | State::Admitted(_)
                    )
                })
            {
                self.stats.fallback_pending_upload += 1;
            }
            return false;
        }
        let entry = self.entries.get_mut(&req.key).unwrap();
        if Some(entry.epochs) != Epochs::current(entry.battle) {
            return false;
        }
        entry.last_used_frame = self.frame;
        let State::Admitted(gpu) = &mut entry.state else {
            return false;
        };
        if commands.drawing_mask()
            || root.perspective_projection.is_some()
            || root.color_transform != ColorTransform::IDENTITY
        {
            self.stats.fallback_render_context += 1;
            return false;
        }
        let model = &gpu.asset.model;
        let Some(duration) = model.duration(&binding.animation) else {
            return false;
        };
        if size.0 == 0 || size.1 == 0 {
            return false;
        }
        let Some(inverse) = local.inverse() else {
            return false;
        };
        // The Bitmap crop can change on every Flash frame. Retain its first rectangle
        // in the owning container and still follow that container's current transform.
        gpu.targets
            .retain(|_, t| self.frame.saturating_sub(t.last_frame) <= 1);
        let side = binding.is_battle && binding.animation.starts_with("2_");
        let target = gpu
            .targets
            .entry((parent, side))
            .or_insert_with(|| FlashTarget {
                action: binding.animation.clone(),
                action_since: Instant::now(),
                bounds: visible_bounds().unwrap_or((0.0, 0.0, size.0 as f32, size.1 as f32)),
                x: local.tx,
                y: local.ty,
                last_frame: self.frame,
            });
        target.last_frame = self.frame;
        root.matrix = root.matrix
            * inverse
            * ruffle_render::matrix::Matrix {
                tx: target.x,
                ty: target.y,
                ..local
            };
        let (scale, dx, dy) = registration::fit(
            model.registration_bounds(binding.is_battle, side),
            target.bounds,
            binding.is_battle,
        );
        let time = if binding.is_battle {
            if target.action != binding.animation {
                target.action.clone_from(&binding.animation);
                target.action_since = Instant::now();
            }
            match binding.frame_idx {
                Some(frame) => (frame as f32 / model.fps).min(duration),
                None => target.action_since.elapsed().as_secs_f32() % duration.max(0.001),
            }
        } else {
            gpu.since.elapsed().as_secs_f32() % duration.max(0.001)
        };
        let started = Instant::now();
        let batches = self.scratch.evaluate(model, &binding.animation, time);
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
        let mut group = CommandList::new();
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
            group.render_textured_mesh(TexturedMesh {
                bitmap: gpu.textures[b.page].clone(),
                vertices,
                indices: b.indices.clone(),
                bounds,
                transform,
                blend_mode: b.blend,
            });
        }
        commands.blend(group, RenderBlendMode::Builtin(BlendMode::Layer));
        self.stats.takeover_draws += 1;
        true
    }
}
