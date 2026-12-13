// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. https://mozilla.org/MPL/2.0/
// Adapted from AolaLauncher upstream/ruffle/core/src/aola_spine.rs.
use super::*;

pub(crate) struct Batch {
    pub branch: usize,
    pub attachments: usize,
    pub page: usize,
    pub blend: BlendMode,
    pub color: [u8; 4],
    pub vertices: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

#[derive(Default)]
pub(crate) struct EvalScratch {
    batches: Vec<Batch>,
    locals: Vec<LocalBone>,
    world: Vec<WorldBone>,
}

impl EvalScratch {
    pub(in crate::aola_spine) fn evaluate(
        &mut self,
        model: &SpineAsset,
        name: &str,
        time: f32,
    ) -> &[Batch] {
        self.evaluate_split(model, name, time, &[])
    }

    // Only the worker separates top-level branches for the idle registration measurement.
    // Playback passes an empty slice and retains the original batching and draw order.
    pub(super) fn evaluate_split(
        &mut self,
        model: &SpineAsset,
        name: &str,
        time: f32,
        branches: &[usize],
    ) -> &[Batch] {
        let anim = model.animations.get(name);
        let mut slot_att_override = vec![None; model.slots.len()];
        let mut slot_col_override = vec![None; model.slots.len()];
        if let Some(anim) = anim {
            for tl in &anim.slots {
                if tl.attachment.first().is_some_and(|k| k.time <= time) {
                    slot_att_override[tl.slot] = Some(sample_attachment(&tl.attachment, time));
                }
                if tl.color.first().is_some_and(|k| k.time <= time) {
                    slot_col_override[tl.slot] = Some(sample_color(&tl.color, time));
                }
            }
        }
        model.evaluate_skeleton(
            anim,
            time,
            &slot_att_override,
            &mut self.locals,
            &mut self.world,
        );
        let world = &self.world;
        let mut used = 0;
        let order = anim.and_then(|a| {
            a.draw_order
                .first()
                .filter(|k| k.time <= time)
                .map(|_| sample_draw_order(&a.draw_order, time))
        });

        // Active clipping polygon (in Flash Y-down skeleton space) + end slot
        let mut active_clip: Option<(Vec<Vec<(f32, f32)>>, Option<usize>)> = None;

        for i in 0..model.slots.len() {
            let si = order.map_or(i, |o| o[i]);
            let slot = &model.slots[si];
            let att_name = match slot_att_override[si] {
                Some(opt) => opt,
                None => slot.attachment.as_deref(),
            };
            if let Some(att_name) = att_name
                && let Some(att) = model.attachments[si].get(att_name)
            {
                match att {
                    Attachment::Clipping {
                        vertices,
                        vertex_count,
                        end_slot,
                    } => {
                        let deform_buf = anim.and_then(|a| {
                            a.deforms
                                .iter()
                                .find(|d| d.slot == si && d.attachment == att_name)
                                .map(|d| sample_deform(&d.keys, time))
                        });
                        let poly: Vec<(f32, f32)> = eval_vertex_positions(
                            vertices,
                            *vertex_count,
                            slot.bone,
                            &world,
                            deform_buf.as_deref(),
                        )
                        .into_iter()
                        .map(|(x, y)| (x, -y)) // Spine Y-up -> Flash Y-down
                        .collect();
                        if poly.len() >= 3 {
                            active_clip = Some((clip_pieces(poly), *end_slot));
                        }
                    }
                    Attachment::Region { region, color, .. }
                    | Attachment::Mesh { region, color, .. } => {
                        let scol = slot_col_override[si].unwrap_or(slot.color);
                        let alpha = scol[3] * color[3];
                        if alpha > 0.0 {
                            let qcol = [
                                (scol[0] * color[0] * 255.0).round().clamp(0.0, 255.0) as u8,
                                (scol[1] * color[1] * 255.0).round().clamp(0.0, 255.0) as u8,
                                (scol[2] * color[2] * 255.0).round().clamp(0.0, 255.0) as u8,
                                (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
                            ];
                            let branch = branches.get(slot.bone).copied().unwrap_or(0);
                            if used == 0 || {
                                let b: &Batch = &self.batches[used - 1];
                                b.branch != branch || (b.page, b.blend, b.color) != (region.page, slot.blend, qcol)
                            } {
                                if used == self.batches.len() {
                                    self.batches.push(Batch {
                                        branch,
                                        attachments: 0,
                                        page: region.page,
                                        blend: slot.blend,
                                        color: qcol,
                                        vertices: Vec::new(),
                                        indices: Vec::new(),
                                    });
                                }
                                let batch = &mut self.batches[used];
                                batch.branch = branch;
                                batch.attachments = 0;
                                batch.page = region.page;
                                batch.blend = slot.blend;
                                batch.color = qcol;
                                batch.vertices.clear();
                                batch.indices.clear();
                                used += 1;
                            }
                            let batch = &mut self.batches[used - 1];
                            let deform_name = model.deform_parents[si]
                                .get(att_name)
                                .map_or(att_name, String::as_str);
                            let deform_buf = anim
                                .and_then(|a| {
                                    a.deforms
                                        .iter()
                                        .find(|d| d.slot == si && d.attachment == deform_name)
                                })
                                .map(|d| sample_deform(&d.keys, time));
                            let clip_poly = active_clip.as_ref().map(|(p, _)| p.as_slice());
                            let before = batch.indices.len();
                            append_attachment_geometry(
                                att,
                                slot.bone,
                                &world,
                                deform_buf.as_deref(),
                                clip_poly,
                                &mut batch.vertices,
                                &mut batch.indices,
                            );
                            if !branches.is_empty() && batch.indices.len() > before {
                                batch.attachments += 1;
                            }
                        }
                    }
                    Attachment::Path { .. } => {}
                }
            }
            if active_clip
                .as_ref()
                .is_some_and(|(_, end)| *end == Some(si))
            {
                active_clip = None;
            }
        }
        &self.batches[..used]
    }
}

impl SpineAsset {
    fn update_bone_world(&self, bi: usize, locals: &[LocalBone], world: &mut [WorldBone]) {
        let b = &self.bones[bi];
        let l = locals[bi];
        let rot_x = (l.rotation + l.shear_x).to_radians();
        let rot_y = (l.rotation + 90.0 + l.shear_y).to_radians();
        let la = rot_x.cos() * l.scale_x;
        let lb = rot_y.cos() * l.scale_y;
        let lc = rot_x.sin() * l.scale_x;
        let ld = rot_y.sin() * l.scale_y;

        world[bi] = if let Some(pi) = b.parent {
            let pw = world[pi];
            let wx = pw.a * l.x + pw.b * l.y + pw.x;
            let wy = pw.c * l.x + pw.d * l.y + pw.y;
            match b.transform {
                TransformMode::Normal => WorldBone {
                    a: pw.a * la + pw.b * lc,
                    b: pw.a * lb + pw.b * ld,
                    c: pw.c * la + pw.d * lc,
                    d: pw.c * lb + pw.d * ld,
                    x: wx,
                    y: wy,
                },
                TransformMode::OnlyTranslation => WorldBone {
                    a: la,
                    b: lb,
                    c: lc,
                    d: ld,
                    x: wx,
                    y: wy,
                },
                TransformMode::NoRotationOrReflection => {
                    let squared = pw.a * pw.a + pw.c * pw.c;
                    let (pa, pb, pc, pd, prx) = if squared > 0.0001 {
                        let factor = (pw.a * pw.d - pw.b * pw.c).abs() / squared;
                        (pw.a, -pw.c * factor, pw.c, pw.a * factor, pw.c.atan2(pw.a))
                    } else {
                        (
                            0.0,
                            pw.b,
                            0.0,
                            pw.d,
                            std::f32::consts::FRAC_PI_2 - pw.d.atan2(pw.b),
                        )
                    };
                    let rx = (l.rotation + l.shear_x).to_radians() - prx;
                    let ry = (l.rotation + 90.0 + l.shear_y).to_radians() - prx;
                    let ca = rx.cos() * l.scale_x;
                    let cb = ry.cos() * l.scale_y;
                    let cc = rx.sin() * l.scale_x;
                    let cd = ry.sin() * l.scale_y;
                    WorldBone {
                        a: pa * ca + pb * cc,
                        b: pa * cb + pb * cd,
                        c: pc * ca + pd * cc,
                        d: pc * cb + pd * cd,
                        x: wx,
                        y: wy,
                    }
                }
                TransformMode::NoScale | TransformMode::NoScaleOrReflection => {
                    let cos = l.rotation.to_radians().cos();
                    let sin = l.rotation.to_radians().sin();
                    let mut za = pw.a * cos + pw.b * sin;
                    let mut zc = pw.c * cos + pw.d * sin;
                    let s = (za * za + zc * zc).sqrt();
                    if s > 0.00001 {
                        za /= s;
                        zc /= s;
                    }
                    let mut zb = -zc;
                    let mut zd = za;
                    if b.transform == TransformMode::NoScale && (pw.a * pw.d - pw.b * pw.c) < 0.0 {
                        zb = -zb;
                        zd = -zd;
                    }
                    let sx_rad = l.shear_x.to_radians();
                    let sy_rad = (90.0 + l.shear_y).to_radians();
                    let sa = sx_rad.cos() * l.scale_x;
                    let sb = sy_rad.cos() * l.scale_y;
                    let sc = sx_rad.sin() * l.scale_x;
                    let sd = sy_rad.sin() * l.scale_y;
                    WorldBone {
                        a: za * sa + zb * sc,
                        b: za * sb + zb * sd,
                        c: zc * sa + zd * sc,
                        d: zc * sb + zd * sd,
                        x: wx,
                        y: wy,
                    }
                }
            }
        } else {
            WorldBone {
                a: la,
                b: lb,
                c: lc,
                d: ld,
                x: l.x,
                y: l.y,
            }
        };
    }

