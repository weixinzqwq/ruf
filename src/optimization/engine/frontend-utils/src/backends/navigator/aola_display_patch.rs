//! Apply display-only edits to complete responses for exact official resource versions.
use super::{aola_backpack_edits, aola_battle_edits, aola_lifecycle::decode_movie, aola_notice_edits, fetch};
use ruffle_core::backend::navigator::{NavigationMethod, Request, SuccessResponse};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use url::Url;

mod battle_profile { include!("aola_battle_profile.rs"); }
mod wx_supplied { include!("aola_wx_supplied.rs"); }
mod wx_archived { include!("aola_wx_archived.rs"); }
mod pet_edits { include!("aola_pet_lifecycle_edits.rs"); }

type ModelEdits = &'static [(usize, usize, &'static [u8])];

fn matches_model_overlay(base: &[u8], mut candidate: &[u8], edits: ModelEdits) -> bool {
    let mut cursor = 0;
    for &(at, removed, inserted) in edits {
        let Some(unchanged) = base.get(cursor..at) else { return false };
        let Some(rest) = candidate.strip_prefix(unchanged).and_then(|v| v.strip_prefix(inserted)) else { return false };
        let Some(next) = at.checked_add(removed) else { return false };
        cursor = next;
        candidate = rest;
    }
    base.get(cursor..) == Some(candidate)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Resource { Notice, Battle, SuppliedBackpack, ArchivedBackpack, PetDependency(&'static str) }

pub(super) struct Recipe {
    path: &'static str,
    version: &'static str,
    original_size: usize,
    movie_size: usize,
    edits: &'static [(usize, &'static [u8], &'static [u8])],
    resource: Resource,
}

pub(super) static NOTICE: Recipe = Recipe {
    path: "/play/messagesend/messagesendservice",
    version: "2026062579184482",
    original_size: 221_474,
    movie_size: 0x4a41f,
    edits: aola_notice_edits::EDITS,
    resource: Resource::Notice,
};

pub(super) static BATTLE: Recipe = Recipe {
    path: "/play/pet/petfightnew",
    version: battle_profile::VERSION,
    original_size: battle_profile::PACKED,
    movie_size: battle_profile::FWS,
    edits: battle_profile::BASE_EDITS,
    resource: Resource::Battle,
};

pub(super) static SUPPLIED_BACKPACK: Recipe = Recipe {
    path: "/play/pet/newpetpackage",
    version: "",
    original_size: 1_524_996,
    movie_size: 2_197_510,
    edits: aola_backpack_edits::SUPPLIED_EDITS,
    resource: Resource::SuppliedBackpack,
};

pub(super) static ARCHIVED_BACKPACK: Recipe = Recipe {
    path: "/play/pet/newpetpackage",
    version: "2026111953323155",
    original_size: 1_525_161,
    movie_size: 2_197_545,
    edits: aola_backpack_edits::ARCHIVED_EDITS,
    resource: Resource::ArchivedBackpack,
};

pub(super) static PET_DEPENDENCIES: [Recipe; 4] = [
    Recipe {
        path: "/play/library/interfaces", version: "2026121050380262",
        original_size: 1_127_595, movie_size: 3_134_780, edits: pet_edits::INTERFACES,
        resource: Resource::PetDependency("interfaces.swf"),
    },
    Recipe {
        path: "/play/play", version: "2026121050380262",
        original_size: 959_513, movie_size: 2_422_608, edits: pet_edits::PLAY,
        resource: Resource::PetDependency("play.swf"),
    },
    Recipe {
        path: "/play/pet/petwarehouse", version: "2026110521924920",
        original_size: 757_557, movie_size: 1_091_870, edits: pet_edits::PETWAREHOUSE,
        resource: Resource::PetDependency("petwarehouse.swf"),
    },
    Recipe {
        path: "/play/totebag/panel/totebag_code", version: "2026111247635694",
        original_size: 27_129, movie_size: 67_829, edits: pet_edits::TOTEBAG_CODE,
        resource: Resource::PetDependency("totebag_code.swf"),
    },
];

impl Recipe {
    pub(super) fn version_for_path(&self, path: &str) -> Option<&'static str> {
        (self.path == path && !self.version.is_empty()).then_some(self.version)
    }

    pub(super) fn audit(&self, source: &'static str, result: &'static str) {
        self.audit_version(source, result, self.version);
    }

    fn audit_version(&self, source: &'static str, result: &'static str, version: &str) {
        match self.resource {
            Resource::Notice => tracing::info!(target: "aola_notice", source, result, version),
            Resource::Battle => tracing::info!(target: "aola_battle", source, result, version),
            Resource::PetDependency(name) => tracing::info!(target: "aola_backpack", source, result, version, name),
            Resource::SuppliedBackpack | Resource::ArchivedBackpack => {
                let mode = if self.resource == Resource::SuppliedBackpack { "supplied" } else { "archived" };
                tracing::info!(target: "aola_backpack", source, result, version, mode);
            }
        }
    }

    fn matches_version(&self, version: &str) -> bool {
        if self.resource == Resource::SuppliedBackpack {
            // This reference was supplied under the official unversioned URL.
            // Other numeric versions must still match its complete packed body.
            version != ARCHIVED_BACKPACK.version
        } else {
            self.version == version
        }
    }

    fn official_version<'a>(&self, url: &'a Url) -> Option<&'a str> {
        if !matches!(url.scheme(), "http" | "https") || url.host_str() != Some("aola.100bt.com")
            || url.port().is_some() || !url.username().is_empty() || url.password().is_some()
            || url.fragment().is_some() {
            return None;
        }
        let suffix = url.path().strip_prefix(self.path)?.strip_suffix(".swf")?;
        if suffix.is_empty() { return Some(""); }
        let version = suffix.strip_prefix('~')?;
        (!version.is_empty() && version.len() <= 32 && version.bytes().all(|b| b.is_ascii_digit())).then_some(version)
    }

    pub(super) fn accepts(&self, request: &Request, url: &Url) -> bool {
        let Some(version) = self.official_version(url) else { return false };
        if !self.matches_version(version) {
            if !matches!(self.resource, Resource::SuppliedBackpack | Resource::ArchivedBackpack) {
                self.audit("request", "version-mismatch");
            }
            return false;
        }
        if request.method() != NavigationMethod::Get || request.body().is_some()
            || request.headers().keys().any(|name| name.eq_ignore_ascii_case("range")) {
            self.audit("request", "unsupported-request");
            return false;
        }
        true
    }

    fn build(&self, original: &[u8]) -> io::Result<Vec<u8>> {
        if original.len() != self.original_size {
            return Err(io::Error::other("unexpected display SWF size"));
        }
        let mut movie = Vec::with_capacity(self.movie_size);
        movie.extend_from_slice(b"FWS");
        movie.extend_from_slice(&original[3..8]);
        if matches!(self.resource, Resource::PetDependency(_)) && original.starts_with(b"CWS\x12") {
            let mut z = flate2::read::ZlibDecoder::new(&original[8..]);
            (&mut z).take(self.movie_size as u64 - 7).read_to_end(&mut movie)?;
            if movie.len() != self.movie_size || z.total_in() != original.len() as u64 - 8
                || original[4..8] != (self.movie_size as u32).to_le_bytes()
            {
                return Err(io::Error::other("unexpected compressed pet SWF"));
            }
        } else {
            movie.extend(decode_movie(original, self.movie_size)?);
        }
        let mut candidate = Vec::with_capacity(movie.len() + 512);
        let mut cursor = 0;
        for &(offset, removed, added) in self.edits {
            if offset < cursor || movie.get(offset..offset + removed.len()) != Some(removed) {
                return Err(io::Error::other("unrecognized display SWF body"));
            }
            candidate.extend_from_slice(&movie[cursor..offset]);
            candidate.extend_from_slice(added);
            cursor = offset + removed.len();
        }
        candidate.extend_from_slice(&movie[cursor..]);
        if candidate.get(4..8) != Some((candidate.len() as u32).to_le_bytes().as_slice()) {
            return Err(io::Error::other("inconsistent display candidate length"));
        }
        Ok(candidate)
    }
}

