//! Registration uses visible content so transparent bitmap gutters do not change model scale.
use super::{asset::Batch, decode::DecodedPage};
use std::collections::{HashMap, VecDeque};

pub(crate) type Bounds = (f32, f32, f32, f32);
const MIN_ALPHA: u8 = 16;

pub(crate) fn bitmap_bounds(width: u32, rgba: &[u8]) -> Option<Bounds> {
    if width == 0 {
        return None;
    }
    let mut bounds = (width as usize, usize::MAX, 0, 0);
    for (y, row) in rgba.chunks_exact(width as usize * 4).enumerate() {
        let mut pixels = row.chunks_exact(4);
        if let Some(left) = pixels.position(|p| p[3] >= MIN_ALPHA) {
            let right = pixels
                .rposition(|p| p[3] >= MIN_ALPHA)
                .map_or(left, |i| left + 1 + i);
            bounds = (
                bounds.0.min(left),
                bounds.1.min(y),
                bounds.2.max(right + 1),
                y + 1,
            );
        }
    }
    (bounds.3 > 0).then_some((
        bounds.0 as f32,
        bounds.1 as f32,
        bounds.2 as f32,
        bounds.3 as f32,
    ))
}

fn envelope(a: [f32; 4], b: [f32; 4], c: [f32; 4]) -> Bounds {
    (
        a[0].min(b[0]).min(c[0]),
        a[1].min(b[1]).min(c[1]),
        a[0].max(b[0]).max(c[0]),
        a[1].max(b[1]).max(c[1]),
    )
}

fn geometry<'a>(batches: impl Iterator<Item = &'a Batch>) -> Option<Bounds> {
    let mut b = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for &[x, y, _, _] in batches.flat_map(|batch| &batch.vertices) {
        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    }
    (b.0 < b.2 && b.1 < b.3).then_some(b)
}

pub(super) fn bounds(batches: &[Batch], pages: Option<&VecDeque<DecodedPage>>) -> Option<Bounds> {
    let rect = geometry(batches.iter())?;
    Some(pages.and_then(|p| pose_bounds(batches.iter(), p, rect)).unwrap_or(rect))
}

// Some battle rigs park a few visible effects or an opposite-side slot far outside
// the idle body. Preserve the full measurement too, including for scenic models.
pub(super) fn isolated_body(batches: &[Batch], pages: &VecDeque<DecodedPage>) -> Option<Bounds> {
    let visible = batches.iter().filter(|b| b.attachments > 0 && b.color[3] >= MIN_ALPHA);
    let first = visible.clone().next()?.branch;
    if visible.clone().all(|b| b.branch == first) {
        return None;
    }
    let mut counts = HashMap::new();
    let mut total = 0;
    for batch in visible.clone() {
        *counts.entry(batch.branch).or_insert(0) += batch.attachments;
        total += batch.attachments;
    }
    let (main, count) = counts.into_iter().max_by_key(|&(_, n)| n)?;
    if count < 8 || count * 5 < total * 4 {
        return None;
    }
    let body = visible.clone().filter(|b| b.branch == main);
    let rect @ (x, y, r, d) = geometry(body.clone())?;
    let (l, t, right, bottom) = geometry(visible.filter(|b| b.branch != main))?;
    let gap = (x - right).max(l - r).max(y - bottom).max(t - d);
    if gap < (r - x).max(d - y) * 0.5 {
        return None;
    }
    pose_bounds(body, pages, rect)
}

// Only accept a substantial correction corroborated by the original idle bitmap.
// In particular, a distant branch can be intentional when the full aspect matches.
pub(super) fn matches_body(full: Bounds, body: Bounds, flash: Bounds) -> bool {
    let compare = |(x, y, r, d): Bounds| {
        let sx = (flash.2 - flash.0) / (r - x);
        let sy = (flash.3 - flash.1) / (d - y);
        (sx.min(sy), sx.min(sy) / sx.max(sy))
    };
    let (old_scale, old_match) = compare(full);
    let (new_scale, new_match) = compare(body);
    old_scale < new_scale * 0.7 && old_match < 0.92 && new_match >= 0.96
}

