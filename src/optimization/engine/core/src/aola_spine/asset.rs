// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. https://mozilla.org/MPL/2.0/
// Adapted from AolaLauncher upstream/ruffle/core/src/aola_spine.rs.
use super::LoadError;
use super::registration::{self, Bounds};
use serde_json::Value;
use std::collections::HashMap;
use swf::BlendMode;
#[path = "pose.rs"]
mod pose;
pub(super) use pose::{Batch, EvalScratch};

#[derive(Clone, Debug)]
struct AtlasRegion {
    page: usize,
    u: f32,
    v: f32,
    u2: f32,
    v2: f32,
    rotation: u8,
    width: f32,
    height: f32,
    orig_w: f32,
    orig_h: f32,
    offset_x: f32,
    offset_y: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum TransformMode {
    Normal,
    OnlyTranslation,
    NoRotationOrReflection,
    NoScale,
    NoScaleOrReflection,
}

#[derive(Clone, Debug)]
struct BoneData {
    parent: Option<usize>,
    children: Vec<usize>,
    length: f32,
    x: f32,
    y: f32,
    rotation: f32,
    scale_x: f32,
    scale_y: f32,
    shear_x: f32,
    shear_y: f32,
    transform: TransformMode,
}

#[derive(Clone, Debug)]
struct SlotData {
    bone: usize,
    attachment: Option<String>,
    color: [f32; 4],
    blend: BlendMode,
}

#[derive(Clone, Debug)]
enum MeshVertices {
    Rigid(Vec<f32>),                            // [x0, y0, x1, y1, ...]
    Weighted(Vec<Vec<(usize, f32, f32, f32)>>), // per vertex: [(bone_idx, vx, vy, weight)]
}

#[derive(Clone, Debug)]
enum Attachment {
    Region {
        region: AtlasRegion,
        x: f32,
        y: f32,
        rotation: f32,
        scale_x: f32,
        scale_y: f32,
        width: f32,
        height: f32,
        color: [f32; 4],
    },
    Mesh {
        region: AtlasRegion,
        uvs: Vec<f32>,
        triangles: Vec<u32>,
        vertices: MeshVertices,
        color: [f32; 4],
    },
    Path {
        vertices: MeshVertices,
        vertex_count: usize,
        closed: bool,
        constant_speed: bool,
        lengths: Vec<f32>,
    },
    Clipping {
        vertices: MeshVertices,
        vertex_count: usize,
        end_slot: Option<usize>,
    },
}

#[derive(Clone, Debug)]
struct IkConstraintData {
    order: i32,
    bones: Vec<usize>,
    target: usize,
    mix: f32,
    bend_direction: f32,
    compress: bool,
    stretch: bool,
}

#[derive(Clone, Debug)]
struct TransformConstraintData {
    order: i32,
    bones: Vec<usize>,
    target: usize,
    name: String,
    mix: [f32; 6],
    offset_rotation: f32,
    offset_x: f32,
    offset_y: f32,
    offset_scale_x: f32,
    offset_scale_y: f32,
    offset_shear_y: f32,
    relative: bool,
    local: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum PositionMode {
    Fixed,
    Percent,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum SpacingMode {
    Length,
    Fixed,
    Percent,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum RotateMode {
    Tangent,
    Chain,
    ChainScale,
}

#[derive(Clone, Debug)]
struct PathConstraintData {
    order: i32,
    bones: Vec<usize>,
    target_slot: usize,
    position_mode: PositionMode,
    spacing_mode: SpacingMode,
    rotate_mode: RotateMode,
    offset_rotation: f32,
    position: f32,
    spacing: f32,
    rotate_mix: f32,
    translate_mix: f32,
}

#[derive(Copy, Clone, Debug)]
enum ConstraintRef {
    Ik(usize),
    Transform(usize),
    Path(usize),
}

#[derive(Clone, Debug)]
enum Curve {
    Linear,
    Stepped,
    Bezier(f32, f32, f32, f32),
    Absolute(Vec<[f32; 4]>),
}

impl Curve {
    fn value(&self, channel: usize, time: f32, start: f32, end: f32, a: f32, b: f32) -> f32 {
        let fraction = ((time - start) / (end - start).max(f32::EPSILON)).clamp(0.0, 1.0);
        if let Self::Absolute(points) = self
            && let Some(&[x1, y1, x2, y2]) = points.get(channel)
        {
            let cubic = |u: f32, a: f32, b: f32, c: f32, d: f32| {
                let v = 1.0 - u;
                v * v * v * a + 3.0 * v * v * u * b + 3.0 * v * u * u * c + u * u * u * d
            };
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..15 {
                let mid = (lo + hi) * 0.5;
                if cubic(mid, start, x1, x2, end) < time {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            return cubic((lo + hi) * 0.5, a, y1, y2, b);
        }
        a + (b - a) * self.apply(fraction)
    }

    fn apply(&self, t: f32) -> f32 {
        match *self {
            Curve::Linear | Curve::Absolute(_) => t,
            Curve::Stepped => 0.0,
            Curve::Bezier(cx1, cy1, cx2, cy2) => {
                // Spine 3.x tables interpolate ten equal parameter intervals.
                let mut previous = (0.0, 0.0);
                for i in 1..=10 {
                    let u = i as f32 / 10.0;
                    let v = 1.0 - u;
                    let cubic = |a, b| 3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u;
                    let point = (cubic(cx1, cx2), cubic(cy1, cy2));
                    if point.0 >= t {
                        return previous.1
                            + (point.1 - previous.1) * (t - previous.0)
                                / (point.0 - previous.0).max(f32::EPSILON);
                    }
                    previous = point;
                }
                1.0
            }
        }
    }
}

#[derive(Clone, Debug)]
struct RotateKey {
    time: f32,
    angle: f32,
    curve: Curve,
}

#[derive(Clone, Debug)]
struct Vec2Key {
    time: f32,
    x: f32,
    y: f32,
    curve: Curve,
}

#[derive(Clone, Debug)]
struct ScalarKey {
    time: f32,
    value: f32,
    curve: Curve,
}

#[derive(Clone, Debug)]
struct BoneTimeline {
    bone: usize,
    rotate: Vec<RotateKey>,
    translate: Vec<Vec2Key>,
    scale: Vec<Vec2Key>,
    shear: Vec<Vec2Key>,
    axes: Vec<(usize, Vec<ScalarKey>)>,
}

#[derive(Clone, Debug)]
struct SlotAttachKey {
    time: f32,
    name: Option<String>,
}

#[derive(Clone, Debug)]
struct SlotColorKey {
    time: f32,
    color: [f32; 4],
    curve: Curve,
}

#[derive(Clone, Debug)]
struct SlotTimeline {
    slot: usize,
    attachment: Vec<SlotAttachKey>,
    color: Vec<SlotColorKey>,
}

#[derive(Clone, Debug)]
struct DeformKey {
    time: f32,
    offset: usize,
    vertices: Vec<f32>,
    curve: Curve,
}

#[derive(Clone, Debug)]
struct DeformTimeline {
    slot: usize,
    attachment: String,
    keys: Vec<DeformKey>,
}

#[derive(Clone, Debug)]
struct IkTimeline {
    ik_index: usize,
    keys: Vec<(f32, f32, f32, Curve)>, // (time, mix, bend_direction, curve)
}

#[derive(Clone, Debug)]
struct PathTimeline {
    path_index: usize,
    position: Vec<ScalarKey>,
    spacing: Vec<ScalarKey>,
    mix: Vec<Vec2Key>, // (rotate_mix, translate_mix)
}

#[derive(Clone, Debug)]
struct DrawOrderKey {
    time: f32,
    order: Vec<usize>,
}

#[derive(Clone, Debug)]
struct Animation {
    duration: f32,
    bones: Vec<BoneTimeline>,
    slots: Vec<SlotTimeline>,
    deforms: Vec<DeformTimeline>,
    iks: Vec<IkTimeline>,
    transforms: HashMap<usize, Vec<TransformKey>>,
    paths: Vec<PathTimeline>,
    draw_order: Vec<DrawOrderKey>,
}

#[derive(Copy, Clone, Debug)]
struct LocalBone {
    x: f32,
    y: f32,
    rotation: f32,
    scale_x: f32,
    scale_y: f32,
    shear_x: f32,
    shear_y: f32,
}

#[derive(Copy, Clone, Debug)]
struct WorldBone {
    a: f32,
    b: f32,
    c: f32,
    d: f32,
    x: f32,
    y: f32,
}

pub struct SpineAsset {
    bones: Vec<BoneData>,
    slots: Vec<SlotData>,
    deform_parents: Vec<HashMap<String, String>>,
    attachments: Vec<HashMap<String, Attachment>>,
    iks: Vec<IkConstraintData>,
    transforms: Vec<TransformConstraintData>,
    paths: Vec<PathConstraintData>,
    constraint_order: Vec<ConstraintRef>,
    animations: HashMap<String, Animation>,
    default_backpack_animation: Option<String>,

    side_bounds: [Option<Bounds>; 2],
    body_bounds: [Option<Bounds>; 2],
    pub(super) setup_bounds: (f32, f32, f32, f32),
    pub(super) fps: f32,
}
fn parse_hex_color(s: &str) -> [f32; 4] {
    let bytes = s.as_bytes();
    let hex = |i: usize| -> f32 {
        if i + 2 <= bytes.len() && s.is_ascii() {
            u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(255) as f32 / 255.0
        } else {
            1.0
        }
    };
    [hex(0), hex(2), hex(4), hex(6)]
}

fn transform_mix(frame: &Value) -> [f32; 6] {
    let mix = |old: &str, new: &str| {
        frame[new]
            .as_f64()
            .or_else(|| frame[old].as_f64())
            .unwrap_or(1.0) as f32
    };
    let x = mix("translateMix", "mixX");
    let sx = mix("scaleMix", "mixScaleX");
    [
        mix("rotateMix", "mixRotate"),
        x,
        frame["mixY"].as_f64().map_or(x, |v| v as f32),
        sx,
        frame["mixScaleY"].as_f64().map_or(sx, |v| v as f32),
        mix("shearMix", "mixShearY"),
    ]
}

#[derive(Clone, Debug)]
struct TransformKey {
    time: f32,
    mix: [f32; 6],
    curve: Curve,
}

fn parse_curve(v: &Value, modern: bool) -> Curve {
    match v.get("curve") {
        Some(Value::String(s)) if s == "stepped" => Curve::Stepped,
        Some(Value::Array(arr)) if modern => Curve::Absolute(
            arr.chunks_exact(4)
                .map(|p| std::array::from_fn(|i| p[i].as_f64().unwrap_or(0.0) as f32))
                .collect(),
        ),
        Some(Value::Array(arr)) if arr.len() >= 4 => Curve::Bezier(
            arr[0].as_f64().unwrap_or(0.0) as f32,
            arr[1].as_f64().unwrap_or(0.0) as f32,
            arr[2].as_f64().unwrap_or(1.0) as f32,
            arr[3].as_f64().unwrap_or(1.0) as f32,
        ),
        // Spine 3.8 numeric curve format: `curve: cx1, c2: cy1, c3: cx2, c4: cy2`
        Some(Value::Number(n)) => {
            let cx1 = n.as_f64().unwrap_or(0.0) as f32;
            let cy1 = v.get("c2").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32;
            let cx2 = v.get("c3").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
            let cy2 = v.get("c4").and_then(|x| x.as_f64()).unwrap_or(1.0) as f32;
            Curve::Bezier(cx1, cy1, cx2, cy2)
        }
        _ => Curve::Linear,
    }
}
fn parse_atlas(atlas: &str, dims: &[(u32, u32)]) -> Option<HashMap<String, AtlasRegion>> {
    fn numbers<const N: usize>(value: &str) -> Option<[f32; N]> {
        let mut parts = value.split(',');
        let mut result = [0.0; N];
        for v in &mut result {
            *v = parts.next()?.trim().parse().ok()?;
        }
        parts.next().is_none().then_some(result)
    }
    let mut regions = HashMap::new();
    let mut lines = atlas.lines().map(str::trim).peekable();
    let mut page = 0;
    while lines.peek().is_some() {
        if lines.next_if(|s| s.is_empty()).is_some() {
            continue;
        }
        lines.next()?; // page filename
        let &(w, h) = dims.get(page)?;
        let (mut pw, mut ph) = (w as f32, h as f32);
        while let Some(header) = lines.next_if(|l| l.contains(':')) {
            let (field, value) = header.split_once(':')?;
            if field == "size" {
                [pw, ph] = numbers(value)?;
            }
        }
        if pw <= 0.0 || ph <= 0.0 {
            return None;
        }
        while let Some(name) = lines.next_if(|l| !l.is_empty()) {
            let (mut xy, mut size, mut orig, mut offset) = ([0.0; 2], [0.0; 2], [0.0; 2], [0.0; 2]);
            let mut rotation = 0;
            while let Some(field) = lines.next_if(|l| l.contains(':')) {
                let (k, v) = field.split_once(':')?;
                match k.trim() {
                    "rotate" => {
                        rotation = match v.trim() {
                            "true" | "90" => 1,
                            "false" | "0" => 0,
                            "180" => 2,
                            "270" => 3,
                            _ => return None,
                        }
                    }
                    "xy" => xy = numbers(v)?,
                    "size" => size = numbers(v)?,
                    "orig" => orig = numbers(v)?,
                    "offset" => offset = numbers(v)?,
                    "bounds" => {
                        let [x, y, w, h] = numbers(v)?;
                        xy = [x, y];
                        size = [w, h];
                    }
                    "offsets" => {
                        let [x, y, w, h] = numbers(v)?;
                        offset = [x, y];
                        orig = [w, h];
                    }
                    _ => {}
                }
            }
            let [w, h] = size;
            if w <= 0.0 || h <= 0.0 {
                return None;
            }
            let (aw, ah) = if rotation % 2 == 1 { (h, w) } else { (w, h) };
            regions.insert(
                name.to_owned(),
                AtlasRegion {
                    page,
                    rotation,
                    u: xy[0] / pw,
                    v: xy[1] / ph,
                    u2: (xy[0] + aw) / pw,
                    v2: (xy[1] + ah) / ph,
                    width: w,
                    height: h,
                    orig_w: if orig[0] > 0.0 { orig[0] } else { w },
                    orig_h: if orig[1] > 0.0 { orig[1] } else { h },
                    offset_x: offset[0],
                    offset_y: offset[1],
                },
            );
        }
        page += 1;
    }
    (page == dims.len()).then_some(regions)
}

impl AtlasRegion {
    fn uv(&self, x: f32, y: f32) -> (f32, f32) {
        let (u, v) = match self.rotation {
            1 => (y, 1.0 - x),
            2 => (1.0 - x, 1.0 - y),
            3 => (1.0 - y, x),
            _ => (x, y),
        };
        (
            self.u + u * (self.u2 - self.u),
            self.v + v * (self.v2 - self.v),
        )
    }
}

fn parse_mesh_vertices(raw: &[f32], count: usize, bones: usize) -> Option<MeshVertices> {
    if raw.len() == count.checked_mul(2)? {
        return Some(MeshVertices::Rigid(raw.to_vec()));
    }
    let mut data = raw.iter().copied();
    let mut vertices = Vec::with_capacity(count.min(raw.len()));
    for _ in 0..count {
        let n = data.next()?;
        if n.fract() != 0.0 || n < 1.0 || n as usize > data.len() / 4 {
            return None;
        }
        let mut influences = Vec::with_capacity(n as usize);
        for _ in 0..n as usize {
            let bone = data.next()?;
            if bone.fract() != 0.0 || bone < 0.0 || bone as usize >= bones {
                return None;
            }
            influences.push((bone as usize, data.next()?, data.next()?, data.next()?));
        }
        vertices.push(influences);
    }
    data.next()
        .is_none()
        .then_some(MeshVertices::Weighted(vertices))
}

impl SpineAsset {
    #[cfg(test)]
    pub(super) fn parse(json: &[u8], atlas: &str, dims: &[(u32, u32)]) -> Result<Self, LoadError> {
        Self::parse_with_pages(json, atlas, dims, None)
    }
    pub(super) fn parse_with_pages(
        json: &[u8],
        atlas: &str,
        dims: &[(u32, u32)],
        pages: Option<&std::collections::VecDeque<super::DecodedPage>>,
    ) -> Result<Self, LoadError> {
        let root: Value =
            serde_json::from_slice(json).map_err(|e| LoadError::InvalidAsset(e.to_string()))?;
        let version = root["skeleton"]["spine"].as_str().unwrap_or("");
        if !["3.7", "3.8", "4"].iter().any(|v| {
            version == *v
                || version
                    .strip_prefix(v)
                    .is_some_and(|tail| tail.starts_with('.'))
        }) {
            return Err(LoadError::UnsupportedVersion);
        }
        Self::from_json(&root, atlas, dims, pages)
            .ok_or_else(|| LoadError::InvalidAsset("Invalid Spine skeleton".into()))
    }

    pub(super) fn static_poster(w: u32, h: u32) -> Result<Self, LoadError> {
        let json = serde_json::json!({
            "skeleton":{"spine":"3.8.99"}, "bones":[{"name":"root"}],
            "slots":[{"name":"poster","bone":"root","attachment":"poster"}],
            "skins":[{"name":"default","attachments":{"poster":{"poster":{"width":w,"height":h}}}}],
            "animations":{"0":{"bones":{"root":{"rotate":[{"time":1.0,"angle":0}]}}}}
        });
        let atlas = format!("poster.png\nsize: {w},{h}\nposter\n  xy: 0,0\n  size: {w},{h}\n  orig: {w},{h}\n  offset: 0,0\n");
        Self::from_json(&json, &atlas, &[(w,h)], None).ok_or_else(|| LoadError::InvalidAsset("Invalid poster quad".into()))
    }

    fn from_json(
        root: &Value,
        atlas: &str,
        dims: &[(u32, u32)],
        pages: Option<&std::collections::VecDeque<super::DecodedPage>>,
    ) -> Option<Self> {
        let regions = parse_atlas(atlas, dims)?;
        let modern = root["skeleton"]["spine"].as_str()?.starts_with("4.");

        // 1. Parse bones
        let bones_json = root.get("bones")?.as_array()?;
        if bones_json.is_empty() {
            return None;
        }
        let mut bone_index = HashMap::with_capacity(bones_json.len());
        let mut bones = Vec::with_capacity(bones_json.len());
        for (i, b) in bones_json.iter().enumerate() {
            let name = b.get("name")?.as_str()?;
            let parent = b
                .get("parent")
                .and_then(|v| v.as_str())
                .and_then(|p| bone_index.get(p).copied());
            bone_index.insert(name.to_string(), i);
            let transform = match b
                .get("inherit")
                .or_else(|| b.get("transform"))
                .and_then(|v| v.as_str())
            {
                Some("onlyTranslation") => TransformMode::OnlyTranslation,
                Some("noRotationOrReflection") => TransformMode::NoRotationOrReflection,
                Some("noScale") => TransformMode::NoScale,
                Some("noScaleOrReflection") => TransformMode::NoScaleOrReflection,
                _ => TransformMode::Normal,
            };
            bones.push(BoneData {
                children: Vec::new(),
                parent,
                length: b.get("length").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                x: b.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                y: b.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                rotation: b.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                scale_x: b.get("scaleX").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                scale_y: b.get("scaleY").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                shear_x: b.get("shearX").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                shear_y: b.get("shearY").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                transform,
            });
        }

        for i in 0..bones.len() {
            if let Some(p) = bones[i].parent {
                bones[p].children.push(i);
            }
        }
        // 2. Parse slots
        let slots_json = root.get("slots")?.as_array()?;
        let mut slot_index = HashMap::with_capacity(slots_json.len());
        let mut slots = Vec::with_capacity(slots_json.len());
        for (i, s) in slots_json.iter().enumerate() {
            let name = s.get("name")?.as_str()?;
            let bone = s
                .get("bone")
                .and_then(|v| v.as_str())
                .and_then(|b| bone_index.get(b).copied())
                .unwrap_or(0);
            let attachment = s
                .get("attachment")
                .and_then(|v| v.as_str())
                .map(|a| a.to_string());
            let color = s
                .get("color")
                .and_then(|v| v.as_str())
                .map(parse_hex_color)
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let blend = match s.get("blend").and_then(|v| v.as_str()) {
                Some("additive") => BlendMode::Add,
                Some("screen") => BlendMode::Screen,
                Some("multiply") => BlendMode::Multiply,
                _ => BlendMode::Normal,
            };
            slot_index.insert(name.to_string(), i);
            slots.push(SlotData {
                bone,
                attachment,
                color,
                blend,
            });
        }

        // 3. Parse constraints (IK, Transform, Path) in Spine `order`
        let mut iks = Vec::new();
        let mut ik_index = HashMap::new();
        if let Some(arr) = root.get("ik").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(target) = item
                    .get("target")
                    .and_then(|v| v.as_str())
                    .and_then(|b| bone_index.get(b).copied())
                else {
                    continue;
                };
                let cbones: Vec<usize> = item
                    .get("bones")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().and_then(|b| bone_index.get(b).copied()))
                            .collect()
                    })
                    .unwrap_or_default();
                if cbones.is_empty() {
                    continue;
                }
                let bend_positive = item
                    .get("bendPositive")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                ik_index.insert(name.to_string(), iks.len());
                iks.push(IkConstraintData {
                    order: item.get("order").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    bones: cbones,
                    target,
                    mix: item.get("mix").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                    bend_direction: if bend_positive { 1.0 } else { -1.0 },
                    compress: item
                        .get("compress")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    stretch: item
                        .get("stretch")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                });
            }
        }

        let mut transforms = Vec::new();
        if let Some(arr) = root.get("transform").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(target) = item
                    .get("target")
                    .and_then(|v| v.as_str())
                    .and_then(|b| bone_index.get(b).copied())
                else {
                    continue;
                };
                let cbones: Vec<usize> = item
                    .get("bones")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().and_then(|b| bone_index.get(b).copied()))
                            .collect()
                    })
                    .unwrap_or_default();
                if cbones.is_empty() {
                    continue;
                }
                transforms.push(TransformConstraintData {
                    order: item.get("order").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    bones: cbones,
                    target,
                    name: item["name"].as_str()?.to_owned(),
                    mix: transform_mix(item),
                    offset_rotation: item.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        as f32,
                    offset_x: item.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    offset_y: item.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    offset_scale_x: item.get("scaleX").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        as f32,
                    offset_scale_y: item.get("scaleY").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        as f32,
                    offset_shear_y: item.get("shearY").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        as f32,
                    relative: item
                        .get("relative")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    local: item.get("local").and_then(|v| v.as_bool()).unwrap_or(false),
                });
            }
        }

        let mut paths = Vec::new();
        let mut path_index = HashMap::new();
        if let Some(arr) = root
            .get("path")
            .or_else(|| root.get("paths"))
            .and_then(|v| v.as_array())
        {
            for item in arr {
                let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(target_slot) = item
                    .get("target")
                    .and_then(|v| v.as_str())
                    .and_then(|s| slot_index.get(s).copied())
                else {
                    continue;
                };
                let cbones: Vec<usize> = item
                    .get("bones")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().and_then(|b| bone_index.get(b).copied()))
                            .collect()
                    })
                    .unwrap_or_default();
                if cbones.is_empty() {
                    continue;
                }
                let position_mode = match item.get("positionMode").and_then(|v| v.as_str()) {
                    Some("fixed") => PositionMode::Fixed,
                    _ => PositionMode::Percent,
                };
                let spacing_mode = match item.get("spacingMode").and_then(|v| v.as_str()) {
                    Some("fixed") => SpacingMode::Fixed,
                    Some("percent") => SpacingMode::Percent,
                    _ => SpacingMode::Length,
                };
                let rotate_mode = match item.get("rotateMode").and_then(|v| v.as_str()) {
                    Some("chain") => RotateMode::Chain,
                    Some("chainScale") => RotateMode::ChainScale,
                    _ => RotateMode::Tangent,
                };
                path_index.insert(name.to_string(), paths.len());
                paths.push(PathConstraintData {
                    order: item.get("order").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    bones: cbones,
                    target_slot,
                    position_mode,
                    spacing_mode,
                    rotate_mode,
                    offset_rotation: item.get("rotation").and_then(|v| v.as_f64()).unwrap_or(0.0)
                        as f32,
                    position: item.get("position").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    spacing: item.get("spacing").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    rotate_mix: item
                        .get("rotateMix")
                        .or_else(|| item.get("mixRotate"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32,
                    translate_mix: item
                        .get("translateMix")
                        .or_else(|| item.get("mixX"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0) as f32,
                });
            }
        }

        let mut ordered: Vec<(i32, ConstraintRef)> = Vec::new();
        for (i, c) in iks.iter().enumerate() {
            ordered.push((c.order, ConstraintRef::Ik(i)));
        }
        for (i, c) in transforms.iter().enumerate() {
            ordered.push((c.order, ConstraintRef::Transform(i)));
        }
        for (i, c) in paths.iter().enumerate() {
            ordered.push((c.order, ConstraintRef::Path(i)));
        }
        ordered.sort_by_key(|(o, _)| *o);
        let constraint_order: Vec<ConstraintRef> = ordered.into_iter().map(|(_, r)| r).collect();

        // 4. Parse skins (supports BOTH Spine 3.7 object map AND Spine 3.8+ array format)
        let mut attachments: Vec<HashMap<String, Attachment>> = vec![HashMap::new(); slots.len()];
        let mut pending_linked = Vec::new();

        let mut skin_maps: Vec<&serde_json::Map<String, Value>> = Vec::new();
        if let Some(skins_val) = root.get("skins") {
            if let Some(obj) = skins_val.as_object() {
                if let Some(def) = obj.get("default").and_then(|v| v.as_object()) {
                    skin_maps.push(def);
                } else if let Some(first) = obj.values().next().and_then(|v| v.as_object()) {
                    skin_maps.push(first);
                }
            } else if let Some(arr) = skins_val.as_array() {
                for skin in arr {
                    let is_default = skin
                        .get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(|n| n == "default");
                    if is_default
                        && let Some(att_map) = skin.get("attachments").and_then(|v| v.as_object())
                    {
                        skin_maps.push(att_map);
                    }
                }
                if skin_maps.is_empty()
                    && let Some(att_map) = arr
                        .first()
                        .and_then(|s| s.get("attachments"))
                        .and_then(|v| v.as_object())
                {
                    skin_maps.push(att_map);
                }
            }
        }

        for skin_map in skin_maps {
            for (slot_name, slot_atts) in skin_map {
                let Some(&si) = slot_index.get(slot_name) else {
                    continue;
                };
                let Some(atts_obj) = slot_atts.as_object() else {
                    continue;
                };
                for (att_name, att_val) in atts_obj {
                    let ty = att_val
                        .get("type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("region");
                    let color = att_val
                        .get("color")
                        .and_then(|v| v.as_str())
                        .map(parse_hex_color)
                        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                    match ty {
                        "path" => {
                            let vertex_count = att_val
                                .get("vertexCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0)
                                as usize;
                            let raw_verts: Vec<f32> = att_val
                                .get("vertices")
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    a.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect()
                                })
                                .unwrap_or_default();
                            if vertex_count > raw_verts.len() {
                                return None;
                            }
                            if vertex_count < 3 || raw_verts.is_empty() {
                                continue;
                            }
                            let lengths: Vec<f32> = att_val
                                .get("lengths")
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    a.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect()
                                })
                                .unwrap_or_default();
                            attachments[si].insert(
                                att_name.clone(),
                                Attachment::Path {
                                    vertices: parse_mesh_vertices(
                                        &raw_verts,
                                        vertex_count,
                                        bones.len(),
                                    )?,
                                    vertex_count,
                                    closed: att_val
                                        .get("closed")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(false),
                                    constant_speed: att_val
                                        .get("constantSpeed")
                                        .and_then(|v| v.as_bool())
                                        .unwrap_or(true),
                                    lengths,
                                },
                            );
                        }
                        "clipping" => {
                            let vertex_count = att_val
                                .get("vertexCount")
                                .and_then(|v| v.as_u64())
                                .unwrap_or(0)
                                as usize;
                            let raw_verts: Vec<f32> = att_val
                                .get("vertices")
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    a.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect()
                                })
                                .unwrap_or_default();
                            if vertex_count > raw_verts.len() {
                                return None;
                            }
                            if vertex_count < 3 || raw_verts.is_empty() {
                                continue;
                            }
                            let end_slot = att_val
                                .get("end")
                                .and_then(|v| v.as_str())
                                .and_then(|s| slot_index.get(s).copied());
                            attachments[si].insert(
                                att_name.clone(),
                                Attachment::Clipping {
                                    vertices: parse_mesh_vertices(
                                        &raw_verts,
                                        vertex_count,
                                        bones.len(),
                                    )?,
                                    vertex_count,
                                    end_slot,
                                },
                            );
                        }
                        "linkedmesh" => {
                            let reg_key = att_val
                                .get("path")
                                .or_else(|| att_val.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or(att_name.as_str());
                            let region = regions.get(reg_key).cloned();
                            let inherit = att_val
                                .get("deform")
                                .or_else(|| att_val.get("timelines"))
                                .and_then(Value::as_bool)
                                .unwrap_or(true);
                            let Some(parent_name) = att_val.get("parent").and_then(|v| v.as_str())
                            else {
                                continue;
                            };
                            pending_linked.push((
                                si,
                                att_name.clone(),
                                parent_name.to_string(),
                                region,
                                color,
                                inherit,
                            ));
                        }
                        "region" => {
                            let reg_key = att_val
                                .get("path")
                                .or_else(|| att_val.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or(att_name.as_str());
                            let Some(region) = regions.get(reg_key).cloned() else {
                                continue;
                            };
                            attachments[si].insert(
                                att_name.clone(),
                                Attachment::Region {
                                    width: att_val
                                        .get("width")
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(f64::from(region.orig_w))
                                        as f32,
                                    height: att_val
                                        .get("height")
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(f64::from(region.orig_h))
                                        as f32,
                                    x: att_val.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                        as f32,
                                    y: att_val.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                        as f32,
                                    rotation: att_val
                                        .get("rotation")
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(0.0)
                                        as f32,
                                    scale_x: att_val
                                        .get("scaleX")
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(1.0)
                                        as f32,
                                    scale_y: att_val
                                        .get("scaleY")
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(1.0)
                                        as f32,
                                    region,
                                    color,
                                },
                            );
                        }
                        "mesh" => {
                            let reg_key = att_val
                                .get("path")
                                .or_else(|| att_val.get("name"))
                                .and_then(|v| v.as_str())
                                .unwrap_or(att_name.as_str());
                            let Some(region) = regions.get(reg_key).cloned() else {
                                continue;
                            };
                            let uvs: Vec<f32> = att_val
                                .get("uvs")
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    a.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect()
                                })
                                .unwrap_or_default();
                            let triangles: Vec<u32> = att_val
                                .get("triangles")
                                .and_then(|v| v.as_array())
                                .map(|a| a.iter().map(|n| n.as_u64().unwrap_or(0) as u32).collect())
                                .unwrap_or_default();
                            let raw_verts: Vec<f32> = att_val
                                .get("vertices")
                                .and_then(|v| v.as_array())
                                .map(|a| {
                                    a.iter().map(|n| n.as_f64().unwrap_or(0.0) as f32).collect()
                                })
                                .unwrap_or_default();
                            if !uvs.len().is_multiple_of(2)
                                || !triangles.len().is_multiple_of(3)
                                || triangles.iter().any(|i| *i as usize >= uvs.len() / 2)
                            {
                                return None;
                            }
                            if uvs.len() < 6 || triangles.len() < 3 || raw_verts.is_empty() {
                                continue;
                            }
                            let vertices =
                                parse_mesh_vertices(&raw_verts, uvs.len() / 2, bones.len())?;
                            attachments[si].insert(
                                att_name.clone(),
                                Attachment::Mesh {
                                    region,
                                    uvs,
                                    triangles,
                                    vertices,
                                    color,
                                },
                            );
                        }
                        _ => {}
                    }
                }
            }
        }

        // Resolve linked meshes against their parent mesh in the same slot
        let mut deform_parents = vec![HashMap::new(); slots.len()];
        for (si, att_name, parent_name, region, color, inherit) in pending_linked {
            if let Some(Attachment::Mesh {
                uvs,
                triangles,
                vertices,
                region: parent_region,
                ..
            }) = attachments[si].get(&parent_name).cloned()
            {
                if inherit {
                    deform_parents[si].insert(att_name.clone(), parent_name);
                }
                attachments[si].insert(
                    att_name,
                    Attachment::Mesh {
                        region: region.unwrap_or(parent_region),
                        uvs,
                        triangles,
                        vertices,
                        color,
                    },
                );
            }
        }

        // 5. Parse animations (bones, slots, deforms, ik, path, drawOrder)
        let mut animations = HashMap::new();
        if let Some(anims_obj) = root.get("animations").and_then(|v| v.as_object()) {
            for (anim_name, anim_val) in anims_obj {
                let mut duration = 0.0f32;
                let mut bone_tls = Vec::new();
                if let Some(bones_obj) = anim_val.get("bones").and_then(|v| v.as_object()) {
                    for (bname, btl) in bones_obj {
                        let Some(&bi) = bone_index.get(bname) else {
                            continue;
                        };
                        let mut rotate = Vec::new();
                        if let Some(arr) = btl.get("rotate").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                rotate.push(RotateKey {
                                    time,
                                    angle: k
                                        .get("angle")
                                        .or_else(|| k.get("value"))
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(0.0)
                                        as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        let mut translate = Vec::new();
                        if let Some(arr) = btl.get("translate").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                translate.push(Vec2Key {
                                    time,
                                    x: k.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    y: k.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        let mut scale = Vec::new();
                        if let Some(arr) = btl.get("scale").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                scale.push(Vec2Key {
                                    time,
                                    x: k.get("x").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                    y: k.get("y").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        let mut shear = Vec::new();
                        if let Some(arr) = btl.get("shear").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                shear.push(Vec2Key {
                                    time,
                                    x: k.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    y: k.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        let mut axes = Vec::new();
                        for (axis, field) in [
                            "translatex",
                            "translatey",
                            "scalex",
                            "scaley",
                            "shearx",
                            "sheary",
                        ]
                        .iter()
                        .enumerate()
                        {
                            if let Some(frames) = btl.get(*field).and_then(Value::as_array) {
                                let mut keys = Vec::new();
                                for frame in frames {
                                    let time = frame["time"].as_f64().unwrap_or(0.0) as f32;
                                    duration = duration.max(time);
                                    keys.push(ScalarKey {
                                        time,
                                        value: frame["value"].as_f64().unwrap_or(
                                            if matches!(axis, 2 | 3) { 1.0 } else { 0.0 },
                                        ) as f32,
                                        curve: parse_curve(frame, modern),
                                    });
                                }
                                axes.push((axis, keys));
                            }
                        }
                        bone_tls.push(BoneTimeline {
                            axes,
                            bone: bi,
                            rotate,
                            translate,
                            scale,
                            shear,
                        });
                    }
                }

                let mut slot_tls = Vec::new();
                if let Some(slots_obj) = anim_val.get("slots").and_then(|v| v.as_object()) {
                    for (sname, stl) in slots_obj {
                        let Some(&si) = slot_index.get(sname) else {
                            continue;
                        };
                        let mut attachment = Vec::new();
                        if let Some(arr) = stl.get("attachment").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                attachment.push(SlotAttachKey {
                                    time,
                                    name: k
                                        .get("name")
                                        .and_then(|v| v.as_str())
                                        .map(|s| s.to_string()),
                                });
                            }
                        }
                        let mut color = Vec::new();
                        if let Some(arr) = stl
                            .get("color")
                            .or_else(|| stl.get("rgba"))
                            .and_then(|v| v.as_array())
                        {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                let col = k
                                    .get("color")
                                    .and_then(|v| v.as_str())
                                    .map(parse_hex_color)
                                    .unwrap_or([1.0, 1.0, 1.0, 1.0]);
                                color.push(SlotColorKey {
                                    time,
                                    color: col,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        slot_tls.push(SlotTimeline {
                            slot: si,
                            attachment,
                            color,
                        });
                    }
                }

                let mut deform_tls = Vec::new();
                if let Some(deforms_obj) = anim_val
                    .get("deform")
                    .or_else(|| anim_val.get("ffd"))
                    .or_else(|| anim_val.get("attachments"))
                    .and_then(|v| v.as_object())
                {
                    for skin_val in deforms_obj.values() {
                        let Some(skin_obj) = skin_val.as_object() else {
                            continue;
                        };
                        for (sname, slot_deforms) in skin_obj {
                            let Some(&si) = slot_index.get(sname) else {
                                continue;
                            };
                            let Some(att_deforms) = slot_deforms.as_object() else {
                                continue;
                            };
                            for (att_name, keys_val) in att_deforms {
                                let Some(arr) =
                                    keys_val.get("deform").unwrap_or(keys_val).as_array()
                                else {
                                    continue;
                                };
                                let mut keys = Vec::with_capacity(arr.len());
                                for k in arr {
                                    let time = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                        as f32;
                                    duration = duration.max(time);
                                    let offset =
                                        k.get("offset").and_then(|v| v.as_u64()).unwrap_or(0)
                                            as usize;
                                    let vertices: Vec<f32> = k
                                        .get("vertices")
                                        .and_then(|v| v.as_array())
                                        .map(|a| {
                                            a.iter()
                                                .map(|n| n.as_f64().unwrap_or(0.0) as f32)
                                                .collect()
                                        })
                                        .unwrap_or_default();
                                    if offset.checked_add(vertices.len())? > 1_048_576 {
                                        return None;
                                    }
                                    keys.push(DeformKey {
                                        time,
                                        offset,
                                        vertices,
                                        curve: parse_curve(k, modern),
                                    });
                                }
                                if !keys.is_empty() {
                                    deform_tls.push(DeformTimeline {
                                        slot: si,
                                        attachment: att_name.clone(),
                                        keys,
                                    });
                                }
                            }
                        }
                    }
                }

                let mut ik_tls = Vec::new();
                if let Some(ik_obj) = anim_val.get("ik").and_then(|v| v.as_object()) {
                    for (name, arr_val) in ik_obj {
                        let Some(&ii) = ik_index.get(name) else {
                            continue;
                        };
                        let Some(arr) = arr_val.as_array() else {
                            continue;
                        };
                        let mut keys = Vec::with_capacity(arr.len());
                        for k in arr {
                            let time = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                            duration = duration.max(time);
                            let mix = k.get("mix").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                            let bend = if k
                                .get("bendPositive")
                                .and_then(|v| v.as_bool())
                                .unwrap_or(true)
                            {
                                1.0
                            } else {
                                -1.0
                            };
                            keys.push((time, mix, bend, parse_curve(k, modern)));
                        }
                        if !keys.is_empty() {
                            ik_tls.push(IkTimeline { ik_index: ii, keys });
                        }
                    }
                }

                let mut transform_tls = HashMap::new();
                if let Some(timelines) = anim_val["transform"].as_object() {
                    for (name, frames) in timelines {
                        if let Some(idx) = transforms.iter().position(|t| t.name == *name) {
                            let mut keys = Vec::new();
                            for frame in frames.as_array()? {
                                let time = frame["time"].as_f64().unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                keys.push(TransformKey {
                                    time,
                                    mix: transform_mix(frame),
                                    curve: parse_curve(frame, modern),
                                });
                            }
                            transform_tls.insert(idx, keys);
                        }
                    }
                }
                let mut path_tls = Vec::new();
                if let Some(path_obj) = anim_val
                    .get("paths")
                    .or_else(|| anim_val.get("path"))
                    .and_then(|v| v.as_object())
                {
                    for (name, ptl) in path_obj {
                        let Some(&pi) = path_index.get(name) else {
                            continue;
                        };
                        let mut position = Vec::new();
                        if let Some(arr) = ptl.get("position").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                position.push(ScalarKey {
                                    time,
                                    value: k.get("position").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                        as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        let mut spacing = Vec::new();
                        if let Some(arr) = ptl.get("spacing").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                spacing.push(ScalarKey {
                                    time,
                                    value: k.get("spacing").and_then(|v| v.as_f64()).unwrap_or(0.0)
                                        as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        let mut mix = Vec::new();
                        if let Some(arr) = ptl.get("mix").and_then(|v| v.as_array()) {
                            for k in arr {
                                let time =
                                    k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                                duration = duration.max(time);
                                mix.push(Vec2Key {
                                    time,
                                    x: k.get("rotateMix")
                                        .or_else(|| k.get("mixRotate"))
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(1.0)
                                        as f32,
                                    y: k.get("translateMix")
                                        .or_else(|| k.get("mixX"))
                                        .and_then(|v| v.as_f64())
                                        .unwrap_or(1.0)
                                        as f32,
                                    curve: parse_curve(k, modern),
                                });
                            }
                        }
                        path_tls.push(PathTimeline {
                            path_index: pi,
                            position,
                            spacing,
                            mix,
                        });
                    }
                }

                let mut draw_order = Vec::new();
                if let Some(arr) = anim_val
                    .get("drawOrder")
                    .or_else(|| anim_val.get("draworder"))
                    .and_then(|v| v.as_array())
                {
                    let n = slots.len();
                    for k in arr {
                        let time = k.get("time").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                        duration = duration.max(time);
                        let mut order = vec![usize::MAX; n];
                        let mut unchanged = vec![0usize; n];
                        let mut orig_idx = 0usize;
                        let mut unch_idx = 0usize;
                        if let Some(offsets) = k.get("offsets").and_then(|v| v.as_array()) {
                            for off in offsets {
                                let Some(si) = off
                                    .get("slot")
                                    .and_then(|v| v.as_str())
                                    .and_then(|s| slot_index.get(s).copied())
                                else {
                                    continue;
                                };
                                let delta = off.get("offset").and_then(|v| v.as_i64()).unwrap_or(0)
                                    as isize;
                                while orig_idx < si && orig_idx < n {
                                    unchanged[unch_idx] = orig_idx;
                                    unch_idx += 1;
                                    orig_idx += 1;
                                }
                                if orig_idx != si {
                                    return None;
                                }
                                let dst = orig_idx.checked_add_signed(delta)?;
                                if dst >= n || order[dst] != usize::MAX {
                                    return None;
                                }
                                order[dst] = orig_idx;
                                orig_idx += 1;
                            }
                        }
                        while orig_idx < n {
                            unchanged[unch_idx] = orig_idx;
                            unch_idx += 1;
                            orig_idx += 1;
                        }
                        let mut ui = unch_idx;
                        for i in (0..n).rev() {
                            if order[i] == usize::MAX && ui > 0 {
                                ui -= 1;
                                order[i] = unchanged[ui];
                            }
                        }
                        for (i, slot_ref) in order.iter_mut().enumerate() {
                            if *slot_ref == usize::MAX {
                                *slot_ref = i;
                            }
                        }
                        draw_order.push(DrawOrderKey { time, order });
                    }
                }

                animations.insert(
                    anim_name.clone(),
                    Animation {
                        duration: duration.max(0.001),
                        bones: bone_tls,
                        slots: slot_tls,
                        deforms: deform_tls,
                        iks: ik_tls,
                        transforms: transform_tls,
                        paths: path_tls,
                        draw_order,
                    },
                );
            }
        }

        let default_backpack_animation = ["0", "animation", "1", "idle"].into_iter()
            .find(|name| animations.contains_key(*name)).map(str::to_owned)
            .or_else(|| animations.keys().min().cloned());

        let mut asset = SpineAsset {
            deform_parents,
            bones,
            slots,
            attachments,
            iks,
            transforms,
            paths,
            constraint_order,
            animations,
            default_backpack_animation,
            fps: root["skeleton"]["fps"]
                .as_f64()
                .filter(|v| *v > 0.0)
                .unwrap_or(25.0) as f32,
            side_bounds: [None; 2],
            body_bounds: [None; 2],
            setup_bounds: (0.0, 0.0, 0.0, 0.0),
        };
        let mut scratch = EvalScratch::default();
        asset.setup_bounds = asset
            .duration("0").and_then(|_| asset.bounds("0", &mut scratch, pages))
            .or_else(|| asset.default_backpack_animation().and_then(|a| asset.bounds(a, &mut scratch, pages)))
            .or_else(|| asset.bounds("", &mut scratch, pages))
            .or_else(|| {
                let skeleton = &root["skeleton"];
                let (x, y) = (
                    skeleton["x"].as_f64().unwrap_or_default() as f32,
                    skeleton["y"].as_f64().unwrap_or_default() as f32,
                );
                let (w, h) = (
                    skeleton["width"].as_f64()? as f32,
                    skeleton["height"].as_f64()? as f32,
                );
                (w > 0.0 && h > 0.0).then_some((x, -y - h, x + w, -y))
            })?;
        let mut branches = Vec::new();
        for (side, names) in [["1_0", "1_1"], ["2_0", "2_1"]].iter().enumerate() {
            if let Some(name) = names.iter().find(|n| asset.animations.contains_key(**n)) {
                if branches.is_empty() && pages.is_some() {
                    for (i, bone) in asset.bones.iter().enumerate() {
                        let branch = match bone.parent {
                            Some(p) if p < i && asset.bones[p].parent.is_some() => branches[p],
                            _ => i,
                        };
                        branches.push(branch);
                    }
                }
                let batches = scratch.evaluate_split(&asset, name, 0.0, &branches);
                asset.side_bounds[side] = registration::bounds(batches, pages);
                asset.body_bounds[side] = pages.and_then(|p| registration::isolated_body(batches, p));
            }
        }
        Some(asset)
    }

    fn bounds(
        &self,
        name: &str,
        scratch: &mut EvalScratch,
        pages: Option<&std::collections::VecDeque<super::DecodedPage>>,
    ) -> Option<(f32, f32, f32, f32)> {
        registration::bounds(scratch.evaluate(self, name, 0.0), pages)
    }

    pub(super) fn battle_bounds(&self, second_side: bool, flash: Bounds) -> Bounds {
        let full = self.registration_bounds(true, second_side);
        self.body_bounds[usize::from(second_side)]
            .filter(|&body| registration::matches_body(full, body, flash))
            .unwrap_or(full)
    }
    pub(super) fn registration_bounds(
        &self,
        battle: bool,
        second_side: bool,
    ) -> (f32, f32, f32, f32) {
        if battle {
            self.side_bounds[usize::from(second_side)].unwrap_or(self.setup_bounds)
        } else {
            self.setup_bounds
        }
    }
    pub(super) fn default_backpack_animation(&self) -> Option<&str> { self.default_backpack_animation.as_deref() }

    pub(super) fn duration(&self, name: &str) -> Option<f32> {
        Some(self.animations.get(name)?.duration)
    }
    #[cfg(test)]
    pub(super) fn bone_count(&self) -> usize {
        self.bones.len()
    }
}