pub(super) struct DisplayPatch {
    pub(super) recipe: &'static Recipe,
    root: PathBuf,
    original: OnceLock<io::Result<Vec<u8>>>,
    candidate: OnceLock<io::Result<Vec<u8>>>,
}

impl DisplayPatch {
    pub(super) fn new(recipe: &'static Recipe, root: &Path) -> Self {
        Self { recipe, root: root.to_owned(), original: OnceLock::new(), candidate: OnceLock::new() }
    }

    fn original(&self) -> io::Result<&[u8]> {
        self.original.get_or_init(|| {
            let mut bytes = Vec::with_capacity(self.recipe.original_size);
            let name = match self.recipe.resource {
                Resource::SuppliedBackpack => "supplied.swf",
                Resource::ArchivedBackpack => "archived.swf",
                Resource::PetDependency(name) => name,
                _ => "original.swf",
            };
            std::fs::File::open(self.root.join(name))?
                .take(self.recipe.original_size as u64 + 1).read_to_end(&mut bytes)?;
            if bytes.len() != self.recipe.original_size {
                return Err(io::Error::other("unexpected display SWF size"));
            }
            Ok(bytes)
        }).as_deref().map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }

    pub(super) fn candidate(&self) -> io::Result<&[u8]> {
        self.candidate.get_or_init(|| {
            let base = self.recipe.build(self.original()?)?;
            if std::env::var("AOLA_WX_TOOLS").as_deref() != Ok("1") { return Ok(base); }
            let (name, edits): (_, ModelEdits) = match self.recipe.resource {
                Resource::Battle => ("wx-model.swf", battle_profile::MODEL_EDITS),
                Resource::SuppliedBackpack => ("supplied-wx.swf", wx_supplied::EDITS),
                Resource::ArchivedBackpack => ("archived-wx.swf", wx_archived::EDITS),
                Resource::Notice | Resource::PetDependency(_) => return Ok(base),
            };
            let expected = edits.iter().fold(base.len(), |n, &(_, removed, after)| n - removed + after.len());
            let mut model = Vec::new();
            let valid = std::fs::File::open(self.root.join(name)).and_then(|f| {
                f.take(expected as u64 + 1).read_to_end(&mut model)
            }).is_ok() && model.len() == expected && matches_model_overlay(&base, &model, edits);
            if valid {
                self.recipe.audit("wx-model", "profile-ready");
                Ok(model)
            } else {
                self.recipe.audit("wx-model", "missing-or-invalid");
                Ok(base)
            }
        })
            .as_deref().map_err(|error| io::Error::new(error.kind(), error.to_string()))
    }

