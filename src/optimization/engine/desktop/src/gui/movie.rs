use ruffle_render::backend::ViewportDimensions;
use ruffle_render_wgpu::descriptors::Descriptors;
use ruffle_render_wgpu::target::{RenderTarget, RenderTargetFrame};
use std::borrow::Cow;
use std::sync::Arc;
use wgpu::util::DeviceExt;

pub(crate) const AOQI_RENDER_SIZE: (u32, u32) = (1200, 700);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PresentationMode {
    Stretch,
    Fixed(u32, u32),
    AspectFit { aspect_w: u32, aspect_h: u32 },
}

impl PresentationMode {
    pub const AOQI: Self = Self::Fixed(AOQI_RENDER_SIZE.0, AOQI_RENDER_SIZE.1);
    pub const AOLA: Self = Self::AspectFit { aspect_w: 12, aspect_h: 7 };
}

/// One physical-pixel transform shared by blitting, input, IME and native views.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MoviePresentation {
    pub rect: [f64; 4],
    render_size: (u32, u32),
}

impl MoviePresentation {
    pub fn new(width: u32, height: u32, menu_height: f64, mode: PresentationMode) -> Self {
        if let PresentationMode::AspectFit { aspect_w, aspect_h } = mode {
            let w = width.max(1);
            let h = (f64::from(height) - menu_height).floor().max(1.0) as u32;
            let (aw, ah) = (u64::from(aspect_w), u64::from(aspect_h));
            let (rw, rh) = if u64::from(w) * ah <= u64::from(h) * aw {
                (w, ((u64::from(w) * ah + aw / 2) / aw).clamp(1, u64::from(h)) as u32)
            } else {
                (((u64::from(h) * aw + ah / 2) / ah).clamp(1, u64::from(w)) as u32, h)
            };
            return Self {
                rect: [f64::from((w - rw) / 2), menu_height + f64::from((h - rh) / 2),
                    f64::from(rw), f64::from(rh)],
                render_size: (rw, rh),
            };
        }
        let width = f64::from(width.max(1));
        let height = f64::from(height.max(1));
        let menu_height = menu_height.clamp(0.0, height - 1.0);
        let content_height = height - menu_height;
        if let PresentationMode::Fixed(render_width, render_height) = mode {
            let scale = (width / f64::from(render_width))
                .min(content_height / f64::from(render_height));
            let presented_width = f64::from(render_width) * scale;
            let presented_height = f64::from(render_height) * scale;
            Self {
                rect: [
                    (width - presented_width) / 2.0,
                    menu_height + (content_height - presented_height) / 2.0,
                    presented_width,
                    presented_height,
                ],
                render_size: (render_width, render_height),
            }
        } else {
            Self {
                rect: [0.0, menu_height, width, content_height],
                render_size: (width as u32, content_height as u32),
            }
        }
    }

    pub fn render_size(&self) -> (u32, u32) {
        self.render_size
    }

    pub fn viewport_update(&self, current: ViewportDimensions, scale_factor: f64) -> Option<ViewportDimensions> {
        let (width, height) = self.render_size;
        (self.render_size != (current.width, current.height) || current.scale_factor != scale_factor)
            .then_some(ViewportDimensions { width, height, scale_factor })
    }

    pub fn movie_to_window(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.rect[0] + x * self.rect[2] / f64::from(self.render_size.0),
            self.rect[1] + y * self.rect[3] / f64::from(self.render_size.1),
        )
    }

    pub fn window_to_movie(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.rect[0]) * f64::from(self.render_size.0) / self.rect[2],
            (y - self.rect[1]) * f64::from(self.render_size.1) / self.rect[3],
        )
    }

    pub fn movie_rect_to_window(&self, [x, y, width, height]: [f64; 4]) -> [f64; 4] {
        let (left, top) = self.movie_to_window(x, y);
        [
            left,
            top,
            width * self.rect[2] / f64::from(self.render_size.0),
            height * self.rect[3] / f64::from(self.render_size.1),
        ]
    }
}

#[derive(Debug)]
pub struct MovieViewRenderer {
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    vertices: wgpu::Buffer,
}

fn get_vertices(width: u32, height: u32, presentation: MoviePresentation) -> [[f32; 4]; 6] {
    let [x, y, movie_width, movie_height] = presentation.rect;
    let width = f64::from(width.max(1));
    let height = f64::from(height.max(1));
    let left = (2.0 * x / width - 1.0) as f32;
    let right = (2.0 * (x + movie_width) / width - 1.0) as f32;
    let top = (1.0 - 2.0 * y / height) as f32;
    let bottom = (1.0 - 2.0 * (y + movie_height) / height) as f32;
    // x y u v
    [
        [left, top, 0.0, 0.0],
        [right, top, 1.0, 0.0],
        [right, bottom, 1.0, 1.0],
        [right, bottom, 1.0, 1.0],
        [left, bottom, 0.0, 1.0],
        [left, top, 0.0, 0.0],
    ]
}

