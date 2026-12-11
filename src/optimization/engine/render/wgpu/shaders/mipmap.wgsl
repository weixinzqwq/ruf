@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var linear_sampler: sampler;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let src = textureDimensions(source);
    let dst = max(src / 2u, vec2<u32>(1u));
    if all(max(src, vec2<u32>(2u)) == dst * 2u) {
        // A centered linear fetch is the exact box average for 2:1 and 1:1 axes.
        return textureSampleLevel(source, linear_sampler, position.xy / vec2<f32>(dst), 0.0);
    }

    // Integer coordinates in units of 1/dst of a source texel avoid gaps at odd edges.
    let lo = vec2<u32>(position.xy) * src;
    let hi = lo + src;
    let first = lo / dst;
    let end = (hi + dst - 1u) / dst;
    var sum = vec4<f32>(0.0);
    for (var y = first.y; y < end.y; y++) {
        for (var x = first.x; x < end.x; x++) {
            let start = vec2<u32>(x, y) * dst;
            let overlap = min(hi, start + dst) - max(lo, start);
            let weight = vec2<f32>(overlap) / vec2<f32>(src);
            sum += textureLoad(source, vec2<i32>(i32(x), i32(y)), 0) * (weight.x * weight.y);
        }
    }
    return sum;
}