    pub(super) fn select(&self, source: &'static str, version: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        let Ok(original) = self.original() else {
            self.recipe.audit_version(source, "invalid-reference", version);
            return None;
        };
        if original != bytes {
            self.recipe.audit_version(source, "source-mismatch", version);
            return None;
        }
        let Ok(candidate) = self.candidate() else {
            self.recipe.audit_version(source, "invalid-reference", version);
            return None;
        };
        self.recipe.audit_version(source, "hit", version);
        Some(candidate.to_vec())
    }
}

pub(super) fn wrap(
    patch: Option<Arc<DisplayPatch>>, source: &'static str, response: Box<dyn SuccessResponse>,
) -> Box<dyn SuccessResponse> {
    let Some(patch) = patch else { return response };
    let recipe = patch.recipe;
    let url = Url::parse(&response.url()).ok();
    let version = url.as_ref().and_then(|url| recipe.official_version(url)).filter(|v| recipe.matches_version(v));
    if let Some(version) = version && response.status() == 200 && !response.redirected() {
        return fetch::filter_movie(response, DisplaySelection { patch, source, version: version.to_owned() });
    }
    recipe.audit(source, "unexpected-response");
    response
}

struct DisplaySelection {
    patch: Arc<DisplayPatch>,
    source: &'static str,
    version: String,
}

