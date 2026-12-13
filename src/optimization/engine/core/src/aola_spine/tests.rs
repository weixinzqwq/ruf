use super::*;
use std::path::Path;
#[test]
fn phase_one_6044_breathing_pose_and_multiply_window() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../6044/h5/backpack");
    let json = std::fs::read(sample.join("petmovie6044.json")).unwrap();
    let atlas = std::fs::read_to_string(sample.join("petmovie6044.atlas")).unwrap();
    let asset = SpineAsset::parse(&json, &atlas, &[(4096, 4096)]).unwrap();
    assert_eq!(asset.bone_count(), 502);
    assert_eq!(asset.duration("0").unwrap(), 8.0);
    let mut scratch = EvalScratch::default();
    for (time, multiply, count) in [(0.0, false, 7110), (3.0, true, 7679), (4.4, false, 8656)] {
        let batches = scratch.evaluate(&asset, "0", time);
        assert_eq!(
            batches
                .iter()
                .any(|batch| batch.blend == BlendMode::Multiply),
            multiply
        );
        assert_eq!(
            batches
                .iter()
                .map(|batch| batch.vertices.len())
                .sum::<usize>(),
            count
        );
        assert!(
            batches
                .iter()
                .flat_map(|batch| batch.vertices.iter().flatten())
                .all(|v| v.is_finite())
        );
    }

    // A geometry capture from the local Spine 3.7 WebGL runtime can be
    // supplied during acceptance to check every visible vertex and its UV.
    if let Some(oracle) = std::env::var_os("AOLA_SPINE_PHASE1_ORACLE") {
        #[derive(serde::Deserialize)]
        struct Sample {
            t: f32,
            vs: Vec<[f32; 4]>,
        }
        let samples: Vec<Sample> = serde_json::from_slice(&std::fs::read(oracle).unwrap()).unwrap();
        for sample in samples {
            let batches = scratch.evaluate(&asset, "0", sample.t);
            let actual: Vec<_> = batches
                .iter()
                .flat_map(|batch| batch.vertices.iter().map(|&[x, y, u, v]| [x, -y, u, v]))
                .collect();
            assert_eq!(actual.len(), sample.vs.len(), "t={}", sample.t);
            let mut max_error = 0.0_f32;
            let mut max_index = 0;
            for (index, (a, b)) in actual.iter().zip(&sample.vs).enumerate() {
                assert!(
                    (a[2] - b[2]).abs() < 1.0e-5 && (a[3] - b[3]).abs() < 1.0e-5,
                    "UV at {index} t={}",
                    sample.t
                );
                let error = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
                if error > max_error {
                    max_index = index;
                    max_error = error;
                }
            }
            println!(
                "6044 t={:.3}, {} vertices, max coordinate error {:.6} at {} ({:?} vs {:?})",
                sample.t,
                actual.len(),
                max_error,
                max_index,
                actual[max_index],
                sample.vs[max_index]
            );
            assert!(max_error < 0.1, "geometry mismatch at t={}", sample.t);
        }
    }
}

pub(super) const ATLAS: &str = "body.png\nsize: 4, 2\nbody\nbounds: 0,0,4,2\n\nwing.png\nsize: 2,4\npma: true\nwing\nrotate: 90\nbounds: 0,0,4,2\noffsets: 1,1,6,4\n";

