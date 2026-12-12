//! Serve adapted Aola resources without putting them in the official URL cache.

use super::aola_morph_transform::{self, MorphKind};
use super::fetch::{self, MovieBodyFilter, Response, ResponseBody};
use super::spawn_tokio;
use crate::backends::aoqi_cache::{AdaptedKey, AoqiCache, numeric_version};
use quick_xml::{Reader, events::Event};
use ruffle_core::backend::navigator::{NavigationMethod, Request, SuccessResponse};
use ruffle_core::wx_observer;
use ruffle_core::swf::{self, Tag};
use std::collections::{HashMap, VecDeque};
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use url::Url;

const OFFICIAL_HOST: &str = "aola.100bt.com";
const BACKPACK: &str = "peticon/movie/type0/";
const BATTLE: &str = "fightassets/bitmap/";
const FIGHT_HEAD_ICON: &str = "peticon/petfighticon/peticon";
const LEGACY_HEAD_ICON: &str = "peticon/peticon";
const POSTER: &str = "pet/petskin/background/";
const VERSION_CLASS: &[u8] = b"mmo.versiondata.VersionData_versionClass";
// VersManager.getVersion uses this SWF version when setVersionXml has no row.
const NATIVE_DEFAULT_VERSION: &str = "1210";
const MAX_CATALOG_BYTES: u32 = 16 * 1024 * 1024;
const MAX_TARGET_BYTES: usize = 128 * 1024 * 1024;

type FetchError = Box<dyn std::error::Error + Send + Sync>;
type Versions = HashMap<String, Option<String>>;
pub(super) type Catalog = Arc<RwLock<CatalogContents>>;

#[derive(Default)]
pub(super) struct CatalogContents {
    base: Option<Versions>,
    startup: Versions,
}

impl CatalogContents {
    fn target_version(&self, name: &str) -> Option<String> {
        let base = self.base.as_ref()?;
        self.startup.get(name).or_else(|| base.get(name)).cloned()
            .unwrap_or_else(|| Some(NATIVE_DEFAULT_VERSION.to_owned()))
    }
}

#[derive(Clone, Copy)]
#[derive(PartialEq, Eq)]
enum CatalogSource { Base, Startup }