impl fetch::MovieBodyFilter for DisplaySelection {
    async fn complete(self, bytes: Vec<u8>) -> Vec<u8> {
        if self.patch.recipe.resource == Resource::Notice {
            return self.patch.select(self.source, &self.version, &bytes).unwrap_or(bytes);
        }
        if bytes.len() != self.patch.recipe.original_size {
            self.fallback("source-mismatch");
            return bytes;
        }
        // Read, compare and decompress on the IO worker. Preserve the received
        // source even if the worker fails, and share a single build across loads.
        let official = Arc::new(bytes);
        let input = official.clone();
        let recipe = self.patch.recipe;
        let source = self.source;
        let result = tokio::task::spawn_blocking(move || self.patch.select(source, &self.version, &input)).await;
        result.unwrap_or_else(|_| {
            recipe.audit(source, "worker-failed");
            None
        }).unwrap_or_else(|| Arc::unwrap_or_clone(official))
    }

    fn fallback(&self, reason: &'static str) { self.patch.recipe.audit_version(self.source, reason, &self.version); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fetch::{Response, ResponseBody};
    use futures_lite::future::block_on;

    fn url() -> String { format!("https://aola.100bt.com{}~{}.swf", NOTICE.path, NOTICE.version) }

    #[test]
    fn model_overlay_requires_the_exact_insert_and_every_original_byte() {
        const EDITS: ModelEdits = &[(1, 1, b"XYZ"), (5, 0, b"!")];
        for (candidate, expected) in [
            (&b"aXYZcde!f"[..], true),
            (b"aXXZcde!f", false), (b"aXYZcdx!f", false), (b"aXYZcde!x", false),
            (b"aXYZcde!", false), (b"aXYZcde!fx", false), (b"abcdef", false),
        ] {
            assert_eq!(matches_model_overlay(b"abcdef", candidate, EDITS), expected);
        }
    }

    #[test]
    fn aola_notice_accepts_only_the_versioned_official_get() {
        for recipe in [&NOTICE, &BATTLE, &ARCHIVED_BACKPACK].into_iter().chain(&PET_DEPENDENCIES) {
            let official = format!("https://aola.100bt.com{}~{}.swf", recipe.path, recipe.version);
            let url = Url::parse(&official).unwrap();
            let get = Request::get(official.clone());
            assert!(recipe.accepts(&get, &url));
            for other in [official.replace("100bt.com", "100bt.com.test"), official.replace("100bt.com", "100bt.com:8000"),
                official.replace("//aola", "//user@aola"), official.replace(recipe.version, "123"),
                official.replace("~", "/"), official.replace(".swf", ".swf/other")] {
                assert!(!recipe.accepts(&get, &Url::parse(&other).unwrap()));
            }
            assert!(!recipe.accepts(&Request::post(official, None), &url));
            let mut range = get;
            range.set_headers([("Range".into(), "bytes=0-99".into())].into_iter().collect());
            assert!(!recipe.accepts(&range, &url));
        }
    }

    #[test]
    #[ignore = "requires the offline patch_pet_lifecycle.py output and the WX bundle"]
    fn aola_pet_lifecycle_matches_reviewed_movies_and_falls_back_on_drift() {
        let fixtures = PathBuf::from(std::env::var_os("AOLA_PET_FIXTURES").unwrap());
        let bundle = PathBuf::from(std::env::var_os("AOLA_PET_BUNDLE").unwrap());
        for recipe in &PET_DEPENDENCIES {
            let Resource::PetDependency(name) = recipe.resource else { unreachable!() };
            let patch = DisplayPatch::new(recipe, &bundle);
            let dir = fixtures.join(name.trim_end_matches(".swf"));
            let mut original = std::fs::read(dir.join("original.swf")).unwrap();
            let expected = std::fs::read(dir.join("candidate.swf")).unwrap();
            for source in ["network", "cache"] {
                let actual = patch.select(source, recipe.version, &original).unwrap();
                assert!(actual == expected, "{name} bytecode differs");
            }
            original[8] ^= 1;
            assert!(patch.select("cache", recipe.version, &original).is_none());
            assert!(DisplayPatch::new(recipe, &dir).candidate().is_err());
        }
        for (recipe, name) in [(&SUPPLIED_BACKPACK, "supplied"), (&ARCHIVED_BACKPACK, "archived")] {
            let patch = DisplayPatch::new(recipe, &bundle);
            let expected = std::fs::read(bundle.join(format!("{name}-wx.swf"))).unwrap();
            assert!(patch.candidate().unwrap() == expected, "stale {name} backpack");
        }
    }

    #[test]
    fn supplied_backpack_accepts_only_the_bare_or_other_numeric_official_get() {
        let bare = "https://aola.100bt.com/play/pet/newpetpackage.swf";
        for (url, expected) in [
            (bare.to_owned(), true),
            (bare.replace(".swf", "~123.swf"), true),
            (bare.replace(".swf", "~2026111953323155.swf"), false),
            (bare.replace(".swf", "~abc.swf"), false),
            (bare.replace(".swf", "~.swf"), false),
            (bare.replace("100bt.com", "100bt.com.test"), false),
        ] {
            let parsed = Url::parse(&url).unwrap();
            assert_eq!(SUPPLIED_BACKPACK.accepts(&Request::get(url), &parsed), expected);
        }
        let parsed = Url::parse(bare).unwrap();
        assert!(!SUPPLIED_BACKPACK.accepts(&Request::post(bare.to_owned(), None), &parsed));
        let mut range = Request::get(bare.to_owned());
        range.set_headers([("Range".into(), "bytes=0-99".into())].into_iter().collect());
        assert!(!SUPPLIED_BACKPACK.accepts(&range, &parsed));
    }

    #[tokio::test]
    async fn aola_battle_builds_only_for_verified_bytes_and_shares_one_candidate() {
        // ZWS envelope containing the LZMA-compressed text "synthetic battle body".
        let original = vec![90, 87, 83, 18, 29, 0, 0, 0, 31, 0, 0, 0, 93, 0, 0, 128,
            0, 0, 57, 158, 74, 1, 1, 252, 162, 252, 212, 28, 54, 95, 148, 55, 100,
            64, 237, 34, 58, 211, 81, 92, 200, 157, 149, 255, 242, 199, 48, 0];
        static EXAMPLE: Recipe = Recipe {
            path: "/test", version: "1", original_size: 48, movie_size: 29,
            edits: &[(28, b"y", b"!")], resource: Resource::Battle,
        };
        let expected = b"FWS\x12\x1d\0\0\0synthetic battle bod!";
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("original.swf"), &original).unwrap();
        let patch = Arc::new(DisplayPatch::new(&EXAMPLE, temp.path()));
        assert!(patch.original.get().is_none());

        let selection = || DisplaySelection { patch: patch.clone(), source: "network", version: "1".into() };
        let mut changed = original.clone();
        *changed.last_mut().unwrap() ^= 1;
        use fetch::MovieBodyFilter;
        assert!(selection().complete(changed.clone()).await == changed);
        assert!(patch.candidate.get().is_none());
        let (first, second) = futures_lite::future::zip(
            selection().complete(original.clone()), selection().complete(original)
        ).await;
        assert_eq!(first, expected);
        assert_eq!(second, expected);
        assert!(patch.candidate.get().is_some());
    }