    fn update_descendants(&self, root_bone: usize, locals: &[LocalBone], world: &mut [WorldBone]) {
        let mut children = self.bones[root_bone].children.clone();
        while let Some(i) = children.pop() {
            self.update_bone_world(i, locals, world);
            children.extend_from_slice(&self.bones[i].children);
        }
    }

    fn apply_ik(
        &self,
        ik: &IkConstraintData,
        mix: f32,
        bend_dir: f32,
        locals: &mut [LocalBone],
        world: &mut [WorldBone],
    ) {
        if mix <= 1e-4 {
            return;
        }
        let tx = world[ik.target].x;
        let ty = world[ik.target].y;

        if ik.bones.len() == 1 {
            let bi = ik.bones[0];
            let p_world = self.bones[bi].parent.map(|pi| world[pi]);
            let (pa, pb, pc, pd) = p_world.map_or((1.0, 0.0, 0.0, 1.0), |w| {
                (w.a, w.b, w.c, w.d)
            });
            // The target direction must follow reflections and nonuniform scale in the parent.
            let det = pa * pd - pb * pc;
            if det == 0.0 {
                return;
            }
            let dx = tx - world[bi].x;
            let dy = ty - world[bi].y;
            let local_x = (pd * dx - pb * dy) / det;
            let local_y = (pa * dy - pc * dx) / det;
            let mut diff = local_y.atan2(local_x).to_degrees() - locals[bi].shear_x - locals[bi].rotation;
            if locals[bi].scale_x < 0.0 {
                diff += 180.0;
            }
            while diff > 180.0 {
                diff -= 360.0;
            }
            while diff < -180.0 {
                diff += 360.0;
            }
            locals[bi].rotation += diff * mix;
            if (ik.compress || ik.stretch) && self.bones[bi].length > 1e-4 {
                let dist = (dx * dx + dy * dy).sqrt();
                let parent_scale = (pa * pa + pc * pc).sqrt().max(1e-4);
                let len = self.bones[bi].length * parent_scale;
                let s = dist / len;
                if (ik.compress && s < 1.0) || (ik.stretch && s > 1.0) {
                    let target_sx = locals[bi].scale_x * s;
                    locals[bi].scale_x += (target_sx - locals[bi].scale_x) * mix;
                }
            }
            self.update_bone_world(bi, locals, world);
            self.update_descendants(bi, locals, world);
            return;
        }

        // 2-bone analytic IK solver
        let b0 = ik.bones[0];
        let b1 = ik.bones[1];
        let p_world = self.bones[b0].parent.map(|pi| world[pi]);
        let (pa, pb, pc, pd, px, py) = p_world.map_or((1.0, 0.0, 0.0, 1.0, 0.0, 0.0), |w| {
            (w.a, w.b, w.c, w.d, w.x, w.y)
        });
        let det = pa * pd - pb * pc;
        if det.abs() < 1e-5 {
            return;
        }
        let idet = 1.0 / det;
        // Convert target to b0's parent local space
        let ltx = (pd * (tx - px) - pb * (ty - py)) * idet - locals[b0].x;
        let lty = (-pc * (tx - px) + pa * (ty - py)) * idet - locals[b0].y;

        let l1 = (locals[b1].x * locals[b1].x + locals[b1].y * locals[b1].y)
            .sqrt()
            .max(1e-4);
        let l2 = self.bones[b1].length.abs().max(1e-4);
        let dd = ltx * ltx + lty * lty;
        let dist = dd.sqrt().max(1e-4);

        let cos_a2 = ((dd - l1 * l1 - l2 * l2) / (2.0 * l1 * l2)).clamp(-1.0, 1.0);
        let a2 = cos_a2.acos() * bend_dir;
        let a1 = lty.atan2(ltx) - (l2 * a2.sin()).atan2(l1 + l2 * a2.cos());

        let link_angle = locals[b1].y.atan2(locals[b1].x);
        let mut d1 = (a1 - link_angle).to_degrees() - locals[b0].rotation;
        while d1 > 180.0 {
            d1 -= 360.0;
        }
        while d1 < -180.0 {
            d1 += 360.0;
        }
        let mut d2 = (a2 + link_angle).to_degrees() - locals[b1].rotation;
        while d2 > 180.0 {
            d2 -= 360.0;
        }
        while d2 < -180.0 {
            d2 += 360.0;
        }
        locals[b0].rotation += d1 * mix;
        locals[b1].rotation += d2 * mix;

        if ik.stretch && dist > l1 + l2 {
            let s = dist / (l1 + l2);
            locals[b0].scale_x += (locals[b0].scale_x * s - locals[b0].scale_x) * mix;
        }
        self.update_bone_world(b0, locals, world);
        self.update_bone_world(b1, locals, world);
        self.update_descendants(b0, locals, world);
    }

