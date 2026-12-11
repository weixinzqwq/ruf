use crate::{as_texture, backend::WgpuRenderBackend, target::TextureTarget};
use ruffle_render::{
    backend::RenderBackend,
    bitmap::{Bitmap, BitmapFormat, BitmapHandle, PixelRegion},
    commands::{Command, CommandList, TexturedMesh},
    transform::Transform,
};
use swf::{BlendMode, Color};

fn dx12(size: (u32, u32)) -> WgpuRenderBackend<TextureTarget> {
    WgpuRenderBackend::for_offscreen(size, wgpu::Backends::DX12, wgpu::PowerPreference::HighPerformance)
        .expect("DX12 offscreen renderer")
}

fn draw(renderer: &mut WgpuRenderBackend<TextureTarget>, bitmap: BitmapHandle, size: (u32, u32), uv_shift: f32) -> image::RgbaImage {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let lo = uv_shift;
    let hi = lo + 1.0;
    let mut commands = CommandList::new();
    commands.commands.push(Command::RenderTexturedMesh(TexturedMesh {
        bitmap,
        vertices: vec![[0.0, 0.0, lo, lo], [w, 0.0, hi, lo], [w, h, hi, hi], [0.0, h, lo, hi]],
        indices: vec![0, 1, 2, 0, 2, 3],
        bounds: [0.0, 0.0, w, h],
        transform: Transform::default(),
        blend_mode: BlendMode::Normal,
    }));
    renderer.submit_frame(Color::TRANSPARENT, commands, vec![]);
    renderer.capture_frame().expect("DX12 readback")
}

#[test]
fn checkerboard_minification_samples_the_generated_mips_on_dx12() {
    let mut renderer = dx12((16, 16));
    // The shifted sample centers hit white cells at LOD 0. Each 4x4 footprint is half black.
    let pixels: Vec<_> = (0..64 * 64).flat_map(|i| {
        let c = if ((i % 64) / 2 + (i / 64) / 2) % 2 == 0 { 255 } else { 0 };
        [c, c, c, 255]
    }).collect();
    let single = renderer.register_bitmap_mipmapped(Bitmap::new(64, 64, BitmapFormat::Rgba, pixels.clone()), 1).expect("single-level upload");
    assert_eq!(as_texture(&single).texture.mip_level_count(), 1);
    let control = draw(&mut renderer, single, (16, 16), 1.0 / 64.0);
    assert!(control.get_pixel(8, 8)[0] > 240);

    let before = renderer.resource_stats().expect("WGPU resource counters").uploaded_bitmap.created_estimated_bytes;
    let bitmap = renderer.register_bitmap_mipmapped(Bitmap::new(64, 64, BitmapFormat::Rgba, pixels), 4).expect("mipmapped upload");
    assert_eq!(as_texture(&bitmap).texture.mip_level_count(), 4);
    assert_eq!(renderer.resource_stats().expect("WGPU resource counters").uploaded_bitmap.created_estimated_bytes - before, 21760);
    let frame = draw(&mut renderer, bitmap, (16, 16), 1.0 / 64.0);
    for pixel in frame.pixels() {
        assert!(pixel.0[..3].iter().all(|c| c.abs_diff(128) <= 2), "{pixel:?}");
        assert_eq!(pixel[3], 255);
    }
}

#[test]
fn npot_premultiplied_edges_keep_their_color_on_dx12() {
    let mut renderer = dx12((25, 13));
    let pixels = (0..53).flat_map(|y| (0..101).flat_map(move |x| {
        if (10..71).contains(&x) && (6..31).contains(&y) { [255; 4] } else { [0; 4] }
    })).collect::<Vec<_>>();
    let bitmap = renderer.register_bitmap_mipmapped(Bitmap::new(101, 53, BitmapFormat::Rgba, pixels), 4).expect("mipmapped upload");
    assert_eq!(as_texture(&bitmap).texture.mip_level_count(), 4);
    let frame = draw(&mut renderer, bitmap, (25, 13), 0.0);
    assert_eq!(frame.get_pixel(7, 4).0, [255; 4]);
    assert_eq!(frame.get_pixel(7, 11).0, [0; 4]);
    let mut edge_pixels = 0;
    for pixel in frame.pixels().filter(|p| (8..248).contains(&p[3])) {
        // capture_frame returns straight RGBA. Coverage may fade, white should stay white.
        assert!(pixel.0[..3].iter().all(|&c| c >= 252), "{pixel:?}");
        edge_pixels += 1;
    }
    assert!(edge_pixels > 0);
}

fn read_mip(renderer: &WgpuRenderBackend<TextureTarget>, handle: &BitmapHandle, level: u32) -> image::RgbaImage {
    use crate::utils::{BufferDimensions, buffer_to_image};

    let texture = &as_texture(handle).texture;
    let size = wgpu::Extent3d {
        width: (texture.width() >> level).max(1),
        height: (texture.height() >> level).max(1),
        depth_or_array_layers: 1,
    };
    let dimensions = BufferDimensions::new(size.width as usize, size.height as usize, texture.format());
    let device = renderer.device();
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Spine mip readback"),
        size: dimensions.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { mip_level: level, ..texture.as_image_copy() },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(dimensions.padded_bytes_per_row), ..Default::default()
            },
        },
        size,
    );
    let index = renderer.descriptors().queue.submit([encoder.finish()]);
    buffer_to_image(device, &buffer, &dimensions, Some(index), size)
}