fn catalog_source(url: &Url) -> Option<CatalogSource> {
    let path = url.path().strip_prefix("/play/")?;
    if path == "start.xml" { return Some(CatalogSource::Startup); }
    let (file, versioned) = path.split_once('~')?;
    let (version, extension) = versioned.split_once('.')?;
    if !numeric_version(version) { return None; }
    match (file, extension) {
        ("versiondata", "swf") => Some(CatalogSource::Base),
        ("start", "xml") => Some(CatalogSource::Startup),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Selection {
    source: u32,
    target: u32,
    kind: MorphKind,
}

pub(super) fn try_match(request: &Request, url: &Url) -> Option<Selection> {
    let (source, kind) = parse_versioned_asset(url)?;
    if !AoqiCache::accepts_request(request, url) {
        return None;
    }
    let rules = wx_observer::morph_rule_snapshot();
    let target = match kind {
        MorphKind::Backpack { .. } if rules.enabled => rules.backpack_map.get(&source),
        MorphKind::Battle { face, .. } if face == 2 || rules.enemy_enabled => {
            rules.battle_map.get(&source)
        }
        MorphKind::HeadIcon { .. } => rules.head_icon_map.get(&source),
        // The backpack drives the native poster request with its visual skin ID.
        _ => None,
    };
    let target = target.copied().filter(|&id| id != 0 && id != source)?;
    Some(Selection { source, target, kind })
}

pub(super) fn parse_versioned_asset(url: &Url) -> Option<(u32, MorphKind)> {
    if !official(url) { return None; }
    let path = url.path().strip_prefix("/play/")?.strip_suffix(".swf")?;
    let (name, version) = path.rsplit_once('~')?;
    if !numeric_version(version) { return None; }
    parse_asset(name)
}

fn official(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.host_str() == Some(OFFICIAL_HOST)
        && url.port().is_none() && url.username().is_empty() && url.password().is_none()
        && url.fragment().is_none()
}

fn id(text: &str) -> Option<u32> {
    if text.starts_with('0') || !text.bytes().all(|byte| byte.is_ascii_digit()) { return None; }
    text.parse().ok()
}

fn parse_asset(path: &str) -> Option<(u32, MorphKind)> {
    if let Some(path) = path.strip_prefix(BACKPACK) {
        let (directory, filename) = path.split_once('/')?;
        let (stem, index) = filename.rsplit_once('_')?;
        if directory != stem { return None; }
        let source = id(stem.strip_prefix("petmovie")?)?;
        let index = match index { "0" => 0, "1" => 1, "2" => 2, "3" => 3, _ => return None };
        Some((source, MorphKind::Backpack { index }))
    } else if let Some(path) = path.strip_prefix(BATTLE) {
        let (directory, filename) = path.split_once('/')?;
        let (stem_face, part) = filename.rsplit_once('_')?;
        let (stem, face) = stem_face.rsplit_once('_')?;
        if directory != stem { return None; }
        let source = id(stem.strip_prefix("pet")?)?;
        let face = match face { "1" => 1, "2" => 2, _ => return None };
        let part = match part { "0" => 0, "1" => 1, "2" => 2, _ => return None };
        Some((source, MorphKind::Battle { face, part }))
    } else if let Some(source) = path.strip_prefix(FIGHT_HEAD_ICON) {
        Some((id(source)?, MorphKind::HeadIcon { legacy: false }))
    } else if let Some(source) = path.strip_prefix(LEGACY_HEAD_ICON) {
        Some((id(source)?, MorphKind::HeadIcon { legacy: true }))
    } else {
        let source = id(path.strip_prefix(POSTER)?.strip_prefix("petskinbackground")?)?;
        Some((source, MorphKind::Poster))
    }
}

fn asset_name(id: u32, kind: MorphKind) -> String {
    match kind {
        MorphKind::Backpack { index } => format!("{BACKPACK}petmovie{id}/petmovie{id}_{index}"),
        MorphKind::Battle { face, part } => format!("{BATTLE}pet{id}/pet{id}_{face}_{part}"),
        MorphKind::HeadIcon { legacy: false } => format!("{FIGHT_HEAD_ICON}{id}"),
        MorphKind::HeadIcon { legacy: true } => format!("{LEGACY_HEAD_ICON}{id}"),
        MorphKind::Poster => format!("{POSTER}petskinbackground{id}"),
    }
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum ModelGroup {
    Backpack,
    Battle(u8),
}

impl ModelGroup {
    fn from_kind(kind: MorphKind) -> Option<(Self, u8)> {
        match kind {
            MorphKind::Backpack { index } => Some((Self::Backpack, index)),
            MorphKind::Battle { face, part } => Some((Self::Battle(face), part)),
            _ => None,
        }
    }

    fn kind(self, part: u8) -> MorphKind {
        match self {
            Self::Backpack => MorphKind::Backpack { index: part },
            Self::Battle(face) => MorphKind::Battle { face, part },
        }
    }

    fn name(self, pet_id: u32) -> String {
        match self {
            Self::Backpack => format!(".{pet_id}-backpack"),
            Self::Battle(face) => format!(".{pet_id}-battle-{face}"),
        }
    }

    fn filenames(self, pet_id: u32) -> impl Iterator<Item = String> {
        let (stem, count) = match self {
            Self::Backpack => (format!("petmovie{pet_id}"), 4),
            Self::Battle(face) => (format!("pet{pet_id}_{face}"), 3),
        };
        (0..count).map(move |part| format!("{stem}_{part}.swf"))
    }
}

type ModelGroups = HashMap<(u32, u32, ModelGroup), Arc<tokio::sync::Mutex<GroupState>>>;

#[derive(Default)]
enum GroupState {
    #[default]
    Unchecked,
    Official,
    Custom(Vec<ModelPart>),
}

// ModelGroup and part together identify the full MorphKind, including battle face.
#[derive(Clone, Copy, PartialEq, Eq)]
struct TransformKey {
    source: u32,
    target: u32,
    group: ModelGroup,
    part: u8,
    length: u64,
    modified: SystemTime,
}

#[derive(Default)]
struct TransformedCache {
    entries: VecDeque<(TransformKey, Arc<Vec<u8>>)>,
    bytes: usize,
}

impl TransformedCache {
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    const MAX_ENTRIES: usize = 16;

    fn get(&mut self, key: TransformKey) -> Option<Arc<Vec<u8>>> {
        let index = self.entries.iter().position(|(k, _)| *k == key)?;
        let entry = self.entries.remove(index).unwrap();
        let bytes = entry.1.clone();
        self.entries.push_back(entry);
        Some(bytes)
    }

    // The per-group lock serializes a miss and its insertion for this key.
    fn insert(&mut self, key: TransformKey, value: Arc<Vec<u8>>) {
        if value.len() > Self::MAX_BYTES { return; }
        self.bytes += value.len();
        self.entries.push_back((key, value));
        while self.bytes > Self::MAX_BYTES || self.entries.len() > Self::MAX_ENTRIES {
            self.bytes -= self.entries.pop_front().unwrap().1.len();
        }
    }
}

#[derive(Clone)]
pub(super) struct CustomModels {
    root: PathBuf,
    groups: Arc<Mutex<ModelGroups>>,
    transformed: Arc<Mutex<TransformedCache>>,
    permits: Arc<Semaphore>,
    #[cfg(test)]
    probe: Option<tokio::sync::mpsc::UnboundedSender<TransformEvent>>,
}

#[cfg(test)]
#[derive(Debug)]
enum TransformEvent { Waiting, Entered(std::sync::mpsc::Sender<()>) }

impl CustomModels {
    #[cfg(test)]
    fn pause_in_transform(&self) {
        if let Some(probe) = &self.probe {
            let (resume, paused) = std::sync::mpsc::channel();
            probe.send(TransformEvent::Entered(resume)).unwrap();
            paused.recv().unwrap();
        }
    }

    async fn transform_permit(&self) -> Result<OwnedSemaphorePermit, tokio::sync::AcquireError> {
        let permit = self.permits.clone().acquire_owned();
        #[cfg(test)]
        if let Some(probe) = &self.probe {
            let mut permit = std::pin::pin!(permit);
            if let Some(ready) = futures_lite::future::poll_once(&mut permit).await {
                return ready;
            }
            // Report only a real Pending poll; resume the same queued acquisition.
            probe.send(TransformEvent::Waiting).unwrap();
            return permit.await;
        }
        permit.await
    }

    pub(super) fn for_aola(cache_root: &Path) -> Option<Self> {
        let root = std::env::var_os("AOLA_CUSTOM_MODEL_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| cache_root.parent().map(|root| root.join("custom-models")))?;
        Self::new(root)
    }

    pub(super) fn new(root: PathBuf) -> Option<Self> {
        root.is_dir().then(|| Self {
            root, groups: Default::default(), transformed: Default::default(),
            permits: aola_morph_transform::TRANSFORM_SEMAPHORE.clone(),
            #[cfg(test)]
            probe: None,
        })
    }

    pub(super) async fn replace(
        self, url: &Url, morph: Option<Selection>,
    ) -> Option<Box<dyn SuccessResponse>> {
        let (source, kind) = parse_versioned_asset(url)?;
        let selection = morph.unwrap_or(Selection { source, target: source, kind });
        let (group, part) = ModelGroup::from_kind(kind)?;
        let result: Result<Option<Vec<u8>>, FetchError> = spawn_tokio(async move {
            let slot = self.groups.lock().unwrap()
                .entry((selection.source, selection.target, group)).or_default().clone();
            let mut state = slot.lock_owned().await;
            let cached = match &*state {
                GroupState::Official => return Ok(None),
                GroupState::Unchecked => {
                    // Missing, incomplete or invalid candidates stay official for this group.
                    *state = GroupState::Official;
                    let root = self.root.clone();
                    let candidates = tokio::task::spawn_blocking(move ||
                        probe_model_group(&root, selection.target, group)).await??;
                    let Some(files) = candidates else { return Ok(None); };
                    let permit = self.transform_permit().await?;
                    return tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        #[cfg(test)]
                        self.pause_in_transform();
                        let bytes = check_model_group(&files, selection, group, part)?;
                        self.cache_model(selection, group, part, &files, &bytes);
                        *state = GroupState::Custom(files);
                        Ok(Some(bytes))
                    }).await?;
                }
                GroupState::Custom(_) if selection.source == selection.target => None,
                GroupState::Custom(files) => {
                    let key = files[usize::from(part)].key(selection, group, part);
                    self.transformed.lock().unwrap().get(key)
                }
            };
            let permit = if selection.source != selection.target && cached.is_none() {
                Some(self.transform_permit().await?)
            } else {
                None
            };
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                let GroupState::Custom(files) = &*state else { unreachable!() };
                let result = self.read_checked_model(files, selection, group, part, cached);
                if result.is_err() { *state = GroupState::Official; }
                result.map(Some)
            }).await?
        }).await;
        match result {
            Ok(Some(bytes)) => {
                custom_model_diagnostic(selection, "custom-model-hit", bytes.len() as u64, "");
                Some(Box::new(Response {
                    url: url.to_string(), response_body: ResponseBody::File(Ok(bytes)),
                    text_encoding: None, status: 200, redirected: false,
                }))
            }
            Ok(None) => None,
            Err(error) => {
                custom_model_diagnostic(selection, "custom-model-fallback", 0, &error.to_string());
                None
            }
        }
    }

    fn cache_model(&self, selection: Selection, group: ModelGroup, part: u8, files: &[ModelPart], bytes: &[u8]) {
        if selection.source != selection.target && bytes.len() <= TransformedCache::MAX_BYTES {
            let key = files[usize::from(part)].key(selection, group, part);
            let value = Arc::new(bytes.to_vec());
            self.transformed.lock().unwrap().insert(key, value);
        }
    }

    fn read_checked_model(&self, files: &[ModelPart], selection: Selection, group: ModelGroup, part: u8, cached: Option<Arc<Vec<u8>>>)
        -> Result<Vec<u8>, FetchError>
    {
        for file in files { file.check()?; }
        let file = &files[usize::from(part)];
        if selection.source == selection.target { return Ok(file.read()?); }
        if let Some(bytes) = cached { return Ok((*bytes).clone()); }
        #[cfg(test)]
        self.pause_in_transform();
        let bytes = aola_morph_transform::transform_movie(file.read()?, selection.source, selection.target, selection.kind)?;
        self.cache_model(selection, group, part, files, &bytes);
        Ok(bytes)
    }
}