pub(super) fn skeleton(version: &str) -> Vec<u8> {
    use serde_json::json;
    let attachments =
        json!({"a":{"body":{"width":4,"height":2}},"b":{"wing":{"width":6,"height":4}}});
    let skins = if version.starts_with("3.7") {
        json!({"default":attachments})
    } else {
        json!([{"name":"default","attachments":attachments}])
    };
    serde_json::to_vec(&json!({"skeleton":{"spine":version},"bones":[{"name":"root"}],
        "slots":[{"name":"a","bone":"root","attachment":"body"},{"name":"b","bone":"root","attachment":"wing","blend":"multiply","color":"80ff40c0"}],
        "skins":skins,"animations":{"0":{},"1_2":{"bones":{"root":{"translate":[{"x":1},{"time":1,"x":3}]}}},"2_1":{},"2_4":{}}
    })).unwrap()
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(w, h, image::Rgba([240, 80, 0, 128]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

#[test]
fn single_bone_ik_tracks_targets_under_mirrored_parents() {
    use serde_json::json;
    // A five-unit bone aims at (3, 4) in the parent's space. The marker is at its tip.
    for (sx, child_sx, shear) in [(1, 1, 0), (-1, 1, 0), (-2, 1, 0), (-1, -1, 15), (0, 1, 0)] {
        let mut fixture: serde_json::Value = serde_json::from_slice(&skeleton("3.7.89")).unwrap();
        fixture["bones"] = json!([
            {"name":"root"},
            {"name":"hip", "parent":"root", "x":10, "y":20, "rotation":90, "scaleX":sx},
            {"name":"leg", "parent":"hip", "x":2, "y":1, "length":5, "scaleX":child_sx, "shearX":shear},
            {"name":"target", "parent":"hip", "x":5, "y":5}
        ]);
        fixture["slots"][0]["bone"] = json!("leg");
        fixture["skins"]["default"]["a"]["body"]["x"] = json!(5);
        fixture["ik"] = json!([{"name":"foot", "bones":["leg"], "target":"target"}]);
        let model = SpineAsset::parse(&serde_json::to_vec(&fixture).unwrap(), ATLAS, &[(4, 2), (2, 4)]).unwrap();
        let mut scratch = EvalScratch::default();
        let vertices = &scratch.evaluate(&model, "0", 0.0)[0].vertices;
        let center = |axis: usize| vertices.iter().map(|v| v[axis]).sum::<f32>() / vertices.len() as f32;
        // A collapsed parent has no inverse. Keep the setup rotation and finite coordinates.
        let expected_x = if sx == 0 { 9.0 } else { 5.0 };
        assert!((center(0) - expected_x).abs() < 1e-4, "parent scale {sx}, child scale {child_sx}");
        assert!((center(1) + (20 + 5 * sx) as f32).abs() < 1e-4);
    }
}

fn asset() -> DecodedAsset {
    // Residency fixture with mirrored 4x2 and 2x4 pages.
    fixed_size_asset(&skeleton("3.8.99"), ATLAS, &[png(4, 2), png(2, 4)], 4)
}

// NullRenderer implements single-level registration. The fixture has two 4x2 RGBA8 pages.
const FIXTURE_PAGE_BYTES: u64 = 4 * 2 * 4;
const FIXTURE_MODEL_BYTES: u64 = 2 * FIXTURE_PAGE_BYTES;

#[test]
fn single_level_backend_reserves_only_base_texels() {
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let renderer = NullRenderer::new(ViewportDimensions { width: 8, height: 8, scale_factor: 1.0 });
    for levels in [1, 4, 16] {
        assert_eq!(renderer.mipmapped_bitmap_bytes(4, 2, levels), FIXTURE_PAGE_BYTES);
    }
    let mut manager = NativeSpineManager::default();
    let req = request(31, false);
    waiting(&mut manager, &req, Epochs { toggle: 1, rules: 0 });
    manager.admit(&req.key, FIXTURE_MODEL_BYTES, &renderer);
    assert_eq!(manager.stats.reserved_bytes, FIXTURE_MODEL_BYTES);
}

fn fixed_size_asset(json: &[u8], atlas: &str, pages: &[Vec<u8>], edge: u32) -> DecodedAsset {
    decode::decode_spine_with_budget(json, atlas, pages, Default::default(), edge,
        aola_h5_pet::cpu_budget(), aola_h5_pet::CpuReservation::acquire).unwrap()
}

#[test]
fn atlas_versions_battle_animation_and_page_blends() {
    assert_eq!(parse_atlas_page_filenames(ATLAS), ["body.png", "wing.png"]);
    let mut scratch = EvalScratch::default();
    for v in ["3.7.89", "3.8.99", "4.0", "4.2.1"] {
        let a = SpineAsset::parse(&skeleton(v), ATLAS, &[(4, 2), (2, 4)]).unwrap();
        let pose = scratch.evaluate(&a, "1_2", 0.5);
        assert_eq!(pose.len(), 2);
        assert_eq!(
            (pose[0].page, pose[1].page, pose[1].blend),
            (0, 1, BlendMode::Multiply)
        );
        assert_eq!(pose[0].vertices[0], [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(pose[1].vertices[0], [0.0, 1.0, 1.0, 1.0]);
    }
    assert!(matches!(
        SpineAsset::parse(&skeleton("2.1"), ATLAS, &[(4, 2), (2, 4)]),
        Err(LoadError::UnsupportedVersion)
    ));
}

#[test]
fn backpack_and_fight_url_class_pairs() {
    for (path, name, key, anim, frame, battle) in [
        (
            "peticon/movie/type12/petmovie5336/petmovie5336_8~1210.swf",
            "PetMovie5336_001",
            "petmovie:5336",
            "0",
            None,
            false,
        ),
        (
            "fightassets/bitmap/pet6044/pet6044_2_1~1210.swf",
            "mmo.petfight.bitmap::pet6044_2_4_18",
            "fight:6044",
            "2_4",
            Some(18),
            true,
        ),
        (
            "fightassets/bitmap/pet83_1_0.swf",
            "pet83_1_0",
            "fight:83",
            "1_0",
            None,
            true,
        ),
    ] {
        let url = format!("https://aola.100bt.com/play/{path}")
            .parse()
            .unwrap();
        let req = parse_spine_request(&url).unwrap();
        let binding = resolve_class_binding(name).unwrap();
        assert_eq!(req.key.spine_key, key);
        assert_eq!(req.is_battle, battle);
        assert_eq!(
            binding,
            ClassBinding {
                spine_key: key.into(),
                animation: anim.into(),
                is_battle: battle,
                is_poster: false,
                frame_idx: frame
            }
        );
        assert!(matches!(&req.source, SpineSourceSpec::OfficialAola { base_url, stem, .. } if base_url.ends_with(stem)));
    }
    for url in [
        "http://aola.100bt.com",
        "https://other.com",
        "https://aola.100bt.com:444",
        "https://user@aola.100bt.com",
    ] {
        assert!(
            parse_spine_request(
                &format!("{url}/play/fightassets/bitmap/pet83_1_0.swf")
                    .parse()
                    .unwrap()
            )
            .is_none()
        );
    }
    for name in ["pet1_1_", "pet1_2_3_extra", "PetMovie_1", "pet1_2_1_2_more"] {
        assert!(resolve_class_binding(name).is_none());
    }
}

#[test]
fn single_file_battle_urls_retain_face_and_reject_malformed_suffixes() {
    let parse = |name: &str| {
        let url = format!("https://aola.100bt.com/play/fightassets/bitmap/{name}.swf")
            .parse()
            .unwrap();
        parse_spine_request_with_face(&url)
    };
    for (name, face) in [
        ("pet5681_2~20210513", 2),
        ("pet5681_1~1210", 1),
        ("pet5681/pet5681_2~1210", 2),
        ("pet5681_1", 1),
        ("pet5681/pet5681_2_0", 2),
    ] {
        let (req, actual) = parse(name).unwrap();
        assert!(req.is_battle);
        assert_eq!(req.key.spine_key, "fight:5681");
        assert_eq!(actual, Some(face));
    }
    for name in [
        "pet5681_", "pet5681_x", "pet5681_256", "pet5681__2", "pet5681_2_",
        "pet5681_1_x", "pet5681_2_1_0", "pet5681_2~", "pet5681_2~1x",
        "pet5681_2~1~2", "pet999/pet5681_2",
    ] {
        assert!(parse(name).is_none(), "{name}");
    }
}

#[test]
fn atomic_cpu_reservations_exclude_competitors_and_release_on_drop() {
    use aola_h5_pet::CpuReservation;
    use std::sync::atomic::AtomicU64;
    static POOL: AtomicU64 = AtomicU64::new(0);
    let mut reserved = CpuReservation::from_pool(&POOL, 9, 10).unwrap();
    assert!(
        std::thread::spawn(|| CpuReservation::from_pool(&POOL, 2, 10))
            .join()
            .unwrap()
            .is_none()
    );
    reserved.shrink(4);
    let second = CpuReservation::from_pool(&POOL, 6, 10).unwrap();
    drop(reserved);
    assert_eq!(POOL.load(Ordering::Acquire), 6);
    drop(second);
    assert_eq!(POOL.load(Ordering::Acquire), 0);
}

fn request(id: u32, battle: bool) -> SpineRequest {
    let path = if battle {
        format!("fightassets/bitmap/pet{id}_2_0.swf")
    } else {
        format!("peticon/movie/type1/petmovie{id}/petmovie{id}_0.swf")
    };
    parse_spine_request(
        &format!("https://aola.100bt.com/play/{path}")
            .parse()
            .unwrap(),
    )
    .unwrap()
}
fn waiting(manager: &mut NativeSpineManager, req: &SpineRequest, epochs: Epochs) {
    manager.entries.insert(
        req.key.clone(),
        Entry {
            started_at: Instant::now(),
            hide_expired: false,
            epochs,
            battle: req.is_battle,
            poster: req.poster(),
            state: State::Waiting(asset()),
            last_used_frame: 0,
            last_used_at: Instant::now(),
        },
    );
}

#[test]
fn cross_frame_group_reservations_eviction_and_partial_cancellation() {
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let mut renderer = NullRenderer::new(ViewportDimensions {
        width: 32,
        height: 32,
        scale_factor: 1.0,
    });
    let mut m = NativeSpineManager::default();
    m.frame = 1;
    let (a, b, c) = (request(31, false), request(32, true), request(33, false));
    let epochs = Epochs {
        toggle: 1,
        rules: 0,
    };
    for req in [&a, &b, &c] {
        waiting(&mut m, req, epochs);
    }
    m.admit(&c.key, FIXTURE_MODEL_BYTES - 1, &renderer);
    assert_eq!(m.stats.fallback_exceeds_budget, 1);
    m.admit(&a.key, FIXTURE_MODEL_BYTES, &renderer);
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (FIXTURE_MODEL_BYTES, 0));
    assert!(!m.upload(&mut renderer, 1));
    m.frame = 2;
    m.admit(&b.key, FIXTURE_MODEL_BYTES, &renderer);
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (FIXTURE_PAGE_BYTES, FIXTURE_PAGE_BYTES));
    assert!(m.upload(&mut renderer, 1));
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (0, FIXTURE_MODEL_BYTES));
    m.frame = 3;
    m.admit(&b.key, FIXTURE_MODEL_BYTES, &renderer);
    assert!(m.entries.contains_key(&a.key)); // Uploaded in the preceding frame.
    m.frame = 4;
    m.admit(&b.key, FIXTURE_MODEL_BYTES, &renderer);
    assert!(!m.entries.contains_key(&a.key));
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (FIXTURE_MODEL_BYTES, 0));
    m.upload(&mut renderer, 1);
    m.remove(&b.key);
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (0, 0));
}

