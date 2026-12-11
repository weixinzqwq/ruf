// Vertex shader bindings

struct VertexOutput {
    @location(0) tex_coord: vec2<f32>,
    @builtin(position) position: vec4<f32>,
};

/// Converts a color from sRGB to linear color space.
fn srgb_to_linear(srgb: vec4<f32>) -> vec4<f32> {
    var rgb: vec3<f32> = srgb.rgb;
    if (srgb.a > 0.0) {
        rgb = rgb / srgb.a;
    }
    let a = rgb / 12.92;
    let b = pow((rgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    let c = step(vec3<f32>(0.04045), rgb);
    return vec4<f32>(mix(a, b, c) * srgb.a, srgb.a);
}

@vertex
fn vs_main(
    @location(0) a_pos: vec2<f32>,
    @location(1) a_tex_coord: vec2<f32>,
) -> VertexOutput {
    var out: VertexOutput;
    out.tex_coord = a_tex_coord;
    out.position = vec4<f32>(a_pos, 0.0, 1.0);
    return out;
}

// Fragment shader bindings

@group(0) @binding(0) var r_tex_color: texture_2d<f32>;
@group(0) @binding(1) var r_tex_sampler: sampler;

struct BlitParams {
    rcas_sharpness: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};
@group(0) @binding(2) var<uniform> r_params: BlitParams;

// Adapted from AMD FidelityFX FSR 1 FsrRcasF.
// Copyright (c) 2021 Advanced Micro Devices, Inc. All rights reserved.
// SPDX-License-Identifier: MIT (permission and warranty notice in ../../../LICENSE.md).
fn rcas_sample(uv: vec2<f32>, sharpness: f32) -> vec4<f32> {
    if (sharpness <= 0.001) {
        return textureSample(r_tex_color, r_tex_sampler, uv);
    }
    let e = textureSampleLevel(r_tex_color, r_tex_sampler, uv, 0.0);
    if (e.a <= 0.0) {
        return e;
    }
    let inv = 1.0 / vec2<f32>(textureDimensions(r_tex_color));
    let north = textureSampleLevel(r_tex_color, r_tex_sampler, uv - vec2<f32>(0.0, inv.y), 0.0);
    let west = textureSampleLevel(r_tex_color, r_tex_sampler, uv - vec2<f32>(inv.x, 0.0), 0.0);
    let east = textureSampleLevel(r_tex_color, r_tex_sampler, uv + vec2<f32>(inv.x, 0.0), 0.0);
    let south = textureSampleLevel(r_tex_color, r_tex_sampler, uv + vec2<f32>(0.0, inv.y), 0.0);
    let coverage = vec4<f32>(north.a, west.a, east.a, south.a);
    if (any(abs(coverage - e.a) > vec4<f32>(0.002)) || any(coverage <= vec4<f32>(0.0))) {
        return e;
    }
    let center = e.rgb / e.a;
    let b = north.rgb / north.a;
    let d = west.rgb / west.a;
    let f = east.rgb / east.a;
    let h = south.rgb / south.a;
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    let mn = min(mn4, center);
    let mx = max(mx4, center);
    let hit_min = mn / max(4.0 * mx4, vec3<f32>(1e-5));
    let hit_max = (1.0 - mx) / min(4.0 * mn4 - 4.0, vec3<f32>(-1e-5));
    // A constant channel is invariant under RCAS and cannot constrain its neighbors.
    let limit = select(max(-hit_min, hit_max), vec3<f32>(-0.1875), mx - mn <= vec3<f32>(1e-5));
    let lobe = clamp(max(limit.r, max(limit.g, limit.b)), -0.1875, 0.0) * sharpness;
    let rgb = (center + lobe * (b + d + f + h)) / (1.0 + 4.0 * lobe);
    return vec4<f32>(saturate(rgb) * e.a, e.a);
}

@fragment
fn fs_main_linear_framebuffer(in: VertexOutput) -> @location(0) vec4<f32> {
    return rcas_sample(in.tex_coord, r_params.rcas_sharpness);
}

@fragment
fn fs_main_srgb_framebuffer(in: VertexOutput) -> @location(0) vec4<f32> {
    // MovieView holds sRGB-encoded colors in an unorm texture. Sharpen before conversion.
    let tex = rcas_sample(in.tex_coord, r_params.rcas_sharpness);
    return srgb_to_linear(tex);
}