    fn apply_transform(
        &self,
        tc: &TransformConstraintData,
        mix: [f32; 6],
        locals: &mut [LocalBone],
        world: &mut [WorldBone],
    ) {
        let [rotate, tx, ty, sx, sy, shear] = mix;
        let target = world[tc.target];
        let local_target = locals[tc.target];
        let reflected = if target.a * target.d - target.b * target.c < 0.0 {
            -1.0
        } else {
            1.0
        };
        let wrap = |a: f32| (a + 180.0).rem_euclid(360.0) - 180.0;
        let difference = |target: f32, current: f32| {
            if tc.relative {
                target
            } else {
                target - current
            }
        };
        let scale = |v: f32, t: f32, m: f32| {
            if tc.relative {
                v * (1.0 + (t - 1.0) * m)
            } else {
                v + (t - v) * m
            }
        };
        for &i in &tc.bones {
            if tc.local {
                let bone = &mut locals[i];
                bone.rotation += wrap(difference(
                    local_target.rotation + tc.offset_rotation,
                    bone.rotation,
                )) * rotate;
                bone.x += difference(local_target.x + tc.offset_x, bone.x) * tx;
                bone.y += difference(local_target.y + tc.offset_y, bone.y) * ty;
                bone.scale_x = scale(bone.scale_x, local_target.scale_x + tc.offset_scale_x, sx);
                bone.scale_y = scale(bone.scale_y, local_target.scale_y + tc.offset_scale_y, sy);
                bone.shear_y += wrap(difference(
                    local_target.shear_y + tc.offset_shear_y,
                    bone.shear_y,
                )) * shear;
                self.update_bone_world(i, locals, world);
            } else {
                let bone = &mut world[i];
                let x = target.a * tc.offset_x + target.b * tc.offset_y + target.x;
                let y = target.c * tc.offset_x + target.d * tc.offset_y + target.y;
                bone.x += difference(x, bone.x) * tx;
                bone.y += difference(y, bone.y) * ty;
                // Keep both original axes (including reflection) when rotating or scaling.
                if rotate != 0.0 || sx != 0.0 || sy != 0.0 || shear != 0.0 {
                    let target_angle = target.c.atan2(target.a).to_degrees();
                    let angle = bone.c.atan2(bone.a).to_degrees();
                    let y_angle = bone.d.atan2(bone.b).to_degrees();
                    let rotation = wrap(difference(
                        target_angle + tc.offset_rotation * reflected,
                        angle,
                    )) * rotate;
                    let target_shear =
                        wrap(target.d.atan2(target.b).to_degrees() - target_angle - 90.0);
                    let shear_delta = wrap(
                        difference(target_shear, y_angle - angle - 90.0)
                            + tc.offset_shear_y * reflected,
                    ) * shear;
                    let x_scale = scale(
                        bone.a.hypot(bone.c),
                        target.a.hypot(target.c) + tc.offset_scale_x,
                        sx,
                    );
                    let y_scale = scale(
                        bone.b.hypot(bone.d),
                        target.b.hypot(target.d) + tc.offset_scale_y,
                        sy,
                    );
                    let (sin, cos) = (angle + rotation).to_radians().sin_cos();
                    bone.a = cos * x_scale;
                    bone.c = sin * x_scale;
                    let (sin, cos) = (y_angle + rotation + shear_delta).to_radians().sin_cos();
                    bone.b = cos * y_scale;
                    bone.d = sin * y_scale;
                }
            }
            self.update_descendants(i, locals, world);
        }
    }