#[test]
fn non_battle_upload_completion_survives_capacity_trim() {
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let mut renderer = NullRenderer::new(ViewportDimensions { width: 32, height: 32, scale_factor: 1.0 });
    let mut m = NativeSpineManager::default();
    let epochs = Epochs { toggle: 1, rules: 0 };
    let slow = request(5, false);
    for id in 1..=4 {
        let req = request(id, false);
        waiting(&mut m, &req, epochs);
        m.admit(&req.key, 1024, &renderer);
        m.upload(&mut renderer, 2);
    }
    waiting(&mut m, &slow, epochs);
    let State::Waiting(asset) = &mut m.entries.get_mut(&slow.key).unwrap().state else { unreachable!() };
    asset.pages.push_back(self::asset().pages.pop_front().unwrap());
    m.admit(&slow.key, 1024, &renderer);
    for frame in 1..=3 {
        m.frame = frame;
        if frame == 2 {
            for id in 2..=4 {
                m.entries.get_mut(&request(id, false).key).unwrap().last_used_frame = frame;
            }
        }
        let expired = Instant::now() - Duration::from_secs(60);
        m.entries.get_mut(&slow.key).unwrap().last_used_at = expired;
        assert_eq!(m.upload(&mut renderer, 1), frame == 3);
        let entry = &m.entries[&slow.key];
        assert_eq!(entry.last_used_frame, frame);
        assert!(entry.last_used_at > expired);
        m.trim_non_battle(Instant::now(), Duration::from_secs(45), 4);
        assert!(m.entries.contains_key(&slow.key));
    }
    assert_eq!(m.entries.len(), 4);
    assert!(!m.entries.contains_key(&request(1, false).key));
}

#[test]
fn pressure_keeps_visible_models_and_retries_partial_upload_at_full_resolution() {
    use crate::aola_memory::Commit;
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let mut renderer = NullRenderer::new(ViewportDimensions { width: 32, height: 32, scale_factor: 1.0 });
    let mut m = NativeSpineManager::default();
    let epochs = Epochs { toggle: 1, rules: 0 };
    let (unused, visible, active, partial) = (request(21, false), request(22, true), request(23, false), request(24, true));
    for req in [&unused, &visible, &active, &partial] {
        waiting(&mut m, req, epochs);
        m.admit(&req.key, 1024, &renderer);
        m.upload_with_budget(&mut renderer, if req.key == partial.key { 1 } else { 2 }, || None);
    }
    m.frame = 12;
    m.visible_previous_frame.insert(visible.key.clone());
    m.entries.get_mut(&active.key).unwrap().last_used_frame = 11;
    let now = Instant::now() + Duration::from_secs(3);
    let low = Commit { used: 2 << 30, limit: (2 << 30) + (100 << 20) };
    assert!(m.relieve_pressure(now, low, &mut renderer));
    assert!(!m.entries.contains_key(&unused.key));
    assert_eq!(m.entries.len(), 3);
    assert_eq!(m.stats.pressure_evictions, 1);
    assert!(!m.relieve_pressure(now + Duration::from_secs(1), low, &mut renderer));
    assert_eq!(m.stats.pressure_trims, 1);
    assert!(m.upload_with_budget(&mut renderer, 1, || Some(low)));
    assert!(matches!(m.entries[&partial.key].state, State::Retry(_)));
    assert_eq!((m.stats.upload_deferrals, m.stats.fallback_fetch_failed), (1, 0));
    assert_eq!((m.stats.resident_bytes, m.stats.reserved_bytes), (2 * FIXTURE_MODEL_BYTES, 0));
    let high = Commit { used: 1 << 30, limit: 4 << 30 };
    assert!(!m.relieve_pressure(now + Duration::from_secs(2), high, &mut renderer));
    assert!(!m.stats.pressure);
    waiting(&mut m, &partial, epochs);
    m.admit(&partial.key, 1024, &renderer);
    assert!(m.upload_with_budget(&mut renderer, 2, || Some(high)));
    assert_eq!(m.stats.resident_bytes, 3 * FIXTURE_MODEL_BYTES);
}

#[test]
fn non_battle_idle_ttl_and_count_release_only_uploaded_idle_models() {
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let mut renderer = NullRenderer::new(ViewportDimensions { width: 32, height: 32, scale_factor: 1.0 });
    let mut m = NativeSpineManager::default();
    let epochs = Epochs { toggle: 1, rules: 0 };
    let now = Instant::now();
    let ttl = Duration::from_secs(45);
    for id in 1..=8 {
        let req = request(id, id == 8);
        waiting(&mut m, &req, epochs);
        m.frame = u64::from(id);
        m.admit(&req.key, 1024, &renderer);
        m.upload(&mut renderer, 2);
        m.entries.get_mut(&req.key).unwrap().last_used_at = now;
    }
    m.frame = 12;
    assert!(!m.trim_non_battle(now + ttl, Duration::ZERO, 0));
    assert!(m.trim_non_battle(now, Duration::ZERO, 4));
    assert_eq!(m.stats.resident_bytes, 5 * FIXTURE_MODEL_BYTES);
    for id in 1..=7 {
        assert_eq!(m.entries.contains_key(&request(id, false).key), id >= 4);
    }
    m.entries.get_mut(&request(6, false).key).unwrap().last_used_at = now + ttl;
    m.entries.get_mut(&request(7, false).key).unwrap().last_used_frame = m.frame - 1;
    let partial = request(9, false);
    waiting(&mut m, &partial, epochs);
    m.admit(&partial.key, 1024, &renderer);
    m.upload(&mut renderer, 1);
    let e = m.entries.get_mut(&partial.key).unwrap();
    e.last_used_at = now;
    e.last_used_frame = 1;
    assert!(m.trim_non_battle(now + ttl, ttl, 0));
    assert_eq!((m.stats.resident_bytes, m.stats.reserved_bytes), (3 * FIXTURE_MODEL_BYTES + FIXTURE_PAGE_BYTES, FIXTURE_PAGE_BYTES));
    for id in [6, 7, 8, 9] {
        assert!(m.entries.contains_key(&request(id, id == 8).key));
    }
}

