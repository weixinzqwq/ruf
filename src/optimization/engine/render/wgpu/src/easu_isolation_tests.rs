use crate::{aoqi::BitmapUpscale, backend::WgpuRenderBackend, target::TextureTarget, utils::capture_image};
use ruffle_render::{
    backend::{BitmapCacheEntry, RenderBackend},
    bitmap::{Bitmap, BitmapFormat, BitmapHandle, PixelRegion, PixelSnapping},
    commands::{CommandHandler, CommandList, TexturedMesh},
    matrix::Matrix,
    transform::Transform,
};
use swf::{BlendMode, Color};
use std::num::NonZeroU32;

fn dx12(size: u32) -> WgpuRenderBackend<TextureTarget> {
    WgpuRenderBackend::for_offscreen(
        (size, size), wgpu::Backends::DX12, wgpu::PowerPreference::HighPerformance,
    ).expect("DX12 offscreen renderer")
}

fn bitmap_commands(bitmap: &BitmapHandle, region: PixelRegion, scale: f32) -> CommandList {
    let mut commands = CommandList::new();
    commands.render_bitmap(
        bitmap.clone(), Transform { matrix: Matrix::scale(scale, scale), ..Default::default() },
        true, PixelSnapping::Never, region,
    );
    commands
}

fn draw(renderer: &mut WgpuRenderBackend<TextureTarget>, mode: BitmapUpscale, commands: &CommandList) -> Vec<u8> {
    renderer.set_bitmap_upscale(mode);
    renderer.submit_frame(Color::TRANSPARENT, commands.clone(), vec![]);
    let target = renderer.target();
    let (buffer, dimensions) = target.buffer.as_ref().expect("frame readback").buffer.inner();
    // capture_frame() unpremultiplies, so compare the actual RGBA8 render target instead.
    capture_image(renderer.device(), buffer, dimensions, None, |bytes, pitch| {
        bytes.chunks_exact(pitch as usize)
            .flat_map(|row| &row[..dimensions.unpadded_bytes_per_row]).copied().collect()
    })
}

#[test]
fn spine_textured_mesh_skips_easu_and_avoids_atlas_bleed_on_dx12() {
    let mut renderer = dx12(16);
    // The full atlas exceeds the integer-small-bitmap threshold even though the island is small.
    let pixels: Vec<u8> = (0..128).flat_map(|y| (0..128).flat_map(move |x| {
        if (60..68).contains(&x) && (60..68).contains(&y) { [0, 255, 0, 255] }
        else if (59..69).contains(&x) && (59..69).contains(&y) { [0; 4] }
        else { [255, 0, 0, 255] }
    })).collect();
    let atlas = renderer.register_bitmap_mipmapped(Bitmap::new(128, 128, BitmapFormat::Rgba, pixels), 4)
        .expect("Spine atlas");
    let (lo, hi) = (60.0 / 128.0, 68.0 / 128.0);
    let mut mesh = CommandList::new();
    mesh.render_textured_mesh(TexturedMesh {
        bitmap: atlas.clone(),
        vertices: vec![[0.0, 0.0, lo, lo], [16.0, 0.0, hi, lo], [16.0, 16.0, hi, hi], [0.0, 16.0, lo, hi]],
        indices: vec![0, 1, 2, 0, 2, 3], bounds: [0.0, 0.0, 16.0, 16.0],
        transform: Transform::default(), blend_mode: BlendMode::Normal,
    });
    let reference = draw(&mut renderer, BitmapUpscale::Off, &mesh);
    let frame = draw(&mut renderer, BitmapUpscale::Easu, &mesh);
    assert_eq!(frame, reference);
    assert!(frame.chunks_exact(4).all(|p| p[0] == 0 && p[1] > 0 && p[2] == 0));
    let bitmap = bitmap_commands(&atlas, PixelRegion::for_region(60, 60, 8, 8), 2.0);
    assert_ne!(draw(&mut renderer, BitmapUpscale::Easu, &bitmap), frame, "same region on the Flash pipeline");
}

#[test]
fn bitmap_upscale_easu_differs_from_off_and_updates_live_on_dx12() {
    let mut renderer = dx12(40);
    let pixels: Vec<u8> = (0..16).flat_map(|y| (0..16).flat_map(move |x| {
        if x >= y { [160, 160, 160, 160] } else { [12, 12, 12, 48] }
    })).collect();
    let bitmap = renderer.register_bitmap(Bitmap::new(16, 16, BitmapFormat::Rgba, pixels)).expect("diagonal");
    let commands = bitmap_commands(&bitmap, PixelRegion::for_whole_size(16, 16), 2.5);
    let off = draw(&mut renderer, BitmapUpscale::Off, &commands);
    let easu = draw(&mut renderer, BitmapUpscale::Easu, &commands);
    assert_ne!(easu, off);
    for pixel in easu.chunks_exact(4) {
        assert!((48..=160).contains(&pixel[3]));
        assert!(pixel[..3].iter().all(|&c| (12..=pixel[3]).contains(&c)));
    }
    assert_eq!(draw(&mut renderer, BitmapUpscale::Off, &commands), off);
}