    fn apply_path(
        &self,
        pc: &PathConstraintData,
        position: f32,
        spacing: f32,
        rotate_mix: f32,
        translate_mix: f32,
        slot_att_override: &[Option<Option<&str>>],
        anim: Option<&Animation>,
        time: f32,
        locals: &[LocalBone],
        world: &mut [WorldBone],
    ) {
        if rotate_mix <= 1e-4 && translate_mix <= 1e-4 {
            return;
        }
        let slot = &self.slots[pc.target_slot];
        let att_name = match slot_att_override[pc.target_slot] {
            Some(opt) => opt,
            None => slot.attachment.as_deref(),
        };
        let Some(att_name) = att_name else {
            return;
        };
        let Some(Attachment::Path {
            vertices,
            vertex_count,
            closed,
            lengths,
            constant_speed,
        }) = self.attachments[pc.target_slot].get(att_name)
        else {
            return;
        };
        let deform_buf = anim.and_then(|a| {
            a.deforms
                .iter()
                .find(|d| d.slot == pc.target_slot && d.attachment == att_name)
                .map(|d| sample_deform(&d.keys, time))
        });
        let pts = eval_vertex_positions(
            vertices,
            *vertex_count,
            slot.bone,
            world,
            deform_buf.as_deref(),
        );
        if pts.len() < 3 {
            return;
        }
        // Build cubic Bezier segments from Spine path vertices:
        // Spine path vertices are [in0, anchor0, out0, in1, anchor1, out1, ...]
        let anchor_count = pts.len() / 3;
        if anchor_count < 2 {
            return;
        }
        let seg_count = if *closed {
            anchor_count
        } else {
            anchor_count - 1
        };
        const SUBDIV: usize = 16;
        let mut poly_x: Vec<f32> = Vec::with_capacity(seg_count * SUBDIV + 1);
        let mut poly_y: Vec<f32> = Vec::with_capacity(seg_count * SUBDIV + 1);
        let mut poly_len: Vec<f32> = Vec::with_capacity(seg_count * SUBDIV + 1);
        let mut total_len = 0.0f32;

        for s in 0..seg_count {
            let a0 = s;
            let a1 = (s + 1) % anchor_count;
            let (p0x, p0y) = pts[a0 * 3 + 1];
            let (c0x, c0y) = pts[a0 * 3 + 2];
            let (c1x, c1y) = pts[a1 * 3];
            let (p1x, p1y) = pts[a1 * 3 + 1];
            let start_k = if s == 0 { 0 } else { 1 };
            for k in start_k..=SUBDIV {
                let t = k as f32 / SUBDIV as f32;
                let it = 1.0 - t;
                let it2 = it * it;
                let t2 = t * t;
                let x = it2 * it * p0x + 3.0 * it2 * t * c0x + 3.0 * it * t2 * c1x + t2 * t * p1x;
                let y = it2 * it * p0y + 3.0 * it2 * t * c0y + 3.0 * it * t2 * c1y + t2 * t * p1y;
                if let (Some(&lx), Some(&ly)) = (poly_x.last(), poly_y.last()) {
                    total_len += ((x - lx) * (x - lx) + (y - ly) * (y - ly)).sqrt();
                }
                poly_x.push(x);
                poly_y.push(y);
                if !constant_speed && lengths.len() >= seg_count {
                    let previous = if s == 0 { 0.0 } else { lengths[s - 1] };
                    total_len = previous + (lengths[s] - previous) * t;
                }
                poly_len.push(total_len);
            }
        }
        if total_len < 1e-4 {
            return;
        }

        let sample_path = |dist: f32| -> (f32, f32, f32) {
            let d = if *closed {
                dist.rem_euclid(total_len)
            } else {
                dist.clamp(0.0, total_len)
            };
            let idx = poly_len
                .partition_point(|&l| l < d)
                .clamp(1, poly_len.len() - 1);
            let l0 = poly_len[idx - 1];
            let l1 = poly_len[idx];
            let frac = ((d - l0) / (l1 - l0).max(1e-5)).clamp(0.0, 1.0);
            let x = poly_x[idx - 1] + (poly_x[idx] - poly_x[idx - 1]) * frac;
            let y = poly_y[idx - 1] + (poly_y[idx] - poly_y[idx - 1]) * frac;
            let angle = (poly_y[idx] - poly_y[idx - 1]).atan2(poly_x[idx] - poly_x[idx - 1]);
            (x, y, angle)
        };

        let mut cur_dist = match pc.position_mode {
            PositionMode::Percent => position * total_len,
            PositionMode::Fixed => position,
        };

        for (idx_in_chain, &bi) in pc.bones.iter().enumerate() {
            let bone_len = self.bones[bi].length.max(0.0);
            let bw_sx = (world[bi].a * world[bi].a + world[bi].c * world[bi].c)
                .sqrt()
                .max(1e-4);
            let step = match pc.spacing_mode {
                SpacingMode::Length => bone_len * bw_sx + spacing,
                SpacingMode::Fixed => spacing,
                SpacingMode::Percent => spacing * total_len,
            };
            let (px, py, tan_rad) = sample_path(cur_dist);
            let (nx, ny, _) = sample_path(cur_dist + step.max(1.0));
            let target_rad = match pc.rotate_mode {
                RotateMode::Tangent => tan_rad,
                RotateMode::Chain | RotateMode::ChainScale => (ny - py).atan2(nx - px),
            } + pc.offset_rotation.to_radians();

            let bw = &mut world[bi];
            bw.x += (px - bw.x) * translate_mix;
            bw.y += (py - bw.y) * translate_mix;

            if rotate_mix > 0.0 {
                let cur_rad = bw.c.atan2(bw.a);
                let mut diff = target_rad - cur_rad;
                while diff > std::f32::consts::PI {
                    diff -= std::f32::consts::TAU;
                }
                while diff < -std::f32::consts::PI {
                    diff += std::f32::consts::TAU;
                }
                let final_rad = cur_rad + diff * rotate_mix;
                let cos = (final_rad - cur_rad).cos();
                let sin = (final_rad - cur_rad).sin();
                let na = cos * bw.a - sin * bw.c;
                let nb = cos * bw.b - sin * bw.d;
                let nc = sin * bw.a + cos * bw.c;
                let nd = sin * bw.b + cos * bw.d;
                bw.a = na;
                bw.b = nb;
                bw.c = nc;
                bw.d = nd;
                if pc.rotate_mode == RotateMode::ChainScale && bone_len > 1e-4 {
                    let seg_dist = ((nx - px) * (nx - px) + (ny - py) * (ny - py)).sqrt();
                    let s = (seg_dist / (bone_len * bw_sx)).clamp(0.1, 4.0);
                    let final_s = 1.0 + (s - 1.0) * rotate_mix;
                    bw.a *= final_s;
                    bw.c *= final_s;
                }
            }
            if idx_in_chain + 1 == pc.bones.len() {
                self.update_descendants(bi, locals, world);
            }
            cur_dist += step;
        }
    }