#[test]
fn render_thread_checks_final_epochs_and_only_trims_battle() {
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let mut r = NullRenderer::new(ViewportDimensions {
        width: 32,
        height: 32,
        scale_factor: 1.0,
    });
    let mut nav = crate::backend::navigator::NullNavigatorBackend::new();
    aola_h5_pet::set_enabled(true);
    let mut m = NativeSpineManager::default();
    let pet = request(93, false);
    let battle = request(94, true);
    let old = Epochs::current(false).unwrap();
    let frozen = Epochs::current(true).unwrap();
    waiting(&mut m, &pet, old);
    m.entries.get_mut(&pet.key).unwrap().state = State::Loading;
    aola_h5_pet::invalidate_visuals();
    assert_eq!(Some(old), Epochs::current(false));
    aola_h5_pet::bump_morph_epoch();
    assert_eq!(Some(frozen), Epochs::current(true));
    m.receive(PendingSpineAsset {
        request: pet.clone(),
        epochs: old,
        result: Ok(asset()),
    });
    assert!(matches!(m.entries[&pet.key].state, State::Loading));
    waiting(&mut m, &pet, Epochs::current(false).unwrap());
    waiting(&mut m, &battle, frozen);
    m.admit(&pet.key, 2 * FIXTURE_MODEL_BYTES, &r);
    m.admit(&battle.key, 2 * FIXTURE_MODEL_BYTES, &r);
    aola_h5_pet::on_battle_exit();
    m.begin_render(&mut nav, &mut r);
    assert!(!m.entries.contains_key(&battle.key));
    assert!(m.entries.contains_key(&pet.key));
    m.limits = Some(TexturedMeshLimits {
        vertices: 3,
        indices: 100,
    });
    m.upload(&mut r, 2);
    let url = "https://aola.100bt.com/play/peticon/movie/type1/petmovie93/petmovie93_0.swf";
    m.sources.insert(url.into(), (Source::Official, 1));
    let host = resolve_class_binding("PetMovie93_0").unwrap();
    let mut commands = CommandList::new();
    assert!(!m.draw(
        url,
        &pet,
        &host,
        (32, 32),
        || None,
        || None,
        1,
        ruffle_render::matrix::Matrix::IDENTITY,
        &mut commands,
        Transform::default()
    ));
    assert_eq!(m.stats.fallback_mesh_limit_exceeded, 1);
    assert!(commands.is_empty());
    m.limits = Some(TexturedMeshLimits {
        vertices: 8,
        indices: 12,
    });
    check_draw_color_transforms(&mut m, url, &pet, &host);
    let previous = crate::wx_observer::morph_rule_snapshot();
    check_pending_draws(&mut r);
    check_battle_prewarm_and_retention(&mut nav, &mut r);
    aola_h5_pet::set_enabled(false);
    m.begin_render(&mut nav, &mut r);
    assert!(m.entries.is_empty());
    assert_eq!(m.stats.resident_bytes + m.stats.reserved_bytes, 0);
    let target = ModelRef::parse("aoqi:7600@static").unwrap();
    crate::wx_observer::publish_morph_rules(crate::wx_observer::MorphRuleSnapshot {
        enabled: true, custom_poster_map: [(82,target.clone()), (4,ModelRef::parse("custom:skin").unwrap())].into(),
        ..Default::default()
    });
    m.begin_render(&mut nav, &mut r);
    assert!(m.records_draws() && !m.stats.enabled);
    let (url, poster, binding) = resolve_custom_poster_request("__aola_wx_poster__82__4").unwrap();
    assert_eq!(poster.key.target, target);
    assert_eq!(resolve_custom_poster_request("__aola_wx_poster__83__4").unwrap().1.key.target.canonical(), "custom:skin");
    assert!(resolve_custom_poster_request("__aola_wx_poster__82__4__1").is_none());
    m.limits = Some(TexturedMeshLimits { vertices: 16, indices: 24 });
    assert!(!m.active(&url, &poster, &binding));
    let (_, epochs) = m.wanted.remove(&poster.key).unwrap();
    waiting(&mut m, &poster, epochs);
    m.admit(&poster.key, 2 * FIXTURE_MODEL_BYTES, &r);
    m.upload(&mut r, 2);
    assert!(m.draw(&url, &poster, &binding, (960,560), || None, || None, 1,
        ruffle_render::matrix::Matrix::IDENTITY, &mut CommandList::new(), Transform::default()));
    assert!(!m.active("unobserved", &pet, &host));
    aola_h5_pet::set_enabled(true);
    aola_h5_pet::set_enabled(false);
    m.begin_render(&mut nav, &mut r);
    assert!(m.entries.contains_key(&poster.key));
    crate::wx_observer::publish_morph_rules((*previous).clone());
}

fn check_pending_draws(renderer: &mut dyn RenderBackend) {
    let url = "official";
    let mut m = NativeSpineManager::default();
    m.stats.enabled = true;
    m.sources.insert(url.into(), (Source::Official, 1));
    let host = resolve_class_binding("PetMovie5336_0").unwrap();
    let mut pet = request(5336, false);
    let draw = |m: &mut NativeSpineManager, pet: &SpineRequest| {
        let mut commands = CommandList::new();
        let hidden = m.draw(url, pet, &host, (32, 32), || None, || None, 1,
            ruffle_render::matrix::Matrix::IDENTITY, &mut commands, Transform::default());
        assert!(commands.is_empty());
        hidden
    };
    let epochs = pet.current_epochs().unwrap();
    for target in [ModelRef::Aola(5336), ModelRef::Aola(6044), ModelRef::parse("aoqi:7543").unwrap()] {
        let cross_target = target != ModelRef::Aola(5336);
        pet.key.target = target;
        m.limits = None;
        assert!(!draw(&mut m, &pet));
        assert!(m.wanted.is_empty() && m.pending_since.is_empty());
        m.limits = Some(TexturedMeshLimits { vertices: 8, indices: 12 });
        assert_eq!(draw(&mut m, &pet), cross_target); // Queued on this draw.
        assert_eq!(m.bypass_host_cache(url, &pet, &host), cross_target);
        assert!(m.wanted.remove(&pet.key).is_some());
        waiting(&mut m, &pet, epochs);
        m.entries.get_mut(&pet.key).unwrap().state = State::Loading;
        assert_eq!(draw(&mut m, &pet), cross_target);
        m.receive(PendingSpineAsset { request: pet.clone(), epochs, result: Ok(asset()) });
        assert_eq!(draw(&mut m, &pet), cross_target);
        m.admit(&pet.key, FIXTURE_MODEL_BYTES, renderer);
        assert!(!m.upload(renderer, 1));
        assert_eq!(draw(&mut m, &pet), cross_target);
        if cross_target {
            let elapsed = Instant::now() - aola_h5_pet::pending_hide_timeout() - Duration::from_millis(1);
            m.pending_since.insert(pet.key.clone(), elapsed);
            assert!(!m.bypass_host_cache(url, &pet, &host));
            assert!(!draw(&mut m, &pet));
        }
        assert!(m.upload(renderer, 1));
        assert!(m.pending_since.is_empty());
        assert!(m.bypass_host_cache(url, &pet, &host));
        check_draw_color_transforms(&mut m, url, &pet, &host);
        m.remove(&pet.key);
    }
    // A slow fetch can start before the first visible host. Give that host its own window.
    let mut nav = crate::backend::navigator::NullNavigatorBackend::new();
    m.begin_render(&mut nav, renderer);
    m.limits = Some(TexturedMeshLimits { vertices: 8, indices: 12 });
    waiting(&mut m, &pet, epochs);
    let elapsed = Instant::now() - aola_h5_pet::pending_hide_timeout() - Duration::from_millis(1);
    let entry = m.entries.get_mut(&pet.key).unwrap();
    entry.state = State::Loading;
    entry.started_at = elapsed;
    assert!(draw(&mut m, &pet));
    m.pending_since.insert(pet.key.clone(), elapsed);
    assert!(m.begin_render(&mut nav, renderer));
    m.limits = Some(TexturedMeshLimits { vertices: 8, indices: 12 });
    assert!(!draw(&mut m, &pet));
    assert!(m.pending_since.is_empty());

    for error in [LoadError::CpuBudget, LoadError::ExceedsCpuBudget, LoadError::UnsupportedVersion] {
        waiting(&mut m, &pet, epochs);
        m.entries.get_mut(&pet.key).unwrap().state = State::Loading;
        assert!(draw(&mut m, &pet));
        let transient = matches!(error, LoadError::CpuBudget);
        let exceeds = matches!(error, LoadError::ExceedsCpuBudget);
        m.receive(PendingSpineAsset { request: pet.clone(), epochs, result: Err(error) });
        assert_eq!(matches!(m.entries[&pet.key].state, State::Retry(_)), transient);
        assert_eq!(matches!(m.entries[&pet.key].state, State::ExceedsBudget), exceeds);
        if transient { assert_eq!(m.stats.fallback_cpu_budget, 1); }
        if exceeds { assert_eq!(m.stats.fallback_exceeds_budget, 1); }
        assert!(!draw(&mut m, &pet));
        assert!(m.pending_since.is_empty());
    }
    waiting(&mut m, &pet, epochs);
    assert!(draw(&mut m, &pet));
    m.admit(&pet.key, FIXTURE_MODEL_BYTES - 1, renderer);
    assert!(!draw(&mut m, &pet));
    assert!(m.pending_since.is_empty());
}