fn custom_model_diagnostic(selection: Selection, phase: &str, bytes: u64, reason: &str) {
    tracing::info!(target: "aola_morph_http", source = selection.source, target = selection.target,
        kind = ?selection.kind, result = phase, reason, bytes);
}

// A descriptor is the atomic publication point. A malformed descriptor must not
// fall back to the flat directory, which may contain a different generation.
fn resolve_custom_model_path(root: &Path, pet_id: u32, group: ModelGroup) -> io::Result<PathBuf> {
    let name = group.name(pet_id);
    let descriptor = root.join(format!("{name}.current"));
    let Some(metadata) = local_metadata(&descriptor)? else { return Ok(root.to_owned()); };
    if !metadata.is_file() || metadata.len() > 128 {
        return Err(io::Error::other("Invalid custom model descriptor"));
    }
    let mut directory = String::new();
    File::open(descriptor)?.take(129).read_to_string(&mut directory)?;
    let directory = directory.strip_suffix("\r\n").or_else(|| directory.strip_suffix('\n')).unwrap_or(&directory);
    if !directory.strip_prefix(&name).and_then(|tail| tail.strip_prefix('-')).is_some_and(|generation| {
        generation.len() == 32 && generation.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    }) {
        return Err(io::Error::other("Invalid custom model generation"));
    }
    let directory = root.join(directory);
    if !local_metadata(&directory)?.is_some_and(|metadata| metadata.is_dir()) {
        return Err(io::Error::other("Missing custom model generation"));
    }
    Ok(directory)
}

fn local_metadata(path: &Path) -> io::Result<Option<Metadata>> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return Err(io::Error::other("Custom model entry is a reparse point"));
        }
    }
    if metadata.file_type().is_symlink() {
        return Err(io::Error::other("Custom model entry is a symlink"));
    }
    Ok(Some(metadata))
}

struct ModelPart {
    path: PathBuf,
    length: u64,
    modified: SystemTime,
}

impl ModelPart {
    fn key(&self, selection: Selection, group: ModelGroup, part: u8) -> TransformKey {
        TransformKey { source: selection.source, target: selection.target, group, part,
            length: self.length, modified: self.modified }
    }

    fn matches(&self, metadata: &Metadata) -> bool {
        metadata.is_file() && metadata.len() == self.length && metadata.modified().ok() == Some(self.modified)
    }

    fn check(&self) -> io::Result<()> {
        if !local_metadata(&self.path)?.is_some_and(|metadata| self.matches(&metadata)) {
            return Err(io::Error::other("Custom model group changed during playback"));
        }
        Ok(())
    }