    fn evaluate_skeleton(
        &self,
        anim: Option<&Animation>,
        time: f32,
        slot_att_override: &[Option<Option<&str>>],
        locals: &mut Vec<LocalBone>,
        world: &mut Vec<WorldBone>,
    ) {
        let n = self.bones.len();
        locals.clear();
        locals.extend(self.bones.iter().map(|b| LocalBone {
            x: b.x,
            y: b.y,
            rotation: b.rotation,
            scale_x: b.scale_x,
            scale_y: b.scale_y,
            shear_x: b.shear_x,
            shear_y: b.shear_y,
        }));

        if let Some(anim) = anim {
            for tl in &anim.bones {
                let b = &self.bones[tl.bone];
                let l = &mut locals[tl.bone];
                if tl.rotate.first().is_some_and(|k| k.time <= time) {
                    l.rotation = b.rotation + sample_rotate(&tl.rotate, time);
                }
                if tl.translate.first().is_some_and(|k| k.time <= time) {
                    let (tx, ty) = sample_vec2(&tl.translate, time);
                    l.x = b.x + tx;
                    l.y = b.y + ty;
                }
                if tl.scale.first().is_some_and(|k| k.time <= time) {
                    let (sx, sy) = sample_vec2(&tl.scale, time);
                    l.scale_x = b.scale_x * sx;
                    l.scale_y = b.scale_y * sy;
                }
                if tl.shear.first().is_some_and(|k| k.time <= time) {
                    let (shx, shy) = sample_vec2(&tl.shear, time);
                    l.shear_x = b.shear_x + shx;
                    l.shear_y = b.shear_y + shy;
                }
                for (axis, keys) in &tl.axes {
                    if keys.first().is_some_and(|k| k.time <= time) {
                        let v = sample_scalar(keys, time);
                        match axis {
                            0 => l.x = b.x + v,
                            1 => l.y = b.y + v,
                            2 => l.scale_x = b.scale_x * v,
                            3 => l.scale_y = b.scale_y * v,
                            4 => l.shear_x = b.shear_x + v,
                            _ => l.shear_y = b.shear_y + v,
                        }
                    }
                }
            }
        }

        world.clear();
        world.resize(
            n,
            WorldBone {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                x: 0.0,
                y: 0.0,
            },
        );
        for i in 0..n {
            self.update_bone_world(i, locals, world);
        }

        // Apply IK, Transform, and Path constraints in Spine's exact `order`
        for &cref in &self.constraint_order {
            match cref {
                ConstraintRef::Ik(ii) => {
                    let ik = &self.iks[ii];
                    let (mix, bend_dir) = anim
                        .and_then(|a| a.iks.iter().find(|t| t.ik_index == ii))
                        .map(|t| sample_ik(&t.keys, time))
                        .unwrap_or((ik.mix, ik.bend_direction));
                    self.apply_ik(ik, mix, bend_dir, locals, world);
                }
                ConstraintRef::Transform(ti) => {
                    let tc = &self.transforms[ti];
                    let mut mix = tc.mix;
                    if let Some(keys) = anim.and_then(|a| a.transforms.get(&ti)) {
                        let next = keys.partition_point(|k| k.time <= time);
                        if let Some(k) = next.checked_sub(1).and_then(|i| keys.get(i)) {
                            mix = keys.get(next).map_or(k.mix, |end| {
                                std::array::from_fn(|i| {
                                    k.curve
                                        .value(i, time, k.time, end.time, k.mix[i], end.mix[i])
                                })
                            });
                        }
                    }
                    self.apply_transform(tc, mix, locals, world);
                }
                ConstraintRef::Path(pi) => {
                    let pc = &self.paths[pi];
                    let ptl = anim.and_then(|a| a.paths.iter().find(|t| t.path_index == pi));
                    let pos = ptl
                        .filter(|t| !t.position.is_empty())
                        .map(|t| sample_scalar(&t.position, time))
                        .unwrap_or(pc.position);
                    let spc = ptl
                        .filter(|t| !t.spacing.is_empty())
                        .map(|t| sample_scalar(&t.spacing, time))
                        .unwrap_or(pc.spacing);
                    let (rmix, tmix) = ptl
                        .filter(|t| !t.mix.is_empty())
                        .map(|t| sample_vec2(&t.mix, time))
                        .unwrap_or((pc.rotate_mix, pc.translate_mix));
                    self.apply_path(
                        pc,
                        pos,
                        spc,
                        rmix,
                        tmix,
                        slot_att_override,
                        anim,
                        time,
                        locals,
                        world,
                    );
                }
            }
        }
    }
}
fn eval_vertex_positions(
    vertices: &MeshVertices,
    vertex_count: usize,
    bone_idx: usize,
    world: &[WorldBone],
    deform: Option<&[f32]>,
) -> Vec<(f32, f32)> {
    let mut out = Vec::with_capacity(vertex_count);
    match vertices {
        MeshVertices::Rigid(rv) => {
            let wb = world[bone_idx];
            for i in 0..vertex_count.min(rv.len() / 2) {
                let dx = deform.and_then(|d| d.get(i * 2).copied()).unwrap_or(0.0);
                let dy = deform
                    .and_then(|d| d.get(i * 2 + 1).copied())
                    .unwrap_or(0.0);
                let lx = rv[i * 2] + dx;
                let ly = rv[i * 2 + 1] + dy;
                let wx = wb.a * lx + wb.b * ly + wb.x;
                let wy = wb.c * lx + wb.d * ly + wb.y;
                out.push((wx, wy));
            }
        }
        MeshVertices::Weighted(wv) => {
            let mut d_idx = 0usize;
            for i in 0..vertex_count.min(wv.len()) {
                let mut wx = 0.0f32;
                let mut wy = 0.0f32;
                for &(bi, vx, vy, weight) in &wv[i] {
                    let dx = deform.and_then(|d| d.get(d_idx).copied()).unwrap_or(0.0);
                    let dy = deform
                        .and_then(|d| d.get(d_idx + 1).copied())
                        .unwrap_or(0.0);
                    d_idx += 2;
                    let wb = world[bi];
                    wx += (wb.a * (vx + dx) + wb.b * (vy + dy) + wb.x) * weight;
                    wy += (wb.c * (vx + dx) + wb.d * (vy + dy) + wb.y) * weight;
                }
                out.push((wx, wy));
            }
        }
    }
    out
}

/// Spine clipping attachments can be concave. Split them once per pose before clipping
/// triangles, keeping convex masks intact to avoid generating internal edges.
fn clip_pieces(poly: Vec<(f32, f32)>) -> Vec<Vec<(f32, f32)>> {
    type Point = (f32, f32);
    fn cross(a: Point, b: Point, c: Point) -> f32 {
        (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
    }
    let n = poly.len();
    let area: f32 = (0..n)
        .map(|i| {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            a.0 * b.1 - a.1 * b.0
        })
        .sum();
    if n < 3 || area.abs() < f32::EPSILON {
        return Vec::new();
    }
    let sign = area.signum();
    if (0..n).all(|i| cross(poly[i], poly[(i + 1) % n], poly[(i + 2) % n]) * sign >= 0.0) {
        return vec![poly];
    }
    let mut indices: Vec<_> = (0..n).collect();
    let mut pieces = Vec::new();
    while indices.len() > 3 {
        let n = indices.len();
        let ear = (0..n).find(|&i| {
            let [a, b, c] = [indices[(i + n - 1) % n], indices[i], indices[(i + 1) % n]];
            cross(poly[a], poly[b], poly[c]) * sign > 0.0
                && !indices.iter().any(|&j| {
                    ![a, b, c].contains(&j)
                        && [(a, b), (b, c), (c, a)]
                            .iter()
                            .all(|&(x, y)| cross(poly[x], poly[y], poly[j]) * sign >= 0.0)
                })
        });
        let Some(i) = ear else { return Vec::new() };
        pieces.push(vec![
            poly[indices[(i + n - 1) % n]],
            poly[indices[i]],
            poly[indices[(i + 1) % n]],
        ]);
        indices.remove(i);
    }
    pieces.push(indices.into_iter().map(|i| poly[i]).collect());
    pieces
}

/// Clips a triangle `[v0, v1, v2]` (each `[x, y, u, v]`) against a 2D polygon using
/// Sutherland-Hodgman (auto-detecting CW/CCW winding), emitting clipped fan triangles.
fn clip_triangle_to_polygon(
    tri: [[f32; 4]; 3],
    poly: &[(f32, f32)],
    out_verts: &mut Vec<[f32; 4]>,
    out_indices: &mut Vec<u32>,
) {
    if poly.len() < 3 {
        return;
    }
    let area: f32 = (0..poly.len())
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            a.0 * b.1 - a.1 * b.0
        })
        .sum();
    let sign = area.signum();