fn check_battle_prewarm_and_retention(nav: &mut dyn NavigatorBackend, renderer: &mut dyn RenderBackend) {
    let target = ModelRef::parse("aoqi:6592@scene").unwrap();
    crate::wx_observer::publish_morph_rules(crate::wx_observer::MorphRuleSnapshot {
        enabled: true,
        spine_battle_map: (10000..10500).map(|id| (id, target.clone())).collect(),
        ..Default::default()
    });
    let mut m = NativeSpineManager::default();
    m.begin_render(nav, renderer);
    m.limits = Some(TexturedMeshLimits { vertices: 8, indices: 12 });
    m.sources.insert("official".into(), (Source::Official, 1));
    let view = |m: &mut NativeSpineManager, id| {
        let pet = request(id, false);
        let host = resolve_class_binding(&format!("PetMovie{id}_0")).unwrap();
        m.active("official", &pet, &host);
    };
    assert!(m.entries.is_empty() && m.wanted.is_empty());
    view(&mut m, 9999);
    m.stats.reserved_bytes = aola_h5_pet::gpu_budget() * 7 / 10 + 1;
    view(&mut m, 10000);
    assert!(m.wanted.values().all(|(req, _)| !req.is_battle));
    m.stats.reserved_bytes = 0;
    for id in 10000..10008 {
        view(&mut m, id);
        view(&mut m, id);
    }
    let battle_count = |m: &NativeSpineManager| m.wanted.values().filter(|(req, _)| req.is_battle).count();
    assert_eq!(battle_count(&m), 6);
    let epochs = Epochs::current(true).unwrap();
    for id in 10000..10008 {
        let battle = request(id, true);
        assert_eq!(m.wanted.remove(&battle.key).is_some(), id < 10006);
        waiting(&mut m, &battle, epochs);
        m.admit(&battle.key, 1024, renderer);
        assert!(m.upload(renderer, 2));
        m.entries.get_mut(&battle.key).unwrap().last_used_frame = u64::from(id);
    }
    view(&mut m, 10008);
    assert_eq!(battle_count(&m), 0);
    // A battle boundary must drop Flash host registrations even for warm textures.
    let newest = request(10007, true);
    let host = resolve_class_binding("pet10007_1_2_0").unwrap();
    let draw_battle = |m: &mut NativeSpineManager| {
        let mut commands = CommandList::new();
        assert!(m.draw("official", &newest, &host, (32, 32), || None, || None, 17,
            ruffle_render::matrix::Matrix::IDENTITY, &mut commands, Transform::default()));
        assert!(!commands.is_empty());
    };
    m.frame = 10007;
    draw_battle(&mut m);
    for (id, upload_pages) in [(9999, 2), (10008, 1), (10009, 0)] {
        let battle = request(id, true);
        waiting(&mut m, &battle, epochs);
        if upload_pages > 0 {
            m.admit(&battle.key, 1024, renderer);
            m.upload(renderer, upload_pages);
        }
    }
    let uploads = m.stats.uploaded_pages;
    for boundary in [aola_h5_pet::on_battle_exit as fn(), aola_h5_pet::on_battle_enter] {
        assert!(!m.battle_hosts.is_empty());
        boundary();
        assert!(m.begin_render(nav, renderer));
        assert!(m.battle_hosts.is_empty());
        assert_eq!(m.entries.len(), 6);
        assert_eq!((m.stats.resident_bytes, m.stats.reserved_bytes), (6 * FIXTURE_MODEL_BYTES, 0));
        for id in 10002..10008 {
            let e = &m.entries[&request(id, true).key];
            assert_eq!(Some(e.epochs), Epochs::current(true));
            assert!(matches!(&e.state, State::Admitted(gpu) if gpu.targets.is_empty()));
        }
        m.limits = Some(TexturedMeshLimits { vertices: 8, indices: 12 });
        draw_battle(&mut m);
        assert_eq!(m.stats.uploaded_pages, uploads);
    }
    check_battle_anchor_stability(&mut m, &newest, renderer);
    let mut rules = (*crate::wx_observer::morph_rule_snapshot()).clone();
    rules.spine_battle_map.remove(&10002);
    rules.spine_battle_map.insert(10003, ModelRef::Aola(6044));
    crate::wx_observer::publish_morph_rules(rules);
    aola_h5_pet::on_battle_exit();
    m.begin_render(nav, renderer);
    assert_eq!(m.entries.len(), 4);
    assert!(m.entries.keys().all(|key| (10004..10008).contains(&key.source_id().unwrap())));
    aola_h5_pet::set_enabled(false);
    m.begin_render(nav, renderer);
    assert!(m.entries.is_empty());
    assert_eq!(m.stats.resident_bytes + m.stats.reserved_bytes, 0);
}