/// Sample triangle coverage only while the decoded atlas is already owned by the worker.
/// Limit total sampling work independently of skeleton size, with no extra image allocation.
fn pose_bounds<'a>(
    batches: impl Iterator<Item = &'a Batch> + Clone,
    pages: &VecDeque<DecodedPage>,
    geometry: Bounds,
) -> Option<Bounds> {
    fn triangles(b: &Batch) -> impl Iterator<Item = [[f32; 4]; 3]> + '_ {
        b.indices.chunks_exact(3).map(|i| {
            [
                b.vertices[i[0] as usize],
                b.vertices[i[1] as usize],
                b.vertices[i[2] as usize],
            ]
        })
    }
    let mut area = 0.0;
    for batch in batches.clone() {
        for [a, b, c] in triangles(batch) {
            let (x, y, r, d) = envelope(a, b, c);
            area += (r - x) * (d - y);
        }
    }
    let extent = (geometry.2 - geometry.0).max(geometry.3 - geometry.1);
    let step = (extent / 2048.0)
        .max((area / 4_000_000.0_f32).sqrt())
        .max((extent / 64.0).min(0.5));
    if !step.is_finite() || step <= 0.0 {
        return None;
    }
    let mut bounds = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for batch in batches {
        if batch.color[3] < MIN_ALPHA {
            continue;
        }
        let page = &pages[batch.page];
        for [a, b, c] in triangles(batch) {
            let (x0, y0, x1, y1) = envelope(a, b, c);
            if x0 >= bounds.0 && x1 <= bounds.2 && y0 >= bounds.1 && y1 <= bounds.3 {
                continue;
            }
            let (bx, by, cx, cy) = (b[0] - a[0], b[1] - a[1], c[0] - a[0], c[1] - a[1]);
            let det = bx * cy - by * cx;
            if det.abs() < f32::EPSILON {
                continue;
            }
            let rows = ((y1 - y0) / step).ceil() as usize;
            let cols = ((x1 - x0) / step).ceil() as usize;
            for row in 0..rows {
                let y = y0 + (row as f32 + 0.5) * step;
                for col in 0..cols {
                    let x = x0 + (col as f32 + 0.5) * step;
                    if x >= bounds.0 && x <= bounds.2 && y >= bounds.1 && y <= bounds.3 {
                        continue;
                    }
                    let wb = ((x - a[0]) * cy - (y - a[1]) * cx) / det;
                    let wc = (bx * (y - a[1]) - by * (x - a[0])) / det;
                    if wb < 0.0 || wc < 0.0 || wb + wc > 1.0 {
                        continue;
                    }
                    let uv = |i: usize| a[i] + wb * (b[i] - a[i]) + wc * (c[i] - a[i]);
                    let px = ((uv(2) * page.width as f32) as usize).min(page.width as usize - 1);
                    let py = ((uv(3) * page.height as f32) as usize).min(page.height as usize - 1);
                    let alpha = page.rgba[4 * (py * page.width as usize + px) + 3];
                    if u16::from(alpha) * u16::from(batch.color[3]) >= u16::from(MIN_ALPHA) * 255 {
                        bounds = (
                            bounds.0.min(x - step * 0.5),
                            bounds.1.min(y - step * 0.5),
                            bounds.2.max(x + step * 0.5),
                            bounds.3.max(y + step * 0.5),
                        );
                    }
                }
            }
        }
    }
    (bounds.0 < bounds.2 && bounds.1 < bounds.3).then_some(bounds)
}

pub(super) fn fit_poster((x0, y0, x1, y1): Bounds, (l, t, r, b): Bounds, cover: bool) -> (f32, f32, f32) {
    let (sx, sy) = ((r-l)/(x1-x0), (b-t)/(y1-y0));
    let scale = if cover { sx.max(sy) } else { sx.min(sy) };
    (scale, (l+r-(x0+x1)*scale)*0.5, (t+b-(y0+y1)*scale)*0.5)
}

pub(super) fn fit(source: Bounds, target: Bounds, battle: bool) -> (f32, f32, f32) {
    let (x0, y0, x1, y1) = source;
    let (left, top, right, bottom) = target;
    let scale = ((right - left) / (x1 - x0)).min((bottom - top) / (y1 - y0));
    let anchor = if battle && x0 <= 0.0 && x1 >= 0.0 {
        0.0
    } else {
        (x0 + x1) * 0.5
    };
    let dx = (left + right) * 0.5 - anchor * scale;
    let dy = if battle {
        bottom - y1 * scale
    } else {
        (top + bottom - (y0 + y1) * scale) * 0.5
    };
    (scale, dx, dy)
}