    #[test]
    fn aola_notice_replaces_only_the_matching_complete_response() {
        fn response(input: &[u8], status: u16, redirected: bool) -> Box<dyn SuccessResponse> {
            Box::new(Response { url: url(), response_body: ResponseBody::File(Ok(input.to_vec())),
                text_encoding: None, status, redirected })
        }
        let patch = Arc::new(DisplayPatch::new(&NOTICE, Path::new(".")));
        patch.original.set(Ok(b"official".to_vec())).unwrap();
        patch.candidate.set(Ok(b"candidate".to_vec())).unwrap();
        for source in ["network", "cache"] {
            for (input, status, redirected, output) in [
                (&b"official"[..], 200, false, &b"candidate"[..]), (b"new-data", 200, false, b"new-data"),
                (b"official", 206, false, b"official"), (b"official", 200, true, b"official"),
            ] {
                let actual = wrap(Some(patch.clone()), source, response(input, status, redirected));
                assert_eq!(block_on(actual.body()).unwrap(), output);
            }
            let mut streamed = wrap(Some(patch.clone()), source, response(b"official", 200, false));
            assert_eq!(block_on(streamed.next_chunk()).unwrap().unwrap(), b"official");
            assert!(block_on(streamed.body()).unwrap().is_empty());
            assert_eq!(block_on(wrap(None, source, response(b"official", 200, false)).body()).unwrap(), b"official");
        }
        let mut foreign = response(b"official", 200, false);
        foreign.set_url(url().replace("aola.100bt.com", "different.test"));
        assert_eq!(block_on(wrap(Some(patch.clone()), "network", foreign).body()).unwrap(), b"official");
        let http = http::Response::builder().status(200).body(b"official".to_vec()).unwrap();
        let network = Box::new(Response { url: url(), status: 200, redirected: false, text_encoding: None,
            response_body: ResponseBody::Network(Arc::new(std::sync::Mutex::new(Some(reqwest::Response::from(http))))) });
        assert_eq!(block_on(wrap(Some(patch), "network", network).body()).unwrap(), b"candidate");
        assert!(NOTICE.build(&vec![0; NOTICE.original_size]).is_err());
    }