fn check_battle_anchor_stability(m: &mut NativeSpineManager, pet: &SpineRequest, renderer: &mut dyn RenderBackend) {
    use ruffle_render::commands::Command;
    let idle0 = resolve_class_binding("pet10007_2_1_0").unwrap();
    let idle9 = resolve_class_binding("pet10007_2_1_9").unwrap();
    let atk45 = resolve_class_binding("pet10007_2_4_45").unwrap();
    let draw_at = |m: &mut NativeSpineManager,
                   binding: &ClassBinding,
                   container: usize,
                   tx: f64,
                   ty: f64,
                   bounds: registration::Bounds| {
        let local = ruffle_render::matrix::Matrix {
            tx: swf::Twips::from_pixels(tx),
            ty: swf::Twips::from_pixels(ty),
            ..ruffle_render::matrix::Matrix::IDENTITY
        };
        let mut commands = CommandList::new();
        assert!(m.draw(
            "official",
            pet,
            binding,
            (1024, 1024),
            || Some(bounds),
            || (container == 303 || (container == 404 && binding == &idle9)).then(|| BattleConfig::parse(
                "3$1:0,-125.6,-293;1,-524.6,-287#4:0,0,0;1,-10,0",
                || Some((0.0, 1.0, 259.0, 311.0)),
            )),
            container,
            local,
            &mut commands,
            Transform { matrix: local, ..Transform::default() },
        ));
        let t = &m.battle_hosts[&(container, true)].target;
        let [Command::Blend(group, _)] = &commands.commands[..] else { panic!("expected a layer") };
        let Command::RenderTexturedMesh(body) = &group.commands[0] else { panic!("expected body") };
        assert_eq!((body.transform.matrix.tx, body.transform.matrix.ty), (t.x, t.y));
        (t.x, t.y, t.bounds, t.anchor_rank)
    };
    let idle_bounds = (0.0, 0.0, 200.0, 260.0);
    let atk_bounds = (0.0, 0.0, 900.0, 700.0);
    let mid_bounds = (0.0, 0.0, 600.0, 260.0);
    let expected_x = swf::Twips::from_pixels(-125.6);
    let expected_y = swf::Twips::from_pixels(-293.0);

    // 1. Idle frame 0 locks rank 3 and survives a multi-frame cutscene gap + shifted attack/idle frames.
    assert_eq!(draw_at(m, &idle0, 101, -125.6, -293.0, idle_bounds), (expected_x, expected_y, idle_bounds, 3));
    m.remove(&pet.key);
    waiting(m, pet, Epochs::current(true).unwrap());
    m.admit(&pet.key, aola_h5_pet::gpu_budget(), renderer);
    assert!(m.upload(renderer, 2));
    m.frame += 20;
    assert_eq!(draw_at(m, &atk45, 101, -813.6, -617.0, atk_bounds), (expected_x, expected_y, idle_bounds, 3));
    m.frame += 5;
    assert_eq!(draw_at(m, &idle9, 101, -524.6, -287.0, mid_bounds), (expected_x, expected_y, idle_bounds, 3));

    // 2. Cold-starting on a shifted attack frame upgrades cleanly once idle frame 0 arrives.
    assert_eq!(draw_at(m, &atk45, 202, -813.6, -617.0, atk_bounds).3, 0);
    m.frame += 1;
    assert_eq!(draw_at(m, &idle9, 202, -524.6, -287.0, mid_bounds).3, 2);
    m.frame += 1;
    assert_eq!(draw_at(m, &idle0, 202, -125.6, -293.0, idle_bounds), (expected_x, expected_y, idle_bounds, 3));
    m.frame += 10;
    assert_eq!(draw_at(m, &atk45, 202, -921.6, -692.0, atk_bounds), (expected_x, expected_y, idle_bounds, 3));

    // 3. First visibility on an attack can resolve the original idle frame immediately.
    let canonical = (expected_x, expected_y, (0.0, 1.0, 259.0, 311.0), 3);
    assert_eq!(draw_at(m, &atk45, 303, -813.6, -617.0, atk_bounds), canonical);
    assert_eq!(draw_at(m, &idle9, 303, -524.6, -287.0, mid_bounds), canonical);
    assert_eq!(draw_at(m, &idle0, 303, -125.6, -293.0, canonical.2), canonical);
    // Split movies may first provide the config with the idle animation.
    assert_eq!(draw_at(m, &atk45, 404, -813.6, -617.0, atk_bounds).3, 0);
    assert_eq!(draw_at(m, &idle9, 404, -524.6, -287.0, mid_bounds), canonical);

    // A reused team slot must not pass its previous occupant's anchor to the incoming pet.
    let replacement = request(10006, true);
    let first = resolve_class_binding("pet10006_2_1_0").unwrap();
    assert!(m.draw(
        "official", &replacement, &first, (200, 260), || Some(idle_bounds), || None, 303,
        ruffle_render::matrix::Matrix::IDENTITY, &mut CommandList::new(), Transform::default(),
    ));
    assert_eq!(m.battle_hosts[&(303, true)].target.bounds, idle_bounds);
    assert_eq!(draw_at(m, &atk45, 303, -813.6, -617.0, atk_bounds), canonical);
}

// Use the admitted model above so only one test mutates the global toggle and epochs.
fn check_draw_color_transforms(
    manager: &mut NativeSpineManager,
    url: &str,
    pet: &SpineRequest,
    host: &ClassBinding,
) {
    use ruffle_render::commands::Command;
    let tint = ColorTransform {
        r_multiply: Fixed8::from_f32(0.5),
        a_multiply: Fixed8::from_f32(0.75),
        b_add: 19,
        ..ColorTransform::IDENTITY
    };
    let slot = ColorTransform::multiply_from(Color { r: 128, g: 255, b: 64, a: 192 });
    let before = manager.stats.takeover_draws;
    for (root, visible) in [
        (ColorTransform::IDENTITY, true),
        (tint, true),
        (ColorTransform { a_multiply: Fixed8::ZERO, a_add: 12, ..tint }, true),
        (ColorTransform { a_multiply: Fixed8::ZERO, ..tint }, false),
        (ColorTransform { a_multiply: Fixed8::ZERO, a_add: -1, ..tint }, false),
    ] {
        let mut commands = CommandList::new();
        assert!(manager.draw(
            url, pet, host, (32, 32), || None, || None, 1,
            ruffle_render::matrix::Matrix::IDENTITY, &mut commands,
            Transform { color_transform: root, ..Transform::default() },
        ));
        if visible {
            let [Command::Blend(group, RenderBlendMode::Builtin(BlendMode::Layer))] =
                &commands.commands[..] else { panic!("expected a Spine layer") };
            let [Command::RenderTexturedMesh(body), Command::RenderTexturedMesh(wing)] =
                &group.commands[..] else { panic!("expected both slot meshes") };
            assert_eq!(body.transform.color_transform, root);
            assert_eq!(wing.transform.color_transform, root * slot);
        } else {
            assert!(commands.is_empty());
        }
    }
    assert_eq!(manager.stats.takeover_draws, before + 5);
    for (blend, mode, root, layered) in [
        ("normal", BlendMode::Normal, ColorTransform::IDENTITY, false),
        ("additive", BlendMode::Add, ColorTransform::IDENTITY, true),
        ("multiply", BlendMode::Multiply, ColorTransform::IDENTITY, true),
        ("screen", BlendMode::Screen, ColorTransform::IDENTITY, true),
        ("normal", BlendMode::Normal, tint, true),
        ("normal", BlendMode::Normal, ColorTransform { a_add: 1, ..ColorTransform::IDENTITY }, true),
    ] {
        let json = String::from_utf8(skeleton("3.8.99")).unwrap().replace("multiply", blend);
        let State::Admitted(gpu) = &mut manager.entries.get_mut(&pet.key).unwrap().state else { unreachable!() };
        gpu.asset.model = SpineAsset::parse(json.as_bytes(), ATLAS, &[(4, 2), (2, 4)]).unwrap();
        let mut commands = CommandList::new();
        assert!(manager.draw(url, pet, host, (32, 32), || None, || None, 1,
            ruffle_render::matrix::Matrix::IDENTITY, &mut commands,
            Transform { color_transform: root, ..Transform::default() }));
        let meshes = if layered {
            let [Command::Blend(group, RenderBlendMode::Builtin(BlendMode::Layer))] = &commands.commands[..]
                else { panic!("expected an isolated Spine layer") };
            &group.commands[..]
        } else {
            &commands.commands[..]
        };
        let [Command::RenderTexturedMesh(body), Command::RenderTexturedMesh(wing)] = meshes
            else { panic!("expected two meshes") };
        assert_eq!((body.blend_mode, wing.blend_mode), (BlendMode::Normal, mode));
    }
    assert_eq!(manager.stats.fallback_render_context, 0);
}

#[test]
fn battle_action_uses_the_last_flash_frame_and_rejects_ambiguous_sequences() {
    let attack = (0..30).map(|i| format!("{i},1,2")).collect::<Vec<_>>().join(";");
    let config = BattleConfig::parse(
        &format!("\u{feff}3$1:0,-108,-191.6;1,-3,-7#2:0,0,0;0,0,0#4:{attack};#6:0,0,0;2,0,0"),
        || Some((0.0, 0.0, 219.0, 199.0)),
    );
    assert_eq!(config.idle.unwrap().0, swf::Twips::from_pixels(-108.0));
    let time = |name| config.action_time(&resolve_class_binding(name).unwrap(), 1.833);
    assert_eq!(time("pet6053_2_4_0"), Some(0.0));
    assert_eq!(time("pet6053_2_4_15"), Some(15.0 / 29.0 * 1.833));
    assert_eq!(time("pet6053_2_4_29"), Some(1.833));
    for name in ["pet6053_2_4_30", "pet6053_2_1_1", "pet6053_2_2_0", "pet6053_2_6_2"] {
        assert_eq!(time(name), None);
    }
    assert!(BattleConfig::parse("1:0,NaN,1", || panic!()).idle.is_none());
}