#[test]
fn thin_atlases_match_the_backend_budget_after_clamping_on_dx12() {
    use crate::backend::{create_wgpu_instance, request_adapter_and_device};
    use crate::descriptors::Descriptors;
    use std::sync::Arc;

    let backends = wgpu::Backends::DX12;
    let instance = create_wgpu_instance(backends, Default::default(), None);
    let (adapter, device, queue) = futures::executor::block_on(request_adapter_and_device(
        backends, &instance, None, wgpu::PowerPreference::HighPerformance,
    )).expect("DX12 device");
    let mut descriptors = Descriptors::new(instance, adapter, device, queue);
    descriptors.limits.max_texture_dimension_2d = 4096;
    let target = TextureTarget::new(&descriptors.device, (1, 1)).expect("readback target");
    let mut renderer = WgpuRenderBackend::new(Arc::new(descriptors), target).expect("DX12 renderer");
    for (w, h, levels, bytes) in [
        (1, 1, 16, 4), (4, 2, 1, 32), (4, 2, 16, 44), (64, 64, 4, 21760),
        (101, 53, 4, 4 * (101 * 53 + 50 * 26 + 25 * 13 + 12 * 6)),
    ] {
        assert_eq!(renderer.mipmapped_bitmap_bytes(w, h, levels), bytes);
    }
    for (w, h, expected) in [(8192, 1, (4096, 1)), (1, 8192, (1, 4096))] {
        let bytes = renderer.mipmapped_bitmap_bytes(w, h, 4);
        assert_eq!(bytes, 4 * (4096 + 2048 + 1024 + 512));
        let before = renderer.resource_stats().expect("resource counters").uploaded_bitmap.created_estimated_bytes;
        let bitmap = Bitmap::new(w, h, BitmapFormat::Rgba, vec![255; (w * h * 4) as usize]);
        let handle = renderer.register_bitmap_mipmapped(bitmap, 4).expect("thin atlas upload");
        let texture = &as_texture(&handle).texture;
        assert_eq!((texture.width(), texture.height()), expected);
        assert_eq!(texture.mip_level_count(), 4);
        let after = renderer.resource_stats().expect("resource counters").uploaded_bitmap.created_estimated_bytes;
        assert_eq!(after - before, bytes);
        assert!(read_mip(&renderer, &handle, 3).pixels().all(|p| p.0 == [255; 4]));
    }
}

#[test]
fn mipmapped_updates_refresh_minified_pixels_on_dx12() {
    let mut renderer = dx12((16, 16));
    let solid = |rgba: [u8; 4]| Bitmap::new(64, 64, BitmapFormat::Rgba, rgba.repeat(64 * 64));
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let handle = renderer.register_bitmap_mipmapped(solid(red), 4).expect("red atlas");
    assert!(draw(&mut renderer, handle.clone(), (16,16), 0.0).pixels().all(|p| p.0 == red));
    renderer.update_texture(&handle, solid(blue), PixelRegion::for_whole_size(64, 64)).expect("update atlas");
    assert!(draw(&mut renderer, handle, (16,16), 0.0).pixels().all(|p| p.0 == blue));
}

#[test]
fn odd_mip_includes_both_outer_texels_on_dx12() {
    let mut renderer = dx12((1, 1));
    let pixels = [[255; 4], [0, 0, 0, 255], [255; 4]].concat();
    let handle = renderer.register_bitmap_mipmapped(Bitmap::new(3, 1, BitmapFormat::Rgba, pixels), 2)
        .expect("odd atlas");
    let mip = read_mip(&renderer, &handle, 1);
    assert_eq!(mip.dimensions(), (1, 1));
    assert_eq!(mip.get_pixel(0, 0).0, [170, 170, 170, 255]);

    // The middle green texel straddles the two 2.5-texel footprints.
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let pixels = [red, red, [0, 255, 0, 255], blue, blue].concat();
    let handle = renderer.register_bitmap_mipmapped(Bitmap::new(5, 1, BitmapFormat::Rgba, pixels), 2)
        .expect("fractional footprint atlas");
    let mip = read_mip(&renderer, &handle, 1);
    assert_eq!(mip.get_pixel(0, 0).0, [204, 51, 0, 255]);
    assert_eq!(mip.get_pixel(1, 0).0, [0, 51, 204, 255]);
}

#[test]
fn first_and_second_mips_preserve_orientation_on_dx12() {
    let mut renderer = dx12((32, 32));
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let pixels = [red.repeat(64 * 32), blue.repeat(64 * 32)].concat();
    let handle = renderer.register_bitmap_mipmapped(Bitmap::new(64, 64, BitmapFormat::Rgba, pixels), 4)
        .expect("two-color atlas");
    for (level, edge) in [(1, 32), (2, 16)] {
        let mip = read_mip(&renderer, &handle, level);
        assert_eq!(mip.dimensions(), (edge, edge));
        let frame = draw(&mut renderer, handle.clone(), (edge, edge), 0.0);
        for image in [&mip, &frame] {
            assert_eq!(image.get_pixel(edge / 2, edge / 4).0, red);
            assert_eq!(image.get_pixel(edge / 2, edge * 3 / 4).0, blue);
        }
    }
}