    #[tokio::test]
    async fn aola_weekly_notice_prefers_external_then_embedded_then_official() {
        use super::super::aola_weekly_patch::Manifest;
        use serde_json::json;
        use sha2::{Digest, Sha256};

        let temp = tempfile::tempdir().unwrap();
        let patches = temp.path().join("patches");
        std::fs::create_dir(&patches).unwrap();
        let official = b"official-notice";
        let external = b"FWS\x12\x17\0\0\0\x08\0\0\x18\x01\0\x43\x02\x01\0\0\x40\0\0\0";
        let embedded = b"embedded-notice";
        let candidate_file = patches.join("notice.fws.swf");
        std::fs::write(&candidate_file, external).unwrap();
        std::fs::write(patches.join("manifest.json"), json!({
            "schemaVersion": 1,
            "generatedAt": "2026-11-27T10:00:00Z",
            "entries": [{
                "resource": "notice", "path": NOTICE.path, "version": NOTICE.version,
                "officialSha256": format!("{:x}", Sha256::digest(official)),
                "candidateFile": "notice.fws.swf",
                "candidateSha256": format!("{:x}", Sha256::digest(external)),
            }],
        }).to_string()).unwrap();
        let manifest = Arc::new(Manifest::load(temp.path()));
        let display = Arc::new(DisplayPatch::new(&NOTICE, temp.path()));
        display.original.set(Ok(official.to_vec())).unwrap();
        display.candidate.set(Ok(embedded.to_vec())).unwrap();
        let url = Url::parse(&url()).unwrap();
        let request = Request::get(url.to_string());
        let load = |bytes: &[u8]| {
            let selection = manifest.requested(&request, &url, &[display.clone()], false, false).unwrap();
            selection.wrap(Box::new(Response {
                url: url.to_string(), response_body: ResponseBody::File(Ok(bytes.to_vec())),
                text_encoding: None, status: 200, redirected: false,
            }), "cache", Some(display.clone()), None).body()
        };
        assert_eq!(load(official).await.unwrap(), external);
        std::fs::write(&candidate_file, embedded).unwrap();
        assert_eq!(load(official).await.unwrap(), embedded);
        assert_eq!(load(b"changed-official").await.unwrap(), b"changed-official");
    }

    #[test]
    fn aola_notice_rejects_bad_bundles_and_compares_the_configured_fixture() {
        let temp = tempfile::tempdir().unwrap();
        assert!(DisplayPatch::new(&NOTICE, temp.path()).candidate().is_err());
        std::fs::write(temp.path().join("original.swf"), b"ZWS").unwrap();
        assert!(DisplayPatch::new(&NOTICE, temp.path()).candidate().is_err());

        // The offline packager can supply an independent reconstruction of the
        // real movie for byte-for-byte comparison in addition to the failure cases.
        if let Some(dir) = std::env::var_os("AOLA_TEST_NOTICE_FILES") {
            let root = Path::new(&dir);
            let expected = std::fs::read(root.join("messagesendservice-notice.swf")).unwrap();
            let patch = DisplayPatch::new(&NOTICE, root);
            assert_eq!(patch.candidate().unwrap(), expected.as_slice());
        }
    }
}