#[test]
fn battle_registration_preserves_scenery_and_all_drawn_attachments() {
    use serde_json::json;
    // Identical textures and colors force the effect and body into one playback batch.
    for (offset, correct) in [(40, false), (220, true)] {
        let mut slots = Vec::new();
        let mut attachments = json!({});
        for i in 0..10 {
            let name = format!("s{i}");
            slots.push(json!({"name":name,"bone":if i == 9 {"fx"} else {"body"},"attachment":"body"}));
            attachments[name] = json!({"body":{"width":40,"height":40}});
        }
        let rig = json!({"skeleton":{"spine":"3.8.99"},
            "bones":[{"name":"root"},{"name":"group","parent":"root"},
                     {"name":"body","parent":"group"},{"name":"fx","parent":"root","x":offset}],
            "slots":slots,"skins":[{"name":"default","attachments":attachments}],
            "animations":{"1_1":{},"2_1":{}}});
        let asset = fixed_size_asset(&serde_json::to_vec(&rig).unwrap(), ATLAS, &[png(4, 2), png(2, 4)], 4);
        let mut scratch = EvalScratch::default();
        let model = &asset.model;
        let full = registration::bounds(scratch.evaluate(model, "1_1", 0.0), Some(&asset.pages)).unwrap();
        assert_eq!(full, model.registration_bounds(true, false));
        assert_eq!(full, model.battle_bounds(true, full));
        assert_eq!(full, model.registration_bounds(false, false));
        let chosen = model.battle_bounds(false, (0.0, 0.0, 24.0, 24.0));
        assert_eq!(chosen != full, correct);
        let drawn = scratch.evaluate(model, "1_1", 0.0);
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].indices.len(), 60);
    }
    let rival = (0.0, 0.0, 921.0, 364.0);
    let body = (0.0, 0.0, 408.0, 365.0);
    assert!(!registration::matches_body(rival, body, (0.0, 0.0, 552.0, 219.0)));
}

#[test]
fn actual_battle_6044_uses_both_sides_and_action_frames() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../6044/h5/battle");
    let json = std::fs::read(sample.join("pet6044.json")).unwrap();
    let atlas = std::fs::read_to_string(sample.join("pet6044.atlas")).unwrap();
    let model = SpineAsset::parse(&json, &atlas, &[(4096, 4096)]).unwrap();
    let mut scratch = EvalScratch::default();
    for name in ["1_1", "1_2", "2_1", "2_11"] {
        assert!(model.duration(name).unwrap() > 0.0);
        let pose = scratch.evaluate(&model, name, 0.2);
        assert!(!pose.is_empty());
        assert!(
            pose.iter()
                .flat_map(|b| &b.vertices)
                .flatten()
                .all(|v| v.is_finite())
        );
    }
}

#[test]
fn spine_4_split_axis_curve_linked_deform_and_draw_order() {
    use serde_json::json;
    let json = json!({"skeleton":{"spine":"4.2.1"},"bones":[{"name":"root"}],
        "slots":[{"name":"mesh","bone":"root","attachment":"copy"},{"name":"wing","bone":"root","attachment":"wing","blend":"screen"}],
        "skins":[{"name":"default","attachments":{
            "mesh":{"base":{"type":"mesh","path":"body","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[0,0,4,0,0,2]},
                "copy":{"type":"linkedmesh","parent":"base"}},
            "wing":{"wing":{"width":6,"height":4}}}}],
        "animations":{"0":{"bones":{"root":{"translatex":[{"time":0,"value":0,"curve":[0.25,2,0.75,2]},{"time":1,"value":0}]}},
            "attachments":{"default":{"mesh":{"base":{"deform":[{"vertices":[2,0]}]}}}},
            "drawOrder":[{"time":0.5,"offsets":[{"slot":"mesh","offset":1}]}]}}});
    let model = SpineAsset::parse(
        &serde_json::to_vec(&json).unwrap(),
        ATLAS,
        &[(4, 2), (2, 4)],
    )
    .unwrap();
    let mut scratch = EvalScratch::default();
    let start = scratch.evaluate(&model, "0", 0.0);
    assert_eq!(start[0].page, 0);
    assert!((start[0].vertices[0][0] - 2.0).abs() < 0.001);
    let mid = scratch.evaluate(&model, "0", 0.5);
    assert_eq!((mid[0].page, mid[0].blend), (1, BlendMode::Screen));
    assert!((mid[1].vertices[0][0] - 3.5).abs() < 0.001);
}

#[test]
fn lru_preserves_recently_used_model_when_an_older_one_fits() {
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    let mut r = NullRenderer::new(ViewportDimensions {
        width: 10,
        height: 10,
        scale_factor: 1.0,
    });
    let mut m = NativeSpineManager::default();
    let epochs = Epochs {
        toggle: 1,
        rules: 0,
    };
    let (a, b, c) = (request(51, false), request(52, true), request(53, true));
    for req in [&a, &b] {
        waiting(&mut m, req, epochs);
        m.admit(&req.key, 2 * FIXTURE_MODEL_BYTES, &r);
    }
    m.upload(&mut r, 4);
    m.entries.get_mut(&a.key).unwrap().last_used_frame = 4;
    m.entries.get_mut(&b.key).unwrap().last_used_frame = 2;
    m.frame = 7;
    waiting(&mut m, &c, epochs);
    m.admit(&c.key, 2 * FIXTURE_MODEL_BYTES, &r);
    assert!(m.entries.contains_key(&a.key));
    assert!(!m.entries.contains_key(&b.key));
    assert_eq!((m.stats.resident_bytes, m.stats.reserved_bytes), (FIXTURE_MODEL_BYTES, FIXTURE_MODEL_BYTES));
}

#[test]
fn ordered_relative_transform_uses_animated_axis_mixes() {
    use serde_json::json;
    let json = json!({"skeleton":{"spine":"4.1"},"bones":[{"name":"root"},
        {"name":"target","parent":"root","x":10,"y":20},{"name":"follower","parent":"root","x":2,"y":4}],
        "slots":[{"name":"a","bone":"follower","attachment":"body"}],
        "skins":[{"name":"default","attachments":{"a":{"body":{"width":4,"height":2}}}}],
        "transform":[{"name":"follow","target":"target","bones":["follower"],"relative":true,
            "mixRotate":0,"mixScaleX":0,"mixShearY":0,"mixX":0,"mixY":0}],
        "animations":{"0":{"transform":{"follow":[{"mixX":0,"mixY":0},{"time":1,"mixX":1,"mixY":0.5}]}}}});
    let model = SpineAsset::parse(
        &serde_json::to_vec(&json).unwrap(),
        ATLAS,
        &[(4, 2), (2, 4)],
    )
    .unwrap();
    let mut scratch = EvalScratch::default();
    let vertex = scratch.evaluate(&model, "0", 1.0)[0].vertices[0];
    assert!((vertex[0] - 10.0).abs() < 0.001 && (vertex[1] + 13.0).abs() < 0.001);
}

#[test]
fn registration_6044_matches_official_first_frames() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..");
    // Reference alpha bounds, frame offsets and WebGL silhouettes recorded by calibrate_6044.py.
    for (dir, stem, battle) in [
        ("backpack", "petmovie6044", false),
        ("battle", "pet6044", true),
    ] {
        let dir = root.join("6044/h5").join(dir);
        let json = std::fs::read(dir.join(format!("{stem}.json"))).unwrap();
        let atlas = std::fs::read_to_string(dir.join(format!("{stem}.atlas"))).unwrap();
        let png = std::fs::read(dir.join(format!("{stem}.png"))).unwrap();
        // The reference silhouettes were calibrated with the original 4096px atlas.
        let asset = fixed_size_asset(&json, &atlas, &[png], 4096);
        for (label, side, target, offset, silhouette) in [
            (
                "backpack",
                false,
                (50.0, 59.0, 1997.0, 1584.0),
                (-1048.0, -1300.0),
                (-292.0, -366.0, 902.0, 570.0),
            ),
            (
                "battle-1",
                false,
                (2.0, 0.0, 297.0, 232.0),
                (-153.0, -212.6),
                (46.0, 146.0, 540.0, 533.0),
            ),
            (
                "battle-2",
                true,
                (0.0, 0.0, 358.0, 280.0),
                (-174.6, -257.0),
                (745.0, 305.0, 1343.0, 774.0),
            ),
        ] {
            if battle != label.starts_with("battle") {
                continue;
            }
            let image = root.join(format!(
                "build/spine-swf/calibration-6044/{label}-official.png"
            ));
            if image.is_file() {
                let flash = image::open(image).unwrap().into_rgba8();
                assert_eq!(bitmap_bounds(flash.width(), flash.as_raw()), Some(target));
            }
            let (scale, x, y) = registration::fit(
                asset.model.registration_bounds(battle, side),
                target,
                battle,
            );
            let (x, y) = (x + offset.0, y + offset.1);
            let edges = [
                silhouette.0 * scale + x,
                silhouette.1 * scale + y,
                silhouette.2 * scale + x,
                silhouette.3 * scale + y,
            ];
            let expected = [
                target.0 + offset.0,
                target.1 + offset.1,
                target.2 + offset.0,
                target.3 + offset.1,
            ];
            let error = edges
                .iter()
                .zip(expected)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0_f32, f32::max);
            println!("6044 {label} registered edges {edges:?}, maximum error {error:.2} Flash px");
            assert!(error < 4.0);
        }
    }
}

