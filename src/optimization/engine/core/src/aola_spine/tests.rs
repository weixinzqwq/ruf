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

const ATLAS: &str = "body.png\nsize: 4, 2\nbody\nbounds: 0,0,4,2\n\nwing.png\nsize: 2,4\npma: true\nwing\nrotate: 90\nbounds: 0,0,4,2\noffsets: 1,1,6,4\n";

fn skeleton(version: &str) -> Vec<u8> {
    use serde_json::json;
    let attachments =
        json!({"a":{"body":{"width":4,"height":2}},"b":{"wing":{"width":6,"height":4}}});
    let skins = if version.starts_with("3.7") {
        json!({"default":attachments})
    } else {
        json!([{"name":"default","attachments":attachments}])
    };
    serde_json::to_vec(&json!({"skeleton":{"spine":version},"bones":[{"name":"root"}],
        "slots":[{"name":"a","bone":"root","attachment":"body"},{"name":"b","bone":"root","attachment":"wing","blend":"multiply"}],
        "skins":skins,"animations":{"0":{},"1_2":{"bones":{"root":{"translate":[{"x":1},{"time":1,"x":3}]}}}}
    })).unwrap()
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(w, h, image::Rgba([240, 80, 0, 128]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

fn asset() -> DecodedAsset {
    decode_spine(&skeleton("3.8.99"), ATLAS, &[png(4, 2), png(2, 4)]).unwrap()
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
                frame_idx: frame
            }
        );
        assert!(req.base_url.ends_with(&req.stem));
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
            epochs,
            battle: req.is_battle,
            state: State::Waiting(asset()),
            last_used_frame: 0,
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
    m.admit(&c.key, 63);
    assert_eq!(m.stats.fallback_exceeds_budget, 1);
    m.admit(&a.key, 64);
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (64, 0));
    assert!(!m.upload(&mut renderer, 1));
    m.frame = 2;
    m.admit(&b.key, 64);
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (32, 32));
    assert!(m.upload(&mut renderer, 1));
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (0, 64));
    m.frame = 3;
    m.admit(&b.key, 64);
    assert!(!m.entries.contains_key(&a.key));
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (64, 0));
    m.upload(&mut renderer, 1);
    m.remove(&b.key);
    assert_eq!((m.stats.reserved_bytes, m.stats.resident_bytes), (0, 0));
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
    m.admit(&pet.key, 128);
    m.admit(&battle.key, 128);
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
    assert!(m.draw(
        url,
        &pet,
        &host,
        (32, 32),
        || None,
        1,
        ruffle_render::matrix::Matrix::IDENTITY,
        &mut commands,
        Transform::default()
    ));
    assert!(
        matches!(&commands.commands[..], [ruffle_render::commands::Command::Blend(group,RenderBlendMode::Builtin(BlendMode::Layer))] if group.commands.len()==2)
    );
    aola_h5_pet::set_enabled(false);
    m.begin_render(&mut nav, &mut r);
    assert!(m.entries.is_empty());
    assert_eq!(m.stats.resident_bytes + m.stats.reserved_bytes, 0);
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
        m.admit(&req.key, 128);
    }
    m.upload(&mut r, 4);
    m.entries.get_mut(&a.key).unwrap().last_used_frame = 4;
    m.entries.get_mut(&b.key).unwrap().last_used_frame = 2;
    m.frame = 7;
    waiting(&mut m, &c, epochs);
    m.admit(&c.key, 128);
    assert!(m.entries.contains_key(&a.key));
    assert!(!m.entries.contains_key(&b.key));
    assert_eq!((m.stats.resident_bytes, m.stats.reserved_bytes), (64, 64));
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
        let asset = decode_spine(&json, &atlas, &[png]).unwrap();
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