impl MovieViewRenderer {
    pub fn new(
        device: &wgpu::Device,
        surface_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        presentation: MoviePresentation,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(include_str!("blit.wgsl"))),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                entry_point: Some("vs_main"),
                module: &module,
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 4 * 4,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    // 0: vec2 position
                    // 1: vec2 texture coordinates
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2],
                })],
                compilation_options: Default::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                unclipped_depth: false,
                conservative: false,
                cull_mode: None,
                front_face: wgpu::FrontFace::default(),
                polygon_mode: wgpu::PolygonMode::default(),
                strip_index_format: None,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                alpha_to_coverage_enabled: false,
                count: 1,
                mask: !0,
            },

            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(if surface_format.is_srgb() {
                    "fs_main_srgb_framebuffer"
                } else {
                    "fs_main_linear_framebuffer"
                }),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&get_vertices(width, height, presentation)),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Movie blit parameters"),
            contents: bytemuck::cast_slice(&[0.0f32; 4]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            params,
            bind_group_layout,
            pipeline,
            sampler,
            vertices,
        }
    }

    pub fn set_rcas_sharpness(&self, descriptors: &Descriptors, sharpness: f32) {
        let params = [sharpness.clamp(0.0, 1.0), 0.0, 0.0, 0.0];
        descriptors.queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&params));
    }

    pub fn update_resolution(
        &self,
        descriptors: &Descriptors,
        width: u32,
        height: u32,
        presentation: MoviePresentation,
    ) {
        descriptors.queue.write_buffer(
            &self.vertices,
            0,
            bytemuck::cast_slice(&get_vertices(width, height, presentation)),
        );
    }
}

#[derive(Debug)]
pub struct MovieView {
    renderer: Arc<MovieViewRenderer>,
    texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    mode: PresentationMode,
    #[cfg(feature = "tracy_images")]
    tracy_frame_captures: crate::tracy::FrameCapturesHolder,
}

impl MovieView {
    pub fn new(
        renderer: Arc<MovieViewRenderer>,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        mode: PresentationMode,
        #[cfg(feature = "tracy_images")] tracy_frame_captures: crate::tracy::FrameCapturesHolder,
    ) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &renderer.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&renderer.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: renderer.params.as_entire_binding(),
                },
            ],
        });
        #[cfg(feature = "tracy_images")]
        tracy_frame_captures.set_target(device, Some(&texture));
        Self {
            renderer,
            texture,
            bind_group,
            mode,
            #[cfg(feature = "tracy_images")]
            tracy_frame_captures,
        }
    }

    pub fn render(
        &self,
        renderer: &MovieViewRenderer,
        render_pass: &mut wgpu::RenderPass<'static>,
    ) {
        render_pass.set_pipeline(&renderer.pipeline);
        render_pass.set_bind_group(0, &self.bind_group, &[]);
        render_pass.set_vertex_buffer(0, renderer.vertices.slice(..));
        render_pass.draw(0..6, 0..1);
    }
}

impl RenderTarget for MovieView {
    type Frame = MovieViewFrame;

    fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        if matches!(self.mode, PresentationMode::Fixed(..))
            || (width == self.texture.width() && height == self.texture.height())
        {
            // The offscreen target is independent of the swapchain. Reusing it
            // also avoids reallocating identical textures on every window resize.
            return;
        }
        *self = MovieView::new(
            self.renderer.clone(),
            device,
            width,
            height,
            self.mode,
            #[cfg(feature = "tracy_images")]
            self.tracy_frame_captures.clone(),
        );
    }

    fn format(&self) -> wgpu::TextureFormat {
        self.texture.format()
    }

    fn width(&self) -> u32 {
        self.texture.width()
    }

    fn height(&self) -> u32 {
        self.texture.height()
    }

    fn get_next_texture(&mut self) -> Option<Self::Frame> {
        Some(MovieViewFrame(
            self.texture.create_view(&Default::default()),
        ))
    }

    fn submit<I: IntoIterator<Item = wgpu::CommandBuffer>>(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        command_buffers: I,
        _frame: Self::Frame,
    ) -> wgpu::SubmissionIndex {
        queue.submit(command_buffers)
    }
}