    fn read(&self) -> io::Result<Vec<u8>> {
        let file = File::open(&self.path)?;
        if !self.matches(&file.metadata()?) {
            return Err(io::Error::other("Custom model file changed during playback"));
        }
        let mut bytes = Vec::with_capacity(self.length as usize);
        file.take(self.length + 1).read_to_end(&mut bytes)?;
        self.check()?;
        if bytes.len() as u64 != self.length || !matches!(&bytes[..3], b"FWS" | b"CWS" | b"ZWS") {
            return Err(io::Error::other("Invalid custom model SWF header or length"));
        }
        Ok(bytes)
    }
}

fn probe_model_group(root: &Path, target: u32, group: ModelGroup) -> io::Result<Option<Vec<ModelPart>>> {
    let directory = resolve_custom_model_path(root, target, group)?;
    let mut files = Vec::new();
    for name in group.filenames(target) {
        let path = directory.join(name);
        let Some(metadata) = local_metadata(&path)? else {
            return Ok(None);
        };
        let length = metadata.len();
        if !metadata.is_file() || !(9..=MAX_TARGET_BYTES as u64).contains(&length) {
            return Err(io::Error::other("Invalid custom model file size or type"));
        }
        files.push(ModelPart { path, length, modified: metadata.modified()? });
    }
    Ok(Some(files))
}

fn check_model_group(
    files: &[ModelPart], selection: Selection, group: ModelGroup, requested: u8,
) -> Result<Vec<u8>, FetchError> {

    // Validate every sibling before selecting a local group. The complete SWF
    // container and export classes are checked with the same parser as morphing.
    let mut selected = Vec::new();
    for (part, file) in files.iter().enumerate() {
        let part = part as u8;
        let bytes = file.read()?;
        let direct = part == requested && selection.source == selection.target;
        if direct {
            selected = bytes.clone();
        }
        let adapted = aola_morph_transform::transform_movie(bytes, selection.source, selection.target, group.kind(part))?;
        if part == requested && !direct {
            selected = adapted;
        }
    }
    for file in files { file.check()?; }
    Ok(selected)
}

impl Selection {
    pub(super) async fn replace(
        self, original_url: &Url, cache: &AoqiCache, catalog: &Catalog,
        anonymous_client: Option<&reqwest::Client>,
    ) -> Option<Box<dyn SuccessResponse>> {
        let name = asset_name(self.target, self.kind);
        let version = catalog.read().ok().and_then(|catalog| catalog.target_version(&name));
        let result = match &version {
            None => Err(io::Error::new(io::ErrorKind::NotFound, "Target resource version missing").into()),
            Some(version) => self.load(original_url, cache, anonymous_client, &name, version).await,
        };
        match result {
            Ok((body, size, phase)) => {
                self.audit(version.as_deref().unwrap_or_default(), phase, "", size);
                Some(Box::new(Response {
                    url: original_url.to_string(), response_body: body,
                    text_encoding: None, status: 200, redirected: false,
                }))
            }
            Err(error) => {
                self.audit(version.as_deref().unwrap_or_default(), "official-fallback", &error.to_string(), 0);
                None
            }
        }
    }

    async fn load(
        self, original_url: &Url, cache: &AoqiCache, anonymous_client: Option<&reqwest::Client>,
        name: &str, version: &str,
    ) -> Result<(ResponseBody, u64, &'static str), FetchError> {
        let part = match self.kind {
            MorphKind::Backpack { index } => format!("backpack-{index}"),
            MorphKind::Battle { face, part } => format!("battle-{face}-{part}"),
            MorphKind::HeadIcon { legacy: false } => "head-icon".to_owned(),
            MorphKind::HeadIcon { legacy: true } => "head-icon-legacy".to_owned(),
            MorphKind::Poster => "poster".to_owned(),
        };
        let key = AdaptedKey::new(self.source, self.target, &part, version)
            .ok_or_else(|| io::Error::other("Invalid adapted cache key"))?;
        let owned_cache = cache.clone();
        let (key, hit) = spawn_tokio(async move {
            tokio::task::spawn_blocking(move || {
                let hit = owned_cache.open_adapted(&key)?;
                Ok::<_, io::Error>((key, hit))
            }).await
        }).await??;
        if let Some((file, length)) = hit {
            return Ok((ResponseBody::disk(file, length), length, "adapted-cache"));
        }

        let mut url = original_url.clone();
        url.set_path(&format!("/play/{name}~{version}.swf"));
        url.set_query(None);
        let target = target_bytes(cache, anonymous_client, url).await?;
        let adapted = aola_morph_transform::transform(target, self.source, self.target, self.kind).await?;
        let owned_cache = cache.clone();
        let adapted = spawn_tokio(async move {
            tokio::task::spawn_blocking(move || {
                let stored = owned_cache.store_adapted(&key, &adapted)?;
                if !stored {
                    tracing::debug!(target: "aola_morph_http", "Adapted cache publication skipped");
                }
                Ok::<_, io::Error>(adapted)
            }).await
        }).await??;
        let length = adapted.len() as u64;
        Ok((ResponseBody::File(Ok(adapted)), length, "transformed"))
    }

    fn audit(self, version: &str, result: &str, reason: &str, bytes: u64) {
        let (kind, face, part) = match self.kind {
            MorphKind::Backpack { index } => ("backpack", 0, index),
            MorphKind::Battle { face, part } => ("battle", face, part),
            MorphKind::HeadIcon { legacy: false } => ("head-icon", 0, 0),
            MorphKind::HeadIcon { legacy: true } => ("head-icon-legacy", 0, 0),
            MorphKind::Poster => ("poster", 0, 0),
        };
        tracing::info!(target: "aola_morph_http", source = u64::from(self.source),
            target = u64::from(self.target), kind, face = u64::from(face), part = u64::from(part),
            version, result, reason, bytes);
    }
}

