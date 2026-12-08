use ruffle_core::aola_h5_pet::{self, Epochs};
use ruffle_core::aola_spine::{
    AssetKey, DecodedAsset, LoadError, PendingSpineAsset, Source, SpineEvent, SpineRequest,
    decode_spine, parse_atlas_page_filenames,
};
use ruffle_core::backend::navigator::OwnedFuture;
use ruffle_core::loader::Error;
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
    client: Option<reqwest::Client>,
    in_flight: HashMap<AssetKey, Epochs>,
    sender: Sender<SpineEvent>,
    receiver: Receiver<SpineEvent>,
}
impl SpineSource {
    pub fn new(directory: PathBuf, client: Option<reqwest::Client>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            serial: Default::default(),
            directory,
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
        let dir = self
            .directory
            .join(request.key.spine_key.replace(':', "-"))
            .join(&request.stem);
        let sender = self.sender.clone();
        let client = self.client.clone();
        Some(Box::pin(async move {
            let result = prepare(dir, client, &request).await;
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
        let json = read(dir, (&format!("{stem}.json"), JSON)).map_err(fetch_error)?;
        let atlas =
            String::from_utf8(read(dir, (&format!("{stem}.atlas"), ATLAS)).map_err(fetch_error)?)
                .map_err(fetch_error)?;
        let mut pages = Vec::new();
        let mut remaining = MAX_GROUP;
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

async fn prepare(
    dir: PathBuf,
    client: Option<reqwest::Client>,
    req: &SpineRequest,
) -> Result<DecodedAsset, LoadError> {
    let cache = dir.clone();
    let stem = req.stem.clone();
    let legacy = (!req.is_battle)
        .then(|| {
            dir.parent()?
                .parent()
                .map(|root| root.join(req.key.target_id.to_string()))
        })
        .flatten();
    let cached = tokio::task::spawn_blocking(move || {
        let f = Files::read(&cache, &stem).or_else(|e| match legacy {
            Some(path) => Files::read(&path, &stem),
            None => Err(e),
        })?;
        decode_spine(&f.json, &f.atlas, &f.pages)
    })
    .await
    .map_err(fetch_error)?;
    match cached {
        Ok(asset) => return Ok(asset),
        Err(LoadError::CpuBudget) => return Err(LoadError::CpuBudget),
        Err(_) => {}
    }
    let client = client.ok_or_else(|| fetch_error("H5 cache miss, HTTPS unavailable"))?;
    let stem = req.stem.clone();
    let base = &req.base_url;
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
        let mut source = SpineSource::new(root.path().into(), None);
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
    async fn aola_spine_disk_groups_decode_both_kinds_and_post_epoch_tagged_results() {
        let tmp = tempfile::tempdir().unwrap();
        let mut source = SpineSource::new(tmp.path().into(), None);
        for path in [
            "peticon/movie/type2/petmovie411/petmovie411_0.swf",
            "fightassets/bitmap/pet712_2_0.swf",
        ] {
            let url = format!("https://aola.100bt.com/play/{path}");
            let req = ruffle_core::aola_spine::parse_spine_request(&url.parse().unwrap()).unwrap();
            let dir = tmp
                .path()
                .join(req.key.spine_key.replace(':', "-"))
                .join(&req.stem);
            let files=Files {json:br#"{"skeleton":{"spine":"4.1"},"bones":[{"name":"root"}],"slots":[{"name":"body","bone":"root","attachment":"body"}],"skins":[{"name":"default","attachments":{"body":{"body":{"width":1,"height":1}}}}],"animations":{"0":{},"2_0":{}}}"#.to_vec(),
                atlas:"page.png\nsize: 1,1\nbody\nbounds: 0,0,1,1\n\nextra.png\nsize: 1,1\n".into(),
                pages:vec![PIXEL.to_vec();2]};
            std::fs::create_dir_all(&dir).unwrap(); // repair an incomplete group
            files.publish(&dir, &req.stem).unwrap();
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
    const PIXEL: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
}