#[derive(Debug)]
pub struct MovieViewFrame(wgpu::TextureView);

impl RenderTargetFrame for MovieViewFrame {
    fn into_view(self) -> wgpu::TextureView {
        self.0
    }

    fn view(&self) -> &wgpu::TextureView {
        &self.0
    }
}

#[cfg(test)]
#[test]
fn blit_shader_validates_with_full_uniformity_checks() {
    use wgpu::naga::{front::wgsl, valid::{Capabilities, ValidationFlags, Validator}};

    let source = include_str!("blit.wgsl");
    let module = wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module).expect("production blit shader");
}

#[cfg(all(test, windows))]
#[test]
fn final_blit_rcas_preserves_flats_and_sharpens_step_on_dx12() {
    use ruffle_render::{
        backend::RenderBackend,
        bitmap::{Bitmap, BitmapFormat, PixelRegion, PixelSnapping},
        commands::{CommandHandler, CommandList},
    };
    use ruffle_render_wgpu::{
        aoqi::BitmapUpscale,
        backend::{WgpuRenderBackend, create_wgpu_instance, request_adapter_and_device},
        utils::{BufferDimensions, capture_image},
    };

    let backends = wgpu::Backends::DX12;
    let instance = create_wgpu_instance(backends, Default::default(), None);
    let (adapter, device, queue) = futures::executor::block_on(request_adapter_and_device(
        backends, &instance, None, wgpu::PowerPreference::HighPerformance,
    )).expect("DX12 device");
    println!("DX12 blit adapter: {}", adapter.get_info().name);
    let descriptors = Arc::new(Descriptors::new(instance, adapter, device, queue));
    let device = &descriptors.device;
    let (w, h) = (16, 16);
    let presentation = MoviePresentation::new(w, h, 0.0, PresentationMode::Stretch);
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let source: Vec<u8> = (0..w * h).flat_map(|i| {
        let (x, y) = (i % w, i / w);
        let c = if x < 8 { 64 } else { 192 };
        match y / 4 {
            0 => match x {
                12 | 15 => [255; 4],
                13 => [0; 4],
                14 => [0, 0, 0, 255],
                _ => [c, c, c, 255],
            },
            1 => [c, 0, 0, 255],
            2 if (x, y) == (8, 10) => [64, 64, 64, 128],
            2 => [128, 128, 128, 255],
            _ => [c / 2, 0, 0, 128],
        }
    }).collect();

    for format in [wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Rgba8UnormSrgb] {
        let blit = Arc::new(MovieViewRenderer::new(device, format, w, h, presentation));
        let movie = MovieView::new(blit.clone(), device, w, h, PresentationMode::Stretch,
            #[cfg(feature = "tracy_images")]
            crate::tracy::FrameCapturesHolder::new(device),
        );
        let mut renderer = WgpuRenderBackend::new_with_quality(
            descriptors.clone(), movie, ruffle_render::quality::StageQuality::High,
        ).expect("movie renderer");
        renderer.set_bitmap_upscale(BitmapUpscale::Off);
        let bitmap = renderer.register_bitmap(Bitmap::new(w, h, BitmapFormat::Rgba, source.clone())).expect("step");
        let mut commands = CommandList::new();
        commands.render_bitmap(bitmap, Default::default(), false, PixelSnapping::Never, PixelRegion::for_whole_size(w, h));
        renderer.submit_frame(ruffle_core::swf::Color::TRANSPARENT, commands, vec![]);

        let output = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("blit test framebuffer"), size, mip_level_count: 1, sample_count: 1,
            dimension: wgpu::TextureDimension::D2, format, view_formats: &[],
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        });
        let dimensions = BufferDimensions::new(w as usize, h as usize, format);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("blit readback"), size: dimensions.size(), mapped_at_creation: false,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        });
        let draw = || {
            let view = output.create_view(&Default::default());
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view, resolve_target: None, depth_slice: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            }).forget_lifetime();
            renderer.target().render(&blit, &mut pass);
            drop(pass);
            encoder.copy_texture_to_buffer(output.as_image_copy(), wgpu::TexelCopyBufferInfo {
                buffer: &readback, layout: wgpu::TexelCopyBufferLayout {
                    bytes_per_row: Some(dimensions.padded_bytes_per_row), ..Default::default()
                },
            }, size);
            let index = descriptors.queue.submit([encoder.finish()]);
            capture_image(device, &readback, &dimensions, Some(index), |bytes, pitch| {
                bytes.chunks_exact(pitch as usize).flat_map(|row| &row[..w as usize * 4]).copied().collect::<Vec<_>>()
            })
        };
        let off = draw();
        for (p, original) in off.chunks_exact(4).zip(source.chunks_exact(4)) {
            assert_eq!(p[3], original[3]);
            if !format.is_srgb() || matches!(original[3], 0 | 255) {
                assert_eq!(p, original, "{format:?} initial off");
            }
        }
        blit.set_rcas_sharpness(&descriptors, 0.50);
        let sharpened = draw();
        let pixel = |x, y| {
            let offset = (y * w + x) as usize * 4;
            &sharpened[offset..offset + 4]
        };
        // An sRGB attachment encodes the premultiplied linear result on store.
        // Undo that transfer before dividing by coverage to recover straight sRGB.
        let straight = |encoded: u8, alpha: u8| {
            let c = f32::from(encoded) / 255.0;
            let a = f32::from(alpha) / 255.0;
            if !format.is_srgb() { return c / a; }
            let linear = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
            let v = linear / a;
            if v <= 0.0031308 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
        };
        for x in 0..w {
            let gray = pixel(x, 2);
            let expected = match x { 7 => 58, 8 => 198, _ => source[(x * 4) as usize] };
            assert!(gray[..3].iter().all(|c| c.abs_diff(expected) <= u8::from(x == 7 || x == 8)));
            assert_eq!(gray[3], source[(x * 4 + 3) as usize]);
            if x < 12 {
                assert_eq!(pixel(x, 6), [gray[0], 0, 0, 255], "{format:?} red at {x}");
                let translucent = pixel(x, 14);
                assert_eq!(translucent[1..], [0, 0, 128]);
                assert!((straight(translucent[0], 128) * 255.0 - f32::from(gray[0])).abs() <= 2.0);
            }
        }
        for (x, y) in [(8, 10), (7, 10), (9, 10), (8, 9), (8, 11)] {
            let p = pixel(x, y);
            let offset = (y * w + x) as usize * 4;
            assert_eq!(p, &off[offset..offset + 4], "{format:?} coverage edge at {x},{y}");
            assert!(p[..3].iter().all(|&c| (straight(c, p[3]) - 0.5).abs() <= 0.006));
        }
        blit.set_rcas_sharpness(&descriptors, 0.0);
        assert_eq!(draw(), off, "{format:?} restored off");
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;

    fn near(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 0.000_001, "{actual} != {expected}");
    }

    #[test]
    fn fixed_render_size_survives_window_dpi_and_fullscreen_sizes() {
        for (width, height, menu) in [(960, 584, 24.0), (1440, 876, 36.0), (3840, 2160, 0.0)] {
            let view = MoviePresentation::new(width, height, menu, PresentationMode::AOQI);
            assert_eq!(view.render_size, (1200, 700));
            near(view.rect[2] / view.rect[3], 12.0 / 7.0);
            let (x, y) = view.window_to_movie(view.rect[0] + view.rect[2] / 2.0, view.rect[1] + view.rect[3] / 2.0);
            near(x, 600.0);
            near(y, 350.0);
        }
    }

    #[test]
    fn high_dpi_menu_and_tall_window_letterbox_share_input_transform() {
        let view = MoviePresentation::new(1200, 1200, 48.0, PresentationMode::AOQI);
        assert_eq!(view.rect, [0.0, 274.0, 1200.0, 700.0]);
        assert_eq!(view.movie_to_window(0.0, 0.0), (0.0, 274.0));
        assert_eq!(view.window_to_movie(1200.0, 974.0), (1200.0, 700.0));
        assert!(view.window_to_movie(600.0, 100.0).1 < 0.0);
    }

    #[test]
    fn wide_fullscreen_has_side_bars_and_preserves_unclamped_pointer() {
        let view = MoviePresentation::new(1920, 1080, 0.0, PresentationMode::AOQI);
        near(view.rect[0], 240.0 / 7.0);
        near(view.rect[1], 0.0);
        near(view.rect[2], 12960.0 / 7.0);
        near(view.rect[3], 1080.0);
        assert!(view.window_to_movie(0.0, 540.0).0 < 0.0);
        let vertices = get_vertices(1920, 1080, view);
        assert!(vertices[0][0] > -1.0 && vertices[1][0] < 1.0);
        near(f64::from(vertices[0][1]), 1.0);
        near(f64::from(vertices[2][1]), -1.0);
    }

    #[test]
    fn webview_and_ime_rectangles_follow_the_same_stage_and_dpi_mapping() {
        let view = MoviePresentation::new(1920, 1200, 36.0, PresentationMode::AOQI);
        // A 960x560 SHOW_ALL stage maps to the fixed target with scale 1.25.
        let stage_rect = [230.0, 40.0, 500.0, 500.0];
        let internal = stage_rect.map(|value| value * 1.25);
        let physical = view.movie_rect_to_window(internal);
        let dip = physical.map(|value| value / 1.5);
        let restored = view.window_to_movie(dip[0] * 1.5, dip[1] * 1.5);
        near(restored.0 / 1.25, stage_rect[0]);
        near(restored.1 / 1.25, stage_rect[1]);
        near(physical[2] / physical[3], 1.0);
        let corner = view.window_to_movie(physical[0] + physical[2], physical[1] + physical[3]);
        near(corner.0, internal[0] + internal[2]);
        near(corner.1, internal[1] + internal[3]);
    }

    #[test]
    fn aspect_fit_target_and_input_share_the_presented_pixels() {
        for (w, h, menu, x, y, rw, rh) in [
            (1200, 700, 0.0, 0.0, 0.0, 1200, 700),
            (1440, 840, 0.0, 0.0, 0.0, 1440, 840),
            (1680, 980, 0.0, 0.0, 0.0, 1680, 980),
            (1920, 1200, 0.0, 0.0, 40.0, 1920, 1120),
            (1920, 1069, 0.0, 43.0, 0.0, 1833, 1069),
            (1441, 875, 34.5, 0.0, 34.5, 1440, 840),
            (0, 0, 0.0, 0.0, 0.0, 1, 1),
            (0, 0, 36.0, 0.0, 36.0, 1, 1),
        ] {
            let view = MoviePresentation::new(w, h, menu, PresentationMode::AOLA);
            assert_eq!(view.render_size(), (rw, rh));
            assert_eq!(view.rect, [x, y, f64::from(rw), f64::from(rh)]);
            let pos = view.movie_to_window(17.25, -2.5);
            assert_eq!(pos, (x + 17.25, y - 2.5));
            assert_eq!(view.window_to_movie(pos.0, pos.1), (17.25, -2.5));
            assert_eq!(view.movie_rect_to_window([17.25, -2.5, 23.0, 8.0]), [pos.0, pos.1, 23.0, 8.0]);
        }
    }

    #[test]
    fn inset_only_change_updates_viewport_before_presenting() {
        let without_menu = MoviePresentation::new(1440, 840, 0.0, PresentationMode::AOLA);
        let with_menu = MoviePresentation::new(1440, 840, 28.0, PresentationMode::AOLA);
        let original = ViewportDimensions { width: 1440, height: 840, scale_factor: 1.25 };
        let fitted = with_menu.viewport_update(original, 1.25).expect("menu reduced the target");
        assert_eq!((fitted.width, fitted.height), (1392, 812));
        assert!(with_menu.viewport_update(fitted, 1.25).is_none());
        assert_eq!(with_menu.movie_to_window(0.0, 0.0), (24.0, 28.0));
        assert_eq!(with_menu.window_to_movie(1416.0, 840.0), (1392.0, 812.0));
        assert_eq!(with_menu.movie_rect_to_window([4.0, 10.0, 8.0, 6.0]), [28.0, 38.0, 8.0, 6.0]);
        let restored = without_menu.viewport_update(fitted, 1.25).expect("menu hidden");
        assert_eq!((restored.width, restored.height), without_menu.render_size());
        assert_eq!(without_menu.window_to_movie(24.0, 28.0), (24.0, 28.0));
    }

    #[test]
    fn ordinary_ruffle_presentation_keeps_full_content_area() {
        let view = MoviePresentation::new(960, 584, 24.0, PresentationMode::Stretch);
        assert_eq!(view.rect, [0.0, 24.0, 960.0, 560.0]);
        assert_eq!(view.window_to_movie(40.0, 54.0), (40.0, 30.0));
        let vertices = get_vertices(960, 584, view);
        assert_eq!(vertices[0][0], -1.0);
        assert_eq!(vertices[1][0], 1.0);
        assert_eq!(vertices[2][1], -1.0);
    }

    #[test]
    fn minimized_dimensions_do_not_generate_nan_or_zero_render_targets() {
        let view = MoviePresentation::new(0, 0, 48.0, PresentationMode::AOQI);
        assert_eq!(view.render_size, (1200, 700));
        assert!(view.rect.iter().all(|value| value.is_finite()));
        assert!(view.rect[2] > 0.0 && view.rect[3] > 0.0);
        let (x, y) = view.window_to_movie(0.0, 0.0);
        assert!(x.is_finite() && y.is_finite());
    }
}