    let mut subject: Vec<[f32; 4]> = tri.to_vec();
    let mut next: Vec<[f32; 4]> = Vec::with_capacity(8);

    for i in 0..poly.len() {
        if subject.is_empty() {
            return;
        }
        let (ax, ay) = poly[i];
        let (bx, by) = poly[(i + 1) % poly.len()];
        let ex = bx - ax;
        let ey = by - ay;
        let inside = |p: [f32; 4]| -> bool { ((p[0] - ax) * ey - (p[1] - ay) * ex) * sign <= 0.0 };

        next.clear();
        let mut s = *subject.last().unwrap();
        let mut s_in = inside(s);
        for &e in &subject {
            let e_in = inside(e);
            if e_in {
                if !s_in {
                    let ds = (s[0] - ax) * ey - (s[1] - ay) * ex;
                    let de = (e[0] - ax) * ey - (e[1] - ay) * ex;
                    let t = (ds / (ds - de)).clamp(0.0, 1.0);
                    next.push([
                        s[0] + (e[0] - s[0]) * t,
                        s[1] + (e[1] - s[1]) * t,
                        s[2] + (e[2] - s[2]) * t,
                        s[3] + (e[3] - s[3]) * t,
                    ]);
                }
                next.push(e);
            } else if s_in {
                let ds = (s[0] - ax) * ey - (s[1] - ay) * ex;
                let de = (e[0] - ax) * ey - (e[1] - ay) * ex;
                let t = (ds / (ds - de)).clamp(0.0, 1.0);
                next.push([
                    s[0] + (e[0] - s[0]) * t,
                    s[1] + (e[1] - s[1]) * t,
                    s[2] + (e[2] - s[2]) * t,
                    s[3] + (e[3] - s[3]) * t,
                ]);
            }
            s = e;
            s_in = e_in;
        }
        std::mem::swap(&mut subject, &mut next);
    }