async fn target_bytes(
    cache: &AoqiCache, anonymous_client: Option<&reqwest::Client>, url: Url,
) -> Result<Vec<u8>, FetchError> {
    let owned_cache = cache.clone();
    let cached_url = url.clone();
    let hit = spawn_tokio(async move {
        tokio::task::spawn_blocking(move || owned_cache.lookup(&cached_url)).await
    }).await??;
    if let Some(hit) = hit {
        let response_url = Url::parse(&hit.response_url)?;
        if response_url.path() == url.path() {
            return Ok(hit.bytes);
        }
    }
    let client = anonymous_client.cloned().ok_or_else(|| io::Error::other("Network unavailable"))?;
    let cache = cache.clone();
    spawn_tokio(async move {
        let mut response = client.get(url.clone()).timeout(Duration::from_secs(90)).send().await?;
        let status = response.status();
        if status != reqwest::StatusCode::OK {
            return Err(io::Error::other(format!("Target HTTP {status}")).into());
        }
        if response.url().path() != url.path() {
            return Err(io::Error::other("Target response has unexpected resource identity").into());
        }
        let policy = AoqiCache::response_policy(&url, response.url(), status.as_u16(), response.headers())
            .ok_or_else(|| io::Error::other("Target response is not a cacheable public resource"))?;
        let size = response.content_length().unwrap_or(0);
        if size > MAX_TARGET_BYTES as u64 { return Err(io::Error::other("Target body exceeds size limit").into()); }
        let mut bytes = Vec::with_capacity(size as usize);
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > MAX_TARGET_BYTES {
                return Err(io::Error::other("Target body exceeds size limit").into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(tokio::task::spawn_blocking(move || {
            cache.store(&url, &policy, &bytes)?;
            Ok::<_, io::Error>(bytes)
        }).await??)
    }).await
}

pub(super) fn is_catalog_request(request: &Request, url: &Url) -> bool {
    catalog_source(url).is_some() && official(url) && url.query().is_none()
        && request.method() == NavigationMethod::Get
}

pub(super) fn capture_catalog(
    catalog: Catalog, url: Url, response: Box<dyn SuccessResponse>,
) -> Box<dyn SuccessResponse> {
    if response.status() == 200 && let Some(source) = catalog_source(&url)
        && Url::parse(&response.url()).ok().is_some_and(|final_url| {
            official(&final_url) && (final_url == url
                || source == CatalogSource::Startup && final_url.path() == "/play/start.xml" && final_url.query().is_none())
        }) {
        fetch::filter_movie(response, CatalogResponse { catalog, url, source })
    } else {
        response
    }
}

struct CatalogResponse { catalog: Catalog, url: Url, source: CatalogSource }

impl MovieBodyFilter for CatalogResponse {
    async fn complete(self, bytes: Vec<u8>) -> Vec<u8> {
        let catalog = self.catalog;
        let url = self.url;
        let source = self.source;
        let bytes = Arc::new(bytes);
        let worker_bytes = bytes.clone();
        let parsed = spawn_tokio(async move {
            tokio::task::spawn_blocking(move || match source {
                CatalogSource::Base => decode_catalog(&worker_bytes).map(|entries| (entries, None)),
                CatalogSource::Startup => parse_versions(&worker_bytes, source)
                    .map(|entries| (entries, startup_status_slot(&worker_bytes))),
            }).await
        }).await.map_err(FetchError::from).and_then(|parsed| parsed);
        let mut bytes = Arc::into_inner(bytes).expect("catalog worker released response bytes");
        match parsed {
            Ok((entries, status)) => {
                if let Some(range) = status {
                    bytes.splice(range, b"<t>open</t>".iter().copied());
                }
                tracing::info!(target: "aola_morph_http", result = "catalog-ready", catalog_url = url.as_str(), entries = entries.len() as u64);
                if let Ok(mut slot) = catalog.write() {
                    match source {
                        CatalogSource::Base => slot.base = Some(entries),
                        CatalogSource::Startup => slot.startup = entries,
                    }
                }
            }
            Err(error) => tracing::warn!(target: "aola_morph_http", result = "catalog-failed", catalog_url = url.as_str(), reason = error.to_string().as_str()),
        }
        bytes
    }

    fn fallback(&self, reason: &'static str) {
        tracing::warn!(target: "aola_morph_http", result = "catalog-failed", catalog_url = self.url.as_str(), reason);
    }
}

// mmo.checkversion.Load reads r.t before choosing loader~lv.swf or loader~v.swf.
// Only adjust the player's copy. Keep version overrides and other sections byte-for-byte.
fn startup_status_slot(xml: &[u8]) -> Option<std::ops::Range<usize>> {
    // quick-xml reports byte positions after the UTF-8 BOM.
    let body = xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml);
    let offset = xml.len() - body.len();
    let mut reader = Reader::from_reader(body);
    let insert = loop {
        match reader.read_event().ok()? {
            Event::Start(tag) if tag.name().as_ref() == b"r" => break reader.buffer_position() as usize,
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
            Event::Text(text) if text.iter().all(u8::is_ascii_whitespace) => {}
            _ => return None,
        }
    };
    let mut status = None;
    let mut versioned = false;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                if matches!(event, Event::Start(_)) {
                    reader.read_to_end(tag.name()).ok()?;
                }
                match tag.name().as_ref() {
                    b"t" if status.is_none() => status = Some(start..reader.buffer_position() as usize),
                    b"t" => return None,
                    b"lv" | b"v" => versioned = true,
                    _ => {}
                }
            }
            Event::End(_) => {
                let slot = status.or_else(|| versioned.then_some(insert..insert))?;
                return Some(offset + slot.start..offset + slot.end);
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

fn decode_catalog(bytes: &[u8]) -> Result<Versions, FetchError> {
    let len = bytes.get(4..8).map(|len| u32::from_le_bytes(len.try_into().unwrap()));
    if !len.is_some_and(|len| (8..=MAX_CATALOG_BYTES).contains(&len)) {
        return Err(io::Error::other("Invalid version catalog SWF length").into());
    }
    let buffer = swf::decompress_swf(bytes)?;
    let movie = swf::parse_swf(&buffer)?;
    let id = movie.tags.iter().find_map(|tag| match tag {
        Tag::SymbolClass(classes) => classes.iter().find(|binding| binding.class_name.as_bytes() == VERSION_CLASS).map(|binding| binding.id),
        _ => None,
    }).ok_or_else(|| io::Error::other("Version catalog symbol absent"))?;
    let xml = movie.tags.iter().find_map(|tag| match tag {
        Tag::DefineBinaryData(data) if data.id == id => Some(data.data),
        _ => None,
    }).ok_or_else(|| io::Error::other("Version catalog XML absent"))?;
    parse_versions(xml, CatalogSource::Base)
}

fn parse_versions(xml: &[u8], source: CatalogSource) -> Result<Versions, FetchError> {
    if xml.len() > MAX_CATALOG_BYTES as usize { return Err(io::Error::other("Version XML exceeds size limit").into()); }
    let section = match source { CatalogSource::Base => b"version".as_slice(), CatalogSource::Startup => b"u".as_slice() };
    let mut reader = Reader::from_reader(xml);
    let mut in_versions = false;
    let mut entries = Versions::new();
    loop {
        match reader.read_event()? {
            Event::Start(tag) if tag.name().as_ref() == section => in_versions = true,
            Event::Empty(tag) if tag.name().as_ref() == section => return Ok(entries),
            Event::Empty(tag) | Event::Start(tag) if in_versions && tag.name().as_ref() == b"f" => {
                let name = tag.try_get_attribute("n")?;
                let version = tag.try_get_attribute("v")?;
                if let (Some(name), Some(version)) = (name, version) {
                    let name = std::str::from_utf8(&name.value)?;
                    let version = std::str::from_utf8(&version.value)?;
                    if parse_asset(name).is_some() {
                        let regional = source == CatalogSource::Startup
                            && tag.try_get_attribute("rn")?.is_some_and(|name| !name.value.is_empty());
                        let version = (!regional && numeric_version(version)).then(|| version.to_owned());
                        entries.insert(name.to_owned(), version);
                    }
                }
            }
            Event::End(tag) if tag.name().as_ref() == section => return Ok(entries),
            Event::Eof if !in_versions && source == CatalogSource::Startup => return Ok(entries),
            Event::Eof => return Err(io::Error::other("Incomplete version catalog XML").into()),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transformed_lru_bounds_and_recency() {
        let key = |source| TransformKey { source, target: 6044, group: ModelGroup::Backpack,
            part: 0, length: 99, modified: SystemTime::UNIX_EPOCH };
        let mut cache = TransformedCache::default();
        for id in 1..=16 { cache.insert(key(id), Arc::new(vec![0])); }
        assert!(cache.get(key(1)).is_some());
        cache.insert(key(17), Arc::new(vec![0]));
        assert!(cache.get(key(2)).is_none());
        assert!(cache.get(key(1)).is_some());
        assert_eq!((cache.entries.len(), cache.bytes), (16, 16));
        cache.insert(key(18), Arc::new(vec![0; TransformedCache::MAX_BYTES]));
        assert_eq!((cache.entries.len(), cache.bytes), (1, TransformedCache::MAX_BYTES));
        assert!(cache.get(key(1)).is_none());
        cache.insert(key(19), Arc::new(vec![0; TransformedCache::MAX_BYTES + 1]));
        assert!(cache.get(key(19)).is_none());
        assert!(cache.get(key(18)).is_some());
    }

    fn custom_backpack_fixture() -> (tempfile::TempDir, CustomModels, Selection, Url) {
        use super::aola_morph_transform::tests::fixture;
        use ruffle_core::swf::{Compression, TagCode};
        let temp = tempfile::tempdir().unwrap();
        let group = ModelGroup::Backpack;
        for (part, name) in group.filenames(6044).enumerate() {
            let frame = format!("mmo.peticon.movie.type0.PetMovie6044_{part}");
            let data = fixture(Compression::Zlib, TagCode::DoAbc2, &[&frame, "mmo.peticon.movie.type0.PetMovie6044Config"]);
            fs::write(temp.path().join(name), data).unwrap();
        }
        let models = CustomModels::new(temp.path().to_owned()).unwrap();
        let selection = Selection { source: 31, target: 6044, kind: group.kind(0) };
        let url = Url::parse(&format!("https://{OFFICIAL_HOST}/play/{}~1210.swf", asset_name(31, selection.kind))).unwrap();
        (temp, models, selection, url)
    }

    #[tokio::test]
    async fn custom_model_transform_permits_gate_cold_and_miss_but_allow_hits() {
        use tokio::sync::mpsc::{error::TryRecvError, unbounded_channel};
        use TransformEvent::{Entered, Waiting};

        let (_temp, mut models, selection, url) = custom_backpack_fixture();
        let permits = Arc::new(Semaphore::new(2));
        models.permits = permits.clone();
        let (probe, mut events) = unbounded_channel();
        models.probe = Some(probe);
        let fetch = || models.clone().replace(&url, Some(selection));
        let mut held = permits.acquire_many(2).await.unwrap();
        let mut first = None;
        for _ in 0..2 {
            // First validate the group cold, then repeat with only the transformed cache cleared.
            let mut pending = Box::pin(fetch());
            tokio::select! {
                event = events.recv() => assert!(matches!(event, Some(Waiting))),
                _ = &mut pending => panic!("request completed while both permits were held"),
            }
            assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
            drop(held.split(1).unwrap());
            let resume = tokio::select! {
                event = events.recv() => match event {
                    Some(Entered(resume)) => resume,
                    other => panic!("expected blocked transform, got {other:?}"),
                },
                _ = &mut pending => panic!("request completed before the transform probe"),
            };
            assert!(permits.try_acquire().is_err());
            resume.send(()).unwrap();
            let bytes = pending.await.unwrap().body().await.unwrap();
            assert!(permits.try_acquire().is_ok());
            if let Some(expected) = &first { assert_eq!(&bytes, expected); }

            held.merge(permits.acquire().await.unwrap());
            let hit = tokio::select! {
                result = fetch() => result.unwrap().body().await.unwrap(),
                event = events.recv() => panic!("cache hit entered transform path: {event:?}"),
            };
            assert_eq!(hit, bytes);
            assert!(matches!(events.try_recv(), Err(TryRecvError::Empty)));
            first = Some(bytes);
            *models.transformed.lock().unwrap() = TransformedCache::default();
        }
    }

    #[tokio::test]
    async fn custom_model_absent_or_incomplete_group_bypasses_full_semaphore() {
        let (temp, mut models, selection, url) = custom_backpack_fixture();
        let permits = Arc::new(Semaphore::new(2));
        models.permits = permits.clone();
        let (probe, mut events) = tokio::sync::mpsc::unbounded_channel();
        models.probe = Some(probe);
        let _held = permits.acquire_many(2).await.unwrap();
        fs::write(temp.path().join("petmovie6046_0.swf"), b"FWS partial group").unwrap();
        for target in [6045, 6046] {
            let request = Selection { target, ..selection };
            tokio::select! {
                result = models.clone().replace(&url, Some(request)) => assert!(result.is_none()),
                event = events.recv() => panic!("official fallback entered transform path: {event:?}"),
            }
            let slot = models.groups.lock().unwrap()[&(request.source, target, ModelGroup::Backpack)].clone();
            assert!(matches!(*slot.lock().await, GroupState::Official));
            assert!(matches!(events.try_recv(), Err(tokio::sync::mpsc::error::TryRecvError::Empty)));
        }
    }

    #[tokio::test]
    async fn transformed_hit_reuses_bytes_and_changed_sibling_pins_official() {
        let (temp, models, selection, url) = custom_backpack_fixture();
        let group = ModelGroup::Backpack;
        let fetch = || models.clone().replace(&url, Some(selection));
        let (first, concurrent) = tokio::join!(fetch(), fetch());
        let expected = first.unwrap().body().await.unwrap();
        assert_eq!(concurrent.unwrap().body().await.unwrap(), expected);
        // Deliberately hold this group while an unrelated source validates the same files.
        let slot = models.groups.lock().unwrap()[&(31, 6044, group)].clone();
        let held = slot.lock().await;
        let direct_url = Url::parse(&format!("https://{OFFICIAL_HOST}/play/{}~1210.swf", asset_name(6044, selection.kind))).unwrap();
        let direct = tokio::time::timeout(Duration::from_secs(5), models.clone().replace(&direct_url, None)).await.unwrap();
        assert!(direct.is_some());
        drop(held);
        // A distinctive cached payload proves the hit bypasses reading and transforming.
        {
            let mut cache = models.transformed.lock().unwrap();
            assert_eq!(cache.entries.len(), 1);
            cache.entries[0].1 = Arc::new(vec![42; expected.len()]);
        }
        assert_eq!(fetch().await.unwrap().body().await.unwrap(), vec![42; expected.len()]);
        let sibling = temp.path().join("petmovie6044_1.swf");
        let original = fs::read(&sibling).unwrap();
        fs::write(&sibling, b"changed").unwrap();
        assert!(fetch().await.is_none());
        fs::write(&sibling, original).unwrap();
        assert!(matches!(*slot.lock().await, GroupState::Official));
        assert!(fetch().await.is_none());
    }

    #[tokio::test]
    async fn cold_target_fetch_is_anonymous_and_cached() {
        use crate::backends::navigator::tests::new_test_backend;
        use reqwest::cookie::CookieStore;
        use ruffle_core::swf::Header;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
            time::timeout,
        };

        let target = Url::parse("http://aola.100bt.com/play/fightassets/bitmap/pet12345/pet12345_2_1~72.swf").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let temporary = tempfile::tempdir().unwrap();
        let cache = AoqiCache::new(temporary.path().to_owned()).unwrap();
        let mut backend = new_test_backend(false);
        backend.proxy = Some(reqwest::Proxy::all(format!("http://{address}")).unwrap());
        let backend = backend.with_aola_cache(cache.root().to_owned()).unwrap();
        let login_cookie = "session=synthetic-morph-login";
        backend.cookie_store.add_cookie_str(
            &format!("{login_cookie}; Domain=.100bt.com; Path=/"),
            &target,
        );
        assert_eq!(backend.cookie_store.cookies(&target).unwrap(), login_cookie);
        assert!(cache.lookup(&target).unwrap().is_none());

        let mut bytes = Vec::new();
        swf::write_swf(&Header::default_with_swf_version(18), &[], &mut bytes).unwrap();
        let reply = bytes.clone();
        let expected_request = format!("GET {target} HTTP/1.1");
        let proxy = tokio::spawn(async move {
            let (mut connection, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 8192);
                request.push(connection.read_u8().await.unwrap());
            }
            let request = std::str::from_utf8(&request).unwrap();
            assert_eq!(request.lines().next(), Some(expected_request.as_str()));
            assert!(!request.lines().any(|line| {
                line.split_once(':').is_some_and(|(name, _)| name.eq_ignore_ascii_case("cookie"))
            }));
            let headers = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nCache-Control: private, no-cache\r\nConnection: close\r\n\r\n",
                reply.len()
            );
            connection.write_all(headers.as_bytes()).await.unwrap();
            connection.write_all(&reply).await.unwrap();
        });

        let response = timeout(
            Duration::from_secs(5),
            target_bytes(&cache, backend.morph_client.as_ref(), target.clone()),
        ).await.unwrap().unwrap();
        proxy.await.unwrap();
        assert_eq!(response, bytes);
        assert_eq!(cache.lookup(&target).unwrap().unwrap().bytes, bytes);
    }

    #[test]
    fn only_exact_official_morph_paths_match() {
        let url = |path: &str| Url::parse(&format!("https://{OFFICIAL_HOST}/play/{path}")).unwrap();
        assert_eq!(parse_versioned_asset(&url("peticon/movie/type0/petmovie5336/petmovie5336_3~1210.swf")),
            Some((5336, MorphKind::Backpack { index: 3 })));
        assert_eq!(parse_versioned_asset(&url("fightassets/bitmap/pet5336/pet5336_2_0~1210.swf")),
            Some((5336, MorphKind::Battle { face: 2, part: 0 })));
        assert_eq!(parse_versioned_asset(&url("peticon/petfighticon/peticon5336~1210.swf")),
            Some((5336, MorphKind::HeadIcon { legacy: false })));
        assert_eq!(parse_versioned_asset(&url("peticon/peticon4167~1210.swf")),
            Some((4167, MorphKind::HeadIcon { legacy: true })));
        assert_eq!(parse_versioned_asset(&url("pet/petskin/background/petskinbackground1029~12.swf")),
            Some((1029, MorphKind::Poster)));
        for path in [
            "peticon/movie/type0/petmovie1/petmovie2_0~1210.swf",
            "peticon/movie/type1/petmovie1/petmovie1_0~1210.swf",
            "fightassets/bitmap/pet5336/pet5336_3_0~1210.swf",
            "fightassets/bitmap/pet5336/pet5336_1_3~1210.swf",
            "peticon/petfighticon/peticon5336_0~1210.swf",
            "peticon/peticon4167.swf",
            "peticon/peticon04167~1210.swf",
            "pet/petskin/background/petskinbackground1029~bad.swf",
        ] { assert!(parse_versioned_asset(&url(path)).is_none(), "{path}"); }
        let other = Url::parse("https://local.example/play/fightassets/bitmap/pet53/pet53_2_0~1210.swf").unwrap();
        assert!(parse_versioned_asset(&other).is_none());
    }

    #[tokio::test]
    async fn startup_status_only_changes_the_local_catalog_response() {
        let catalog = Catalog::default();
        let response = |path: &str, final_url: &str, status: u16, body: &str| {
            let url = Url::parse(&format!("https://aola.100bt.com/play/{path}")).unwrap();
            let response = Response {
                url: final_url.to_owned(), response_body: ResponseBody::File(Ok(body.as_bytes().to_vec())),
                text_encoding: None, status, redirected: final_url != url.as_str(),
            };
            assert!(is_catalog_request(&Request::get(url.to_string()), &url));
            capture_catalog(catalog.clone(), url, Box::new(response)).body()
        };
        let direct = "https://aola.100bt.com/play/start.xml";
        let timed = "https://aola.100bt.com/play/start~1797091012345.xml";
        let xml = r#"<r><t>maintenance</t><lv>22</lv><v>11</v><u><f n="peticon/peticon12345" v="83"/></u><m><t>other</t></m></r>"#;
        for (path, target) in [("start.xml", direct), ("start~1797091012345.xml", timed),
                               ("start~1797091012345.xml", direct)] {
            assert_eq!(response(path, target, 200, xml).await.unwrap(), xml.replace("maintenance", "open").as_bytes());
            assert_eq!(catalog.read().unwrap().startup["peticon/peticon12345"].as_deref(), Some("83"));
        }
        for (input, expected) in [
            ("<r><t>open</t><v>1</v></r>", "<r><t>open</t><v>1</v></r>"),
            ("<r><t/><v>1</v></r>", "<r><t>open</t><v>1</v></r>"),
            ("<r><v>1</v></r>", "<r><t>open</t><v>1</v></r>"),
            ("\u{feff}<?xml version='1.0'?><r>\n <lv>2</lv> <t><![CDATA[stop]]></t></r>",
             "\u{feff}<?xml version='1.0'?><r>\n <lv>2</lv> <t>open</t></r>"),
            ("<r><t>a</t><t>b</t></r>", "<r><t>a</t><t>b</t></r>"),
            ("<r><t>closed</t>", "<r><t>closed</t>"),
            ("<html><t>closed</t></html>", "<html><t>closed</t></html>"),
        ] {
            assert_eq!(response("start.xml", direct, 200, input).await.unwrap(), expected.as_bytes());
        }
        for (target, status) in [(direct, 503), ("https://example.org/play/start.xml", 200)] {
            assert_eq!(response("start.xml", target, status, xml).await.unwrap(), xml.as_bytes());
        }
    }

    #[test]
    fn uses_native_default_and_startup_overrides_only_after_base_catalog() {
        let target = "fightassets/bitmap/pet12345/pet12345_2_1";
        let unlisted = "fightassets/bitmap/pet12345/pet12345_2_2";
        let base = format!(r#"<version><f n="{target}" v="72" /></version>"#);
        let startup = format!(r#"<r><v>123</v><u><f n="{target}" v="83" /></u><m><f n="{target}" v="94" /></m></r>"#);
        let mut catalog = CatalogContents::default();
        assert!(catalog.target_version(target).is_none());
        catalog.base = Some(parse_versions(base.as_bytes(), CatalogSource::Base).unwrap());
        assert_eq!(catalog.target_version(target).as_deref(), Some("72"));
        assert_eq!(catalog.target_version(unlisted).as_deref(), Some("1210"));
        catalog.startup = parse_versions(startup.as_bytes(), CatalogSource::Startup).unwrap();
        assert_eq!(catalog.target_version(target).as_deref(), Some("83"));
        let regional = format!(r#"<r><u><f n="{target}" v="83" rn="variant" z="1;2" /></u></r>"#);
        catalog.startup = parse_versions(regional.as_bytes(), CatalogSource::Startup).unwrap();
        assert!(catalog.target_version(target).is_none());
    }
}