#[test]
fn dynamic_loadbytes_movies_resolve_request_and_group_source() {
    let dynamic_url =
        "https://aola.100bt.com/play/start~2107300001.swf/[[DYNAMIC]]/1/[[DYNAMIC]]/1";
    let bp_binding = resolve_class_binding("PetMovie5512_0").unwrap();
    let bp_req = spine_request_for_dynamic_movie(dynamic_url, &bp_binding).unwrap();
    assert_eq!(bp_req.key.spine_key, "petmovie:5512");
    assert!(!bp_req.is_battle);
    assert!(spine_request_for_dynamic_movie("https://example.org/a/[[DYNAMIC]]/1", &bp_binding).is_none());
    assert!(spine_request_for_dynamic_movie("https://aola.100bt.com/play/start.swf", &bp_binding).is_none());

    let fight_binding = resolve_class_binding("pet5512_2_1_0").unwrap();
    let fight_req = spine_request_for_dynamic_movie(dynamic_url, &fight_binding).unwrap();
    assert_eq!(fight_req.key.spine_key, "fight:5512");
    assert!(fight_req.is_battle);

    let mut manager = NativeSpineManager::default();
    assert_eq!(manager.source_for(dynamic_url, &bp_binding), Source::Unavailable);
    manager
        .group_sources
        .insert(("petmovie:5512".into(), None), (Source::Official, 1));
    assert_eq!(manager.source_for(dynamic_url, &bp_binding), Source::Official);
    manager
        .group_sources
        .insert(("fight:5512".into(), Some(2)), (Source::Custom, 2));
    assert_eq!(manager.source_for(dynamic_url, &fight_binding), Source::Custom);
    let enemy_binding = resolve_class_binding("pet5512_1_1_0").unwrap();
    assert_eq!(manager.source_for(dynamic_url, &enemy_binding), Source::Unavailable);
}

#[test]
fn targets_follow_slot_and_enemy_rules() {
    let external = ModelRef::parse("aoqi:6592@scene").unwrap();
    let mut rules = crate::wx_observer::MorphRuleSnapshot {
        enabled: true,
        spine_backpack_map: [(42, ModelRef::Aola(6044))].into(),
        spine_battle_map: [(42, external.clone())].into(),
        ..Default::default()
    };
    assert!(matches!(request_from_rules(false, 42, None, &rules).source,
        SpineSourceSpec::OfficialAola { target_id: 6044, .. }));
    let battle = request_from_rules(true, 42, Some("2"), &rules);
    assert_eq!(battle.key.target, external);
    assert!(matches!(battle.source, SpineSourceSpec::LocalModel { slot: LocalModelSlot::Battle, .. }));
    assert_eq!(request_from_rules(true, 42, Some("1"), &rules).key.target, ModelRef::Aola(42));
    rules.enemy_enabled = true;
    assert_eq!(request_from_rules(true, 42, Some("1"), &rules).key.target, external);
}

#[test]
fn backpack_fallback_and_transform_registration() {
    for (names, expected) in [
        (vec!["1"], "1"), (vec!["1","animation"], "animation"),
        (vec!["idle","0","animation"], "0"), (vec!["z","abc"], "abc")
    ] {
        let mut json: serde_json::Value = serde_json::from_slice(&skeleton("3.8")).unwrap();
        json["animations"] = names.into_iter().map(|n| (n.to_owned(), serde_json::json!({}))).collect::<serde_json::Map<_,_>>().into();
        let asset = SpineAsset::parse(&serde_json::to_vec(&json).unwrap(), ATLAS, &[(4,2),(2,4)]).unwrap();
        assert_eq!(asset.default_backpack_animation(), Some(expected));
    }
    let bounds = (0., 0., 100., 80.);
    let base = (2., -0.0, 10.);
    let meta = ModelTransformMeta::default();
    let (s,x,y) = meta.apply(base,bounds,false);
    assert_eq!([s,x,y].map(f32::to_bits), [base.0,base.1,base.2].map(f32::to_bits));
    let meta = ModelTransformMeta { scale: 2., offset_x: 3., offset_y: -1., ..meta };
    assert_eq!(meta.apply(base,bounds,false), (4.,-47.,-21.));
    assert_eq!(meta.apply(base,bounds,true), (4.,-47.,-61.));
    let meta = ModelTransformMeta { scale: f32::NAN, offset_x: 3000., offset_y: -3000., ..meta }.clamped();
    assert_eq!((meta.scale,meta.offset_x,meta.offset_y), (1.,2000.,-2000.));
}

#[test]
fn static_poster_formats_and_fit() {
    let bounds = (-3., -1., 3., 1.);
    assert_eq!(registration::fit_poster(bounds, (0.,0.,12.,8.), true), (4.,6.,4.));
    assert_eq!(registration::fit_poster(bounds, (0.,0.,12.,8.), false), (2.,6.,4.));
    for format in [image::ImageFormat::Png, image::ImageFormat::Jpeg] {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(6,2).write_to(&mut bytes, format).unwrap();
        let asset = decode_static_poster_with_meta(bytes.get_ref(), Default::default()).unwrap();
        assert_eq!(asset.model.setup_bounds, bounds);
        assert_eq!(asset.model.duration("0"), Some(1.0));
        let w = aola_h5_pet::texture_edge().min(6);
        let h = (w / 3).max(1);
        assert_eq!((asset.pages[0].width, asset.pages[0].height), (w, h));
        assert_eq!(asset.pages[0].rgba.len(), (w * h * 4) as usize);
        assert_eq!(EvalScratch::default().evaluate(&asset.model,"0",0.)[0].vertices.len(), 4);
    }
}