#[test]
fn small_integer_bitmap_preserves_exact_texels_in_pixel_art_and_easu_on_dx12() {
    let mut renderer = dx12(32);
    let texel = |x: usize, y: usize| if (x + y) % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] };
    let pixels: Vec<u8> = (0..256).flat_map(|i| texel(i % 16, i / 16)).collect();
    let bitmap = renderer.register_bitmap(Bitmap::new(16, 16, BitmapFormat::Rgba, pixels)).expect("checkerboard");
    let commands = bitmap_commands(&bitmap, PixelRegion::for_whole_size(16, 16), 2.0);
    for mode in [BitmapUpscale::PixelArt, BitmapUpscale::Easu] {
        for (i, pixel) in draw(&mut renderer, mode, &commands).chunks_exact(4).enumerate() {
            assert_eq!(pixel, texel(i % 32 / 2, i / 32 / 2), "{mode:?} at {i}");
        }
    }
}

#[test]
fn cached_bitmap_is_regenerated_after_live_upscale_change_on_dx12() {
    let mut renderer = dx12(40);
    renderer.set_bitmap_upscale(BitmapUpscale::Off);
    let pixels: Vec<u8> = (0..256).flat_map(|i| {
        if i % 16 >= i / 16 { [255; 4] } else { [0, 0, 0, 255] }
    }).collect();
    let bitmap = renderer.register_bitmap(Bitmap::new(16, 16, BitmapFormat::Rgba, pixels))
        .expect("source diagonal");
    let content = bitmap_commands(&bitmap, PixelRegion::for_whole_size(16, 16), 2.5);
    let size = NonZeroU32::new(40).expect("positive cache size");
    let cache_region = PixelRegion::for_whole_size(40, 40);
    let render_cache = |renderer: &mut WgpuRenderBackend<TextureTarget>| {
        let cache = renderer.create_bitmap_cache_texture(size, size).expect("display cache");
        let handle = cache.get().expect("new cache texture");
        let stage = bitmap_commands(&handle, cache_region, 1.0);
        renderer.submit_frame(Color::TRANSPARENT, stage.clone(), vec![BitmapCacheEntry {
            handle, commands: content.clone(), clear: Color::TRANSPARENT, filters: vec![],
        }]);
        (cache, stage, renderer.capture_frame().expect("cached frame"))
    };
    let (old, queued_stage, off) = render_cache(&mut renderer);
    renderer.set_bitmap_upscale(BitmapUpscale::Off);
    assert!(old.is_valid(), "reapplying the current mode must keep the cache");
    renderer.set_bitmap_upscale(BitmapUpscale::Easu);
    assert!(!old.is_valid() && old.get().is_none());
    assert_eq!(renderer.resource_stats().expect("cache metrics").cache_reserved_bytes, 0);

    // Already-built draw commands retain the old allocation until their owners release it.
    renderer.submit_frame(Color::TRANSPARENT, queued_stage, vec![]);
    assert_eq!(renderer.capture_frame().expect("old texture still drawable"), off);
    let (_new, _, rebuilt) = render_cache(&mut renderer);
    renderer.submit_frame(Color::TRANSPARENT, content, vec![]);
    assert_eq!(rebuilt, renderer.capture_frame().expect("uncached EASU reference"));
    assert_ne!(rebuilt, off);
}

#[test]
fn overlapping_spine_screen_slots_composite_to_three_quarter_gray_on_dx12() {
    let mut renderer = dx12(8);
    let bitmap = renderer.register_bitmap(Bitmap::new(1, 1, BitmapFormat::Rgba, vec![128, 128, 128, 255]))
        .expect("opaque gray slot");
    let slot = TexturedMesh {
        bitmap, vertices: vec![[0., 0., 0., 0.], [8., 0., 1., 0.], [8., 8., 1., 1.], [0., 8., 0., 1.]],
        indices: vec![0, 1, 2, 0, 2, 3], bounds: [0., 0., 8., 8.],
        transform: Transform::default(), blend_mode: BlendMode::Screen,
    };
    let mut scene = CommandList::new();
    scene.render_textured_mesh(slot.clone());
    scene.render_textured_mesh(slot);
    for p in draw(&mut renderer, BitmapUpscale::Easu, &scene).chunks_exact(4) {
        assert!(p[..3].iter().all(|c| c.abs_diff(192) <= 1) && p[3] == 255, "{p:?}");
    }
}

#[test]
fn stage3d_preserves_super_alpha_rgb_with_and_without_stencil_on_dx12() {
    let mut renderer = dx12(1);
    let bitmap = renderer.register_bitmap(Bitmap::new(1, 1, BitmapFormat::Rgba, vec![204, 0, 0, 64]))
        .expect("Stage3D texel with RGB above alpha");
    let mut stage = CommandList::new();
    stage.draw_rect(Color::BLACK, Matrix::IDENTITY);
    stage.render_stage3d(bitmap, Transform::default());
    let plain = draw(&mut renderer, BitmapUpscale::Easu, &stage);
    assert_eq!(plain, [204, 0, 0, 255]);
    // A mask elsewhere in the same chunk selects the dummy-stencil opaque pipeline.
    stage.push_mask();
    stage.activate_mask();
    stage.deactivate_mask();
    stage.pop_mask();
    assert_eq!(draw(&mut renderer, BitmapUpscale::Easu, &stage), plain);
}