    if subject.len() < 3 {
        return;
    }
    let base = out_verts.len() as u32;
    out_verts.extend_from_slice(&subject);
    for i in 1..(subject.len() as u32 - 1) {
        out_indices.extend_from_slice(&[base, base + i, base + i + 1]);
    }
}

fn append_attachment_geometry(
    att: &Attachment,
    bone_idx: usize,
    world: &[WorldBone],
    deform: Option<&[f32]>,
    clip_poly: Option<&[Vec<(f32, f32)>]>,
    out_verts: &mut Vec<[f32; 4]>,
    out_indices: &mut Vec<u32>,
) {
    let mut local_v: Vec<[f32; 4]> = Vec::new();
    let mut local_i: Vec<u32> = Vec::new();
    let (v_target, i_target, base_v) = if clip_poly.is_some() {
        (&mut local_v, &mut local_i, 0u32)
    } else {
        let bv = out_verts.len() as u32;
        (&mut *out_verts, &mut *out_indices, bv)
    };

    match att {
        Attachment::Region {
            region,
            x,
            y,
            rotation,
            scale_x,
            scale_y,
            width,
            height,
            ..
        } => {
            let wb = world[bone_idx];
            let sx = width / region.orig_w * scale_x;
            let sy = height / region.orig_h * scale_y;
            let local_x = -width * 0.5 * scale_x + region.offset_x * sx;
            let local_y = -height * 0.5 * scale_y + region.offset_y * sy;
            let local_x2 = local_x + region.width * sx;
            let local_y2 = local_y + region.height * sy;
            let rad = rotation.to_radians();
            let cos = rad.cos();
            let sin = rad.sin();
            let corners = [
                (local_x, local_y),
                (local_x, local_y2),
                (local_x2, local_y2),
                (local_x2, local_y),
            ];
            let uvs = [
                region.uv(0.0, 1.0),
                region.uv(0.0, 0.0),
                region.uv(1.0, 0.0),
                region.uv(1.0, 1.0),
            ];
            for i in 0..4 {
                let (cx, cy) = corners[i];
                let rx = cx * cos - cy * sin + x;
                let ry = cx * sin + cy * cos + y;
                let wx = wb.a * rx + wb.b * ry + wb.x;
                let wy = wb.c * rx + wb.d * ry + wb.y;
                v_target.push([wx, -wy, uvs[i].0, uvs[i].1]);
            }
            i_target.extend_from_slice(&[
                base_v,
                base_v + 1,
                base_v + 2,
                base_v,
                base_v + 2,
                base_v + 3,
            ]);
        }
        Attachment::Mesh {
            region,
            uvs,
            triangles,
            vertices,
            ..
        } => {
            let vcount = uvs.len() / 2;
            let map_uv = |u: f32, v: f32| {
                region.uv(
                    (u * region.orig_w - region.offset_x) / region.width,
                    (v * region.orig_h - (region.orig_h - region.offset_y - region.height))
                        / region.height,
                )
            };
            let pts = eval_vertex_positions(vertices, vcount, bone_idx, world, deform);
            for (i, &(wx, wy)) in pts.iter().enumerate() {
                let (au, av) = map_uv(uvs[i * 2], uvs[i * 2 + 1]);
                v_target.push([wx, -wy, au, av]);
            }
            for &tri in triangles {
                if (tri as usize) < pts.len() {
                    i_target.push(base_v + tri);
                }
            }
        }
        Attachment::Path { .. } | Attachment::Clipping { .. } => return,
    }

    if let Some(pieces) = clip_poly {
        for tri in local_i.chunks_exact(3) {
            let v0 = local_v[tri[0] as usize];
            let v1 = local_v[tri[1] as usize];
            let v2 = local_v[tri[2] as usize];
            for poly in pieces {
                clip_triangle_to_polygon([v0, v1, v2], poly, out_verts, out_indices);
            }
        }
    }
}

fn sample_rotate(keys: &[RotateKey], time: f32) -> f32 {
    if keys.len() == 1 || time <= keys[0].time {
        return keys[0].angle;
    }
    let last = keys.len() - 1;
    if time >= keys[last].time {
        return keys[last].angle;
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[idx + 1];
    let diff = (k1.angle - k0.angle + 180.0).rem_euclid(360.0) - 180.0;
    let end = if matches!(k0.curve, Curve::Absolute(_)) {
        k1.angle
    } else {
        k0.angle + diff
    };
    k0.curve.value(0, time, k0.time, k1.time, k0.angle, end)
}

fn sample_scalar(keys: &[ScalarKey], time: f32) -> f32 {
    if keys.len() == 1 || time <= keys[0].time {
        return keys[0].value;
    }
    let last = keys.len() - 1;
    if time >= keys[last].time {
        return keys[last].value;
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[idx + 1];
    k0.curve
        .value(0, time, k0.time, k1.time, k0.value, k1.value)
}

fn sample_vec2(keys: &[Vec2Key], time: f32) -> (f32, f32) {
    if keys.len() == 1 || time <= keys[0].time {
        return (keys[0].x, keys[0].y);
    }
    let last = keys.len() - 1;
    if time >= keys[last].time {
        return (keys[last].x, keys[last].y);
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[idx + 1];
    (
        k0.curve.value(0, time, k0.time, k1.time, k0.x, k1.x),
        k0.curve.value(1, time, k0.time, k1.time, k0.y, k1.y),
    )
}

fn sample_ik(keys: &[(f32, f32, f32, Curve)], time: f32) -> (f32, f32) {
    if keys.len() == 1 || time <= keys[0].0 {
        return (keys[0].1, keys[0].2);
    }
    let last = keys.len() - 1;
    if time >= keys[last].0 {
        return (keys[last].1, keys[last].2);
    }
    let idx = keys.partition_point(|k| k.0 <= time).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[idx + 1];
    (k0.3.value(0, time, k0.0, k1.0, k0.1, k1.1), k0.2)
}

fn sample_attachment(keys: &[SlotAttachKey], time: f32) -> Option<&str> {
    if time < keys[0].time {
        return None;
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    keys[idx].name.as_deref()
}

fn sample_color(keys: &[SlotColorKey], time: f32) -> [f32; 4] {
    if keys.len() == 1 || time <= keys[0].time {
        return keys[0].color;
    }
    let last = keys.len() - 1;
    if time >= keys[last].time {
        return keys[last].color;
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[idx + 1];
    std::array::from_fn(|i| {
        k0.curve
            .value(i, time, k0.time, k1.time, k0.color[i], k1.color[i])
    })
}

fn sample_draw_order(keys: &[DrawOrderKey], time: f32) -> &[usize] {
    if keys.len() == 1 || time <= keys[0].time {
        return &keys[0].order;
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    &keys[idx].order
}

fn sample_deform(keys: &[DeformKey], time: f32) -> Vec<f32> {
    if keys.is_empty() || time < keys[0].time {
        return Vec::new();
    }
    if keys.len() == 1 || time <= keys[0].time {
        let k = &keys[0];
        let mut out = vec![0.0f32; k.offset + k.vertices.len()];
        out[k.offset..].copy_from_slice(&k.vertices);
        return out;
    }
    let last = keys.len() - 1;
    if time >= keys[last].time {
        let k = &keys[last];
        let mut out = vec![0.0f32; k.offset + k.vertices.len()];
        out[k.offset..].copy_from_slice(&k.vertices);
        return out;
    }
    let idx = keys.partition_point(|k| k.time <= time).saturating_sub(1);
    let k0 = &keys[idx];
    let k1 = &keys[idx + 1];
    let t = k0.curve.value(0, time, k0.time, k1.time, 0.0, 1.0);
    let len = (k0.offset + k0.vertices.len()).max(k1.offset + k1.vertices.len());
    let mut out = vec![0.0f32; len];
    for (i, val) in out.iter_mut().enumerate() {
        let v0 = if i >= k0.offset && i < k0.offset + k0.vertices.len() {
            k0.vertices[i - k0.offset]
        } else {
            0.0
        };
        let v1 = if i >= k1.offset && i < k1.offset + k1.vertices.len() {
            k1.vertices[i - k1.offset]
        } else {
            0.0
        };
        *val = v0 + (v1 - v0) * t;
    }
    out
}
