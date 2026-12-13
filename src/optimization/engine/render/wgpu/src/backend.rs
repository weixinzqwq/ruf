use crate::buffer_builder::BufferBuilder;
use crate::aoqi::{BitmapUpscale, TexturePoolLimits, byte_budget};
use crate::buffer_pool::{BufferPool, TexturePool};
use crate::bitmap_cache::{BitmapCachePool, budget_bytes};
use crate::context3d::WgpuContext3D;
use crate::dynamic_transforms::DynamicTransforms;
use crate::filters::FilterSource;
use crate::mesh::{CommonGradient, Mesh, PendingDraw};
use crate::gradient_pool::GradientAtlas;
use crate::mesh_pool::MeshBufferPool;
use crate::pixel_bender::{ShaderMode, run_pixelbender_shader_impl};
use crate::resource_metrics::ResourceKind;
use crate::surface::{LayerRef, Surface};
use crate::target::{MaybeOwnedBuffer, TextureTarget};
use crate::target::{RenderTargetFrame, TextureBufferInfo};
use crate::utils::{BufferDimensions, run_copy_pipeline};
use crate::{
    Descriptors, Error, QueueSyncHandle, RenderTarget, SwapChainTarget, Texture, as_texture,
    format_list, get_backend_names,
};
use image::imageops::FilterType;
use ruffle_render::backend::{
    BitmapCacheEntry, Context3D, Context3DProfile, PixelBenderOutput, PixelBenderTarget,
    RenderResourceStats, RenderDriverStats,
};
pub use ruffle_render::backend::{mip_chain_bytes, mip_level_count};
use ruffle_render::backend::{RenderBackend, ShapeHandle, ViewportDimensions};
use ruffle_render::bitmap::{
    Bitmap, BitmapCacheHandle, BitmapFormat, BitmapHandle, BitmapSource, PixelRegion, RgbaBufRead, SyncHandle,
};
use ruffle_render::commands::CommandList;
use ruffle_render::error::Error as BitmapError;
use ruffle_render::filters::Filter;
use ruffle_render::pixel_bender::{PixelBenderShader, PixelBenderShaderHandle};
use ruffle_render::pixel_bender_support::PixelBenderShaderArgument;
use ruffle_render::quality::StageQuality;
use ruffle_render::shape_utils::DistilledShape;
use ruffle_render::tessellator::ShapeTessellator;
use std::any::Any;
use std::borrow::Cow;
use std::cell::Cell;
use std::num::NonZeroU32;
use std::sync::Arc;
use swf::Color;
use tracing::instrument;
use wgpu::SubmissionIndex;
use wgpu_profiler::{GpuProfiler, GpuProfilerSettings};

#[cfg(all(test, windows))]
#[path = "small_upload_tests.rs"]
mod small_upload_tests;

/// Creates a wgpu instance with Ruffle's required configuration.
///
/// This disables indirect call validation because wgpu's validation runs a compute
/// shader that uses `array<u32>`, which requires the `DYNAMIC_ARRAY_SIZE` feature.
/// However, wgpu runs this shader without first checking if the device supports
/// that feature, causing device creation to fail on GPUs that lack it.
/// Since Ruffle doesn't use indirect draws, disabling this validation has no
/// functional impact.
///
/// See <https://github.com/gfx-rs/wgpu/issues/8799>
pub fn create_wgpu_instance(
    backends: wgpu::Backends,
    backend_options: wgpu::BackendOptions,
    display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>,
) -> wgpu::Instance {
    let descriptor = match display {
        Some(display) => wgpu::InstanceDescriptor::new_with_display_handle(display),
        None => wgpu::InstanceDescriptor::new_without_display_handle(),
    };
    wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::default()
            .difference(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL)
            .with_env(),
        backend_options,
        ..descriptor
    })
}

pub struct WgpuRenderBackend<T: RenderTarget> {
    pub(crate) descriptors: Arc<Descriptors>,
    target: T,
    surface: Surface,
    meshes: Vec<Mesh>,
    shape_tessellator: ShapeTessellator,
    // This is currently unused - we just store it to report in
    // `get_viewport_dimensions`
    viewport_scale_factor: f64,
    texture_pool: TexturePool,
    offscreen_texture_pool: TexturePool,
    pub(crate) offscreen_buffer_pool: Arc<BufferPool<wgpu::Buffer, BufferDimensions>>,
    dynamic_transforms: DynamicTransforms,
    active_frame: ActiveFrame,
    profiler: GpuProfiler,
    bitmap_cache_budget: u64,
    bitmap_caches: BitmapCachePool,
    bitmap_upscale: BitmapUpscale,
    #[cfg(windows)]
    cache_pressure: Option<crate::dxgi_cache_pressure::CachePressure>,
}

#[cfg(all(test, windows))]
#[test]
fn dx12_trim_keeps_unsubmitted_staging_writes_until_submit() {
    let mut renderer = WgpuRenderBackend::for_offscreen(
        (32, 32), wgpu::Backends::DX12, wgpu::PowerPreference::HighPerformance,
    ).unwrap();
    let device = renderer.device().clone();
    let destination = device.create_buffer(&wgpu::BufferDescriptor {
        label: None, size: 256 << 10, usage: wgpu::BufferUsages::COPY_DST, mapped_at_creation: false,
    });
    let (encoder, belt) = renderer.active_frame.recording();
    belt.write_buffer(encoder, &destination, 0, wgpu::BufferSize::new(destination.size()).unwrap())
        .copy_from_slice(&vec![42; destination.size() as usize]);
    assert_eq!(renderer.active_frame.draws_since_flush, 0);
    assert!(renderer.active_frame.staging_dirty);
    renderer.trim_idle_caches();
    renderer.active_frame.submit_direct(&renderer.descriptors);
    device.poll(wgpu::PollType::Wait {
        submission_index: None, timeout: Some(std::time::Duration::from_secs(10)),
    }).unwrap();
    assert!(!renderer.active_frame.staging_dirty);
    let before = renderer.driver_stats().unwrap().native_buffers.unwrap();
    renderer.trim_idle_caches();
    device.poll(wgpu::PollType::Poll).unwrap();
    let after = renderer.driver_stats().unwrap().native_buffers.unwrap();
    assert_eq!(before.live_count, after.live_count + 1);
    renderer.submit_frame(Color::BLACK, CommandList::new(), Vec::new());
    assert!(!renderer.active_frame.staging_dirty);
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires DX12"]
fn aola_commit_trim_preserves_hot_handles_and_pool_limits() {
    let mut renderer = WgpuRenderBackend::for_offscreen(
        (64, 64), wgpu::Backends::DX12, wgpu::PowerPreference::HighPerformance,
    ).unwrap();
    let limits = TexturePoolLimits { idle_bytes: 64 << 20, ..Default::default() };
    renderer.set_texture_pool_limits(limits);
    let size = NonZeroU32::new(16).unwrap();
    let cold = renderer.create_bitmap_cache_texture(size, size).unwrap();
    renderer.bitmap_caches.end_frame();
    renderer.bitmap_caches.end_frame();
    let hot = renderer.create_bitmap_cache_texture(size, size).unwrap();
    renderer.bitmap_cache_budget = 65536;
    renderer.trim_idle_caches();
    assert!(!cold.is_valid() && hot.is_valid());
    assert_eq!(renderer.texture_pool.idle_limit(), limits.idle_bytes);
    assert_eq!(renderer.offscreen_texture_pool.idle_limit(), limits.idle_bytes);
    assert_eq!(renderer.bitmap_cache_budget, 65536);
}

#[cfg(all(test, windows))]
#[test]
#[ignore = "requires DX12; verifies pressure policy against real cache handles"]
fn dx12_cache_pressure_preserves_hot_filters_and_restores_user_limits() {
    use crate::dxgi_cache_pressure::{CachePressure, memory_usage};
    use windows::Win32::Graphics::Dxgi::DXGI_MEMORY_SEGMENT_GROUP_LOCAL;
    let mut renderer = WgpuRenderBackend::for_offscreen(
        (64, 64), wgpu::Backends::DX12, wgpu::PowerPreference::HighPerformance,
    ).unwrap();
    let enabled = std::env::var("AOLA_DXGI_CACHE_PRESSURE").as_deref() == Ok("1");
    assert_eq!(renderer.cache_pressure.is_some(), enabled);
    let (usage, budget) = memory_usage(&renderer.descriptors.adapter, DXGI_MEMORY_SEGMENT_GROUP_LOCAL).unwrap();
    assert!(budget > 0);
    println!("DXGI local usage={usage} budget={budget}; applying synthetic pressure samples");
    let limits = TexturePoolLimits { idle_bytes: 16 * 1024 * 1024, idle_frames: 120 };
    renderer.cache_pressure.get_or_insert_with(|| CachePressure::new(limits));
    renderer.set_texture_pool_limits(limits);
    let before_submit = std::time::Instant::now();
    renderer.submit_frame(Color::BLACK, CommandList::new(), Vec::new());
    assert!(!renderer.cache_pressure.as_mut().unwrap().due(before_submit));
    renderer.bitmap_cache_budget = 2 * 65536;
    let size = NonZeroU32::new(16).unwrap();
    let cold = renderer.create_bitmap_cache_texture(size, size).unwrap();
    let in_flight = cold.get().unwrap();
    renderer.bitmap_caches.end_frame();
    renderer.bitmap_caches.end_frame();
    let hot = renderer.create_bitmap_cache_texture(size, size).unwrap();
    renderer.apply_cache_pressure(Some((90, 100)));
    assert_eq!(renderer.texture_pool.idle_limit(), limits.idle_bytes / 2);
    assert!(!cold.is_valid() && hot.is_valid());
    assert_eq!(as_texture(&in_flight).texture.width(), 16);
    // Pending drawing still owns the allocation until submission releases it.
    drop(in_flight);
    let next = renderer.create_bitmap_cache_texture(size, size).unwrap();
    assert!(hot.is_valid() && next.is_valid());
    assert!(renderer.bitmap_caches.reserved_bytes > renderer.bitmap_cache_budget / 2);
    let updated = TexturePoolLimits { idle_bytes: 8 * 1024 * 1024, ..limits };
    renderer.set_texture_pool_limits(updated);
    assert_eq!(renderer.offscreen_texture_pool.idle_limit(), updated.idle_bytes / 2);
    for _ in 0..3 { renderer.apply_cache_pressure(Some((50, 100))); }
    assert_eq!(renderer.texture_pool.idle_limit(), updated.idle_bytes);
}

impl WgpuRenderBackend<SwapChainTarget> {
    #[cfg(target_family = "wasm")]
    pub async fn for_canvas(
        canvas: web_sys::HtmlCanvasElement,
        webgpu: bool,
    ) -> Result<Self, Error> {
        let backends = if webgpu {
            wgpu::Backends::BROWSER_WEBGPU
        } else {
            wgpu::Backends::GL
        };
        let instance = create_wgpu_instance(
            backends,
            wgpu::BackendOptions {
                gl: wgpu::GlBackendOptions {
                    // See <https://github.com/gfx-rs/wgpu/releases/tag/v25.0.0>
                    fence_behavior: wgpu::GlFenceBehavior::AutoFinish,
                    ..Default::default()
                },
                ..Default::default()
            },
            None,
        );
        let surface = instance.create_surface(wgpu::SurfaceTarget::Canvas(canvas))?;
        let (adapter, device, queue) = request_adapter_and_device(
            backends,
            &instance,
            Some(&surface),
            wgpu::PowerPreference::HighPerformance,
        )
        .await?;
        let descriptors = Descriptors::new(instance, adapter, device, queue);
        let target =
            SwapChainTarget::new(surface, &descriptors.adapter, (1, 1), &descriptors.device);
        Self::new(Arc::new(descriptors), target)
    }

    /// # Safety
    ///  See [`wgpu::SurfaceTargetUnsafe`] variants for safety requirements.
    ///
    /// Since wgpu 29, a display handle is needed at instance creation time:
    /// pass one via `display`, or make sure the `window` target carries a raw
    /// display handle (note that `SurfaceTargetUnsafe::from_window` does not
    /// provide one). Prefer passing `display` - some backends (e.g. GL via
    /// EGL) select their platform when the instance is created, before the
    /// target's display handle is seen.
    #[cfg(not(target_family = "wasm"))]
    pub unsafe fn for_window_unsafe(
        window: wgpu::SurfaceTargetUnsafe,
        size: (u32, u32),
        backend: wgpu::Backends,
        power_preference: wgpu::PowerPreference,
        display: Option<Box<dyn wgpu::wgt::WgpuHasDisplayHandle>>,
    ) -> Result<Self, Error> {
        if wgpu::Backends::SECONDARY.contains(backend) {
            tracing::warn!(
                "{} graphics backend support may not be fully supported.",
                format_list(&get_backend_names(backend), "and")
            );
        }
        let instance = create_wgpu_instance(backend, wgpu::BackendOptions::default(), display);
        let surface = unsafe { instance.create_surface_unsafe(window)? };
        let (adapter, device, queue) = futures::executor::block_on(request_adapter_and_device(
            backend,
            &instance,
            Some(&surface),
            power_preference,
        ))?;
        let descriptors = Descriptors::new(instance, adapter, device, queue);
        let target = SwapChainTarget::new(surface, &descriptors.adapter, size, &descriptors.device);
        Self::new(Arc::new(descriptors), target)
    }

    /// # Safety
    ///  See [`wgpu::SurfaceTargetUnsafe`] variants for safety requirements.
    #[cfg(not(target_family = "wasm"))]
    pub unsafe fn recreate_surface_unsafe(
        &mut self,
        window: wgpu::SurfaceTargetUnsafe,
        size: (u32, u32),
    ) -> Result<(), Error> {
        let descriptors = &self.descriptors;
        let surface = unsafe { descriptors.wgpu_instance.create_surface_unsafe(window)? };
        self.target =
            SwapChainTarget::new(surface, &descriptors.adapter, size, &descriptors.device);
        Ok(())
    }
}

#[cfg(not(target_family = "wasm"))]
impl WgpuRenderBackend<crate::target::TextureTarget> {
    pub fn for_offscreen(
        size: (u32, u32),
        backend: wgpu::Backends,
        power_preference: wgpu::PowerPreference,
    ) -> Result<Self, Error> {
        if wgpu::Backends::SECONDARY.contains(backend) {
            tracing::warn!(
                "{} graphics backend support may not be fully supported.",
                format_list(&get_backend_names(backend), "and")
            );
        }
        let instance = create_wgpu_instance(backend, wgpu::BackendOptions::default(), None);
        let (adapter, device, queue) = futures::executor::block_on(request_adapter_and_device(
            backend,
            &instance,
            None,
            power_preference,
        ))?;
        let descriptors = Descriptors::new(instance, adapter, device, queue);
        let target = crate::target::TextureTarget::new(&descriptors.device, size)?;
        Self::new(Arc::new(descriptors), target)
    }

    pub fn capture_frame(&self) -> Option<image::RgbaImage> {
        use crate::utils::buffer_to_image;
        if let Some(buffer) = &self.target.buffer {
            let (buffer, dimensions) = buffer.buffer.inner();
            Some(buffer_to_image(
                &self.descriptors.device,
                buffer,
                dimensions,
                None,
                self.target.size,
            ))
        } else {
            None
        }
    }
}

impl<T: RenderTarget> WgpuRenderBackend<T> {
    pub fn new(descriptors: Arc<Descriptors>, target: T) -> Result<Self, Error> {
        Self::new_with_quality(descriptors, target, StageQuality::Low)
    }

    /// Prepare the pipelines needed by the first frame at the requested quality.
    pub fn new_with_quality(
        descriptors: Arc<Descriptors>,
        target: T,
        quality: StageQuality,
    ) -> Result<Self, Error> {
        if target.width() > descriptors.limits.max_texture_dimension_2d
            || target.height() > descriptors.limits.max_texture_dimension_2d
        {
            return Err(format!(
                "Render target texture cannot be larger than {}px on either dimension (requested {} x {})",
                descriptors.limits.max_texture_dimension_2d,
                target.width(),
                target.height()
            )
                .into());
        }

        let target_format = target.format();
        let surface = Surface::new(
            &descriptors,
            quality,
            target.width(),
            target.height(),
            target_format,
        );
        // draw_commands_and_copy_to always copies the resolved image to a
        // single-sample presentation target, including when the stage uses MSAA.
        descriptors.copy_pipeline(target_format, 1);

        // These finite defaults are reconstruction choices, not recovered ABI.
        let readback_budget = byte_budget(std::env::var("AOQI_READBACK_IDLE_BUDGET_MB").ok().as_deref(), 64);
        let bitmap_cache_budget = byte_budget(std::env::var("AOQI_BITMAP_CACHE_BUDGET_MB").ok().as_deref(), 384);
        let readback_metrics = descriptors.resource_metrics.clone();
        let readback_device = descriptors.device.clone();
        let offscreen_buffer_pool = BufferPool::with_idle_budget(Box::new(
            |descriptors: &Descriptors, dimensions: &BufferDimensions| {
                descriptors.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: dimensions.size(),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                })
            },
        ), readback_budget, BufferDimensions::size)
        .with_tracking(Box::new(move |buffer, _, elapsed| readback_metrics.buffer_lease(&readback_device, ResourceKind::ReadbackBuffer, buffer, elapsed)));

        let transforms = DynamicTransforms::new(&descriptors);
        let active_frame = ActiveFrame::new(&descriptors);

        let profiler_settings = GpuProfilerSettings {
            enable_timer_queries: cfg!(feature = "profile-with-tracy"),
            enable_debug_groups: cfg!(feature = "render_debug_labels"),
            ..Default::default()
        };
        #[cfg(feature = "profile-with-tracy")]
        let profiler = GpuProfiler::new_with_tracy_client(
            profiler_settings,
            descriptors.backend,
            &descriptors.device,
            &descriptors.queue,
        )?;
        #[cfg(not(feature = "profile-with-tracy"))]
        let profiler = GpuProfiler::new(&descriptors.device, profiler_settings)?;

        // These configuration defaults are reconstruction choices, not a claim
        // about the original Air executable's defaults.
        let mode = BitmapUpscale::from_setting(std::env::var("AOQI_BITMAP_UPSCALE").ok().as_deref());
        let limits = TexturePoolLimits::from_settings(
            std::env::var("AOQI_POOL_IDLE_BUDGET_MB").ok().as_deref(),
            std::env::var("AOQI_POOL_RECENT_FRAMES").ok().as_deref(),
        );
        let mut texture_pool = TexturePool::new();
        texture_pool.set_bitmap_upscale(mode);
        texture_pool.set_limits(limits);
        let mut offscreen_texture_pool = TexturePool::sharing_with(&texture_pool);
        offscreen_texture_pool.set_bitmap_upscale(mode);
        offscreen_texture_pool.set_limits(limits);

        Ok(Self {
            #[cfg(windows)]
            cache_pressure: (descriptors.backend == wgpu::Backend::Dx12
                && std::env::var("AOLA_DXGI_CACHE_PRESSURE").as_deref() == Ok("1"))
                .then(|| crate::dxgi_cache_pressure::CachePressure::new(limits)),
            descriptors,
            target,
            surface,
            meshes: Vec::new(),
            shape_tessellator: ShapeTessellator::new(),
            viewport_scale_factor: 1.0,
            texture_pool,
            offscreen_texture_pool,
            offscreen_buffer_pool: Arc::new(offscreen_buffer_pool),
            dynamic_transforms: transforms,
            active_frame,
            profiler,
            bitmap_cache_budget,
            bitmap_caches: BitmapCachePool::default(),
            bitmap_upscale: mode,
        })
    }

    fn create_bitmap_texture(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
        kind: ResourceKind,
    ) -> Result<BitmapHandle, BitmapError> {
        let creation_started = web_time::Instant::now();
        let width = width.get();
        let height = height.get();

        if width > self.descriptors.limits.max_texture_dimension_2d
            || height > self.descriptors.limits.max_texture_dimension_2d
        {
            return Err(BitmapError::TooLarge);
        }

        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        // Native error scopes are resolved synchronously by wgpu-core. Only
        // regenerable display caches are recoverable; real BitmapData retains
        // the existing allocation/error semantics.
        #[cfg(not(target_family = "wasm"))]
        let allocation_scope = matches!(kind, ResourceKind::BitmapCache)
            .then(|| self.descriptors.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory));
        let texture_label = create_debug_label!("Bitmap");
        let texture = self
            .descriptors
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: texture_label.as_deref(),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC,
            });
        #[cfg(not(target_family = "wasm"))]
        if let Some(scope) = allocation_scope
            && futures::executor::block_on(scope.pop()).is_some()
        {
            self.descriptors.resource_metrics.cache_allocation_failed(u64::from(width) * u64::from(height) * 4);
            return Err(BitmapError::CacheAllocationFailed);
        }
        let bytes = u64::from(width) * u64::from(height) * 4;
        let allocated = crate::resource_metrics::allocation_bytes(&self.descriptors.device, &texture, bytes);
        Ok(BitmapHandle(Arc::new(Texture {
            texture,
            repeating_linear: Default::default(),
            repeating_nearest: Default::default(),
            clamped_linear: Default::default(),
            clamped_nearest: Default::default(),
            copy_count: Cell::new(0),
            _resource_lease: Some(Arc::new(self.descriptors.resource_metrics.texture_lease(kind, bytes, allocated, creation_started.elapsed()))),
        })))
    }

    pub fn set_bitmap_upscale(&mut self, mode: BitmapUpscale) {
        if self.bitmap_upscale == mode {
            return;
        }
        self.bitmap_upscale = mode;
        self.bitmap_caches.invalidate_all();
        self.texture_pool.set_bitmap_upscale(mode);
        self.offscreen_texture_pool.set_bitmap_upscale(mode);
    }

    pub fn set_texture_pool_limits(&mut self, limits: TexturePoolLimits) {
        #[cfg(windows)]
        let limits = if let Some(pressure) = &mut self.cache_pressure {
            pressure.configured_pool = limits;
            pressure.pool_limits()
        } else {
            limits
        };
        self.texture_pool.set_limits(limits);
        self.offscreen_texture_pool.set_limits(limits);
    }

    #[cfg(windows)]
    fn poll_cache_pressure(&mut self) {
        use windows::Win32::Graphics::Dxgi::DXGI_MEMORY_SEGMENT_GROUP_LOCAL;
        let Some(pressure) = &mut self.cache_pressure else { return; };
        if pressure.due(std::time::Instant::now()) {
            let sample = crate::dxgi_cache_pressure::memory_usage(
                &self.descriptors.adapter, DXGI_MEMORY_SEGMENT_GROUP_LOCAL,
            );
            self.apply_cache_pressure(sample);
        }
    }

    #[cfg(windows)]
    fn apply_cache_pressure(&mut self, sample: Option<(u64, u64)>) {
        let Some(pressure) = &mut self.cache_pressure else { return; };
        if pressure.observe(sample) {
            let limits = pressure.pool_limits();
            self.texture_pool.set_limits(limits);
            self.offscreen_texture_pool.set_limits(limits);
            tracing::info!(
                reduced = pressure.reduced, idle_pool_limit = limits.idle_bytes, ?sample,
                "DXGI cache pressure changed"
            );
        }
        if pressure.reduced && sample.is_some_and(|(_, budget)| budget > 0) {
            // Filters can need these textures to draw correctly. Shrink cold
            // ownership at sample time, preserving the normal allocation ceiling.
            self.bitmap_caches.make_room(0, self.bitmap_cache_budget / 2);
        }
    }

    fn register_shape_internal(
        &mut self,
        shape: DistilledShape,
        bitmap_source: &dyn BitmapSource,
        scale: f32,
    ) -> Mesh {
        let registration_started = web_time::Instant::now();
        let shape_id = shape.id;
        let lyon_mesh =
            self.shape_tessellator
                .tessellate_shape_with_scale(shape, bitmap_source, scale);

        let mut draws = Vec::with_capacity(lyon_mesh.draws.len());
        let mut bounds: Option<[f32; 4]> = None;
        for vertex in lyon_mesh.draws.iter().flat_map(|draw| &draw.vertices) {
            if !vertex.x.is_finite() || !vertex.y.is_finite() { bounds = None; break; }
            if let Some(b) = &mut bounds {
                b[0] = b[0].min(vertex.x); b[1] = b[1].min(vertex.y);
                b[2] = b[2].max(vertex.x); b[3] = b[3].max(vertex.y);
            } else { bounds = Some([vertex.x,vertex.y,vertex.x,vertex.y]); }
        }
        let mut uniform_buffer = BufferBuilder::new(
            &self.descriptors.limits,
            self.descriptors.limits.min_uniform_buffer_offset_alignment,
        );
        let mut vertex_buffer = BufferBuilder::new(&self.descriptors.limits, 0);
        let mut index_buffer = BufferBuilder::new(&self.descriptors.limits, 0);
        let mut gradients = Vec::with_capacity(lyon_mesh.gradients.len());

        for gradient in lyon_mesh.gradients {
            gradients.push(CommonGradient::new(
                &self.descriptors,
                &self.active_frame.gradient_atlas,
                gradient,
                &mut uniform_buffer,
            ));
        }

        for draw in lyon_mesh.draws {
            let draw_id = draws.len();
            if let Some(draw) = PendingDraw::new(
                self,
                bitmap_source,
                draw,
                shape_id,
                draw_id,
                &mut vertex_buffer,
                &mut index_buffer,
            ) {
                draws.push(draw);
            }
        }

        let uniforms = (!gradients.is_empty()).then(|| {
            Arc::new(self.active_frame.uniform_pool.allocate(
                &self.descriptors, uniform_buffer, ResourceKind::MeshUniformBuffer,
                create_debug_label!("Shape {} uniforms", shape_id),
            ))
        });
        let vertex_buffer = self.active_frame.mesh_pool.allocate(
            &self.descriptors, vertex_buffer, ResourceKind::MeshVertexBuffer,
            create_debug_label!("Shape {} vertices", shape_id),
        );
        let index_buffer = self.active_frame.mesh_pool.allocate(
            &self.descriptors, index_buffer, ResourceKind::MeshIndexBuffer,
            create_debug_label!("Shape {} indices", shape_id),
        );

        let draws = draws
            .into_iter()
            .map(|d| d.finish(&self.descriptors, uniforms.as_ref(), &gradients))
            .collect();

        self.descriptors.resource_metrics.record_work(|s| s.mesh_registration_ns += registration_started.elapsed().as_nanos() as u64);
        Mesh {
            _resource_lease: self.descriptors.resource_metrics.lease(ResourceKind::Mesh, 0),
            bounds,
            draws,
            vertex_buffer,
            index_buffer,
        }
    }

    fn generate_mipmaps(&self, texture: &wgpu::Texture) {
        let descriptors = &self.descriptors;
        let device = &descriptors.device;
        let pipeline = descriptors.mipmap_pipeline(texture.format());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Generate Spine mipmaps"),
        });
        let level_view = |level| texture.create_view(&wgpu::TextureViewDescriptor {
            base_mip_level: level, mip_level_count: Some(1), ..Default::default()
        });
        let mut source = level_view(0);
        for level in 1..texture.mip_level_count() {
            let destination = level_view(level);
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Spine mip source"),
                layout: &descriptors.bind_layouts.bitmap,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&descriptors.bitmap_samplers.clamp_linear) },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Downsample Spine mip"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &destination, depth_slice: None, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            source = destination;
        }
        self.active_frame.flush_mesh_uploads(&descriptors.queue);
        descriptors.queue.submit([encoder.finish()]);
        self.active_frame.mesh_pool.on_auxiliary_submit();
    }

    fn register_bitmap_rgba(&mut self, bitmap: Bitmap<'_>, max_levels: u32) -> Result<BitmapHandle, BitmapError> {
        let creation_started = web_time::Instant::now();
        let mut bitmap = bitmap.to_rgba();

        self.clamp_bitmap(&mut bitmap);

        let levels = mip_level_count(bitmap.width(), bitmap.height(), max_levels);
        let extent = wgpu::Extent3d {
            width: bitmap.width(),
            height: bitmap.height(),
            depth_or_array_layers: 1,
        };

        let texture_label = create_debug_label!("Bitmap");
        let texture = self
            .descriptors
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: texture_label.as_deref(),
                size: extent,
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC,
            });

        self.active_frame.small_upload_slots = 0;
        self.descriptors.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: Default::default(),
                aspect: wgpu::TextureAspect::All,
            },
            bitmap.data(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * extent.width),
                rows_per_image: None,
            },
            extent,
        );

        if levels > 1 {
            self.generate_mipmaps(&texture);
        }
        let bytes = mip_chain_bytes(extent.width, extent.height, levels);
        let allocated = crate::resource_metrics::allocation_bytes(&self.descriptors.device, &texture, bytes);
        let handle = BitmapHandle(Arc::new(Texture {
            texture,
            repeating_linear: Default::default(),
            repeating_nearest: Default::default(),
            clamped_linear: Default::default(),
            clamped_nearest: Default::default(),
            copy_count: Cell::new(0),
            _resource_lease: Some(Arc::new(self.descriptors.resource_metrics.texture_lease(ResourceKind::UploadedBitmap, bytes, allocated, creation_started.elapsed()))),
        }));

        Ok(handle)
    }

    fn clamped_bitmap_dimensions(&self, width: u32, height: u32) -> (u32, u32) {
        let limit = self.descriptors.limits.max_texture_dimension_2d;
        let longest = width.max(height);
        if longest <= limit {
            return (width, height);
        }
        let fit = |edge| (u64::from(edge) * u64::from(limit) / u64::from(longest)).max(1) as u32;
        (fit(width), fit(height))
    }

    fn clamp_bitmap(&self, bitmap: &mut Bitmap) -> bool {
        let (width, height) = self.clamped_bitmap_dimensions(bitmap.width(), bitmap.height());
        if (width, height) == (bitmap.width(), bitmap.height()) {
            return false;
        }
        let image = image::RgbaImage::from_raw(bitmap.width(), bitmap.height(), bitmap.data().to_vec())
            .expect("Width and height of bitmap must match bitmap data");
        let resized = image::imageops::resize(&image, width, height, FilterType::CatmullRom);
        *bitmap = Bitmap::new(width, height, BitmapFormat::Rgba, resized.into_raw());
        true
    }

    #[cfg(all(test, windows))]
    pub(crate) fn gradient_suballocations(&self) -> usize {
        self.active_frame.gradient_atlas.suballocations()
    }

    pub fn descriptors(&self) -> &Arc<Descriptors> {
        &self.descriptors
    }

    pub fn target(&self) -> &T {
        &self.target
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.descriptors.device
    }

    pub fn make_queue_sync_handle(
        &self,
        target: TextureTarget,
        index: Option<SubmissionIndex>,
        destination: BitmapHandle,
        copy_area: PixelRegion,
    ) -> Box<QueueSyncHandle> {
        match target.take_buffer() {
            None => Box::new(QueueSyncHandle::NotCopied {
                handle: destination,
                copy_area,
                descriptors: self.descriptors.clone(),
                pool: self.offscreen_buffer_pool.clone(),
            }),
            Some(TextureBufferInfo {
                buffer: MaybeOwnedBuffer::Borrowed(buffer, copy_dimensions),
                ..
            }) => Box::new(QueueSyncHandle::AlreadyCopied {
                index,
                buffer,
                copy_dimensions,
                descriptors: self.descriptors.clone(),
            }),
            Some(TextureBufferInfo {
                buffer: MaybeOwnedBuffer::Owned(..),
                ..
            }) => unreachable!("Buffer must be Borrowed as it was set to be Borrowed earlier"),
        }
    }
}

impl<T: RenderTarget + 'static> RenderBackend for WgpuRenderBackend<T> {
    fn trim_idle_caches(&mut self) {
        self.active_frame.mesh_pool.reclaim_retired();
        self.active_frame.uniform_pool.reclaim_retired();
        self.active_frame.gradient_atlas.reclaim_retired();
        // An offscreen pass can have staged writes even before its first counted draw.
        if self.active_frame.draws_since_flush == 0 && !self.active_frame.staging_dirty {
            self.active_frame.staging_belt =
                wgpu::util::StagingBelt::new(self.descriptors.device.clone(), 65536);
        }
        // Both render paths share an idle index. The temporary trim leaves user limits intact.
        self.texture_pool.trim_idle();
        self.offscreen_buffer_pool.clear_available();
        self.bitmap_caches.make_room(0, self.bitmap_cache_budget.min(32 << 20));
    }

    fn textured_mesh_limits(&self) -> Option<ruffle_render::commands::TexturedMeshLimits> {
        Some(crate::dynamic_transforms::mesh_limits(&self.descriptors.limits))
    }
    fn resource_stats(&self) -> Option<RenderResourceStats> {
        let mut stats = self.descriptors.resource_metrics.snapshot();
        stats.mesh_pool = self.active_frame.mesh_pool.stats();
        stats.temporary_pool_idle_limit_bytes = self.texture_pool.idle_limit();
        (stats.temporary_pool_idle_allocation_bytes, stats.temporary_pool_idle_count, stats.temporary_pool_buckets) = self.texture_pool.idle_stats();
        stats.cache_pressure_evictions = self.bitmap_caches.pressure_evictions;
        stats.cache_idle_evictions = self.bitmap_caches.idle_evictions;
        stats.cache_reserved_bytes = self.bitmap_caches.reserved_bytes;
        stats.work.cache_entries_examined = self.bitmap_caches.pressure_entries_examined;
        Some(stats)
    }

    fn driver_stats(&self) -> Option<RenderDriverStats> {
        let counters = self.descriptors.device.get_internal_counters().hal;
        let mut stats = RenderDriverStats {
            buffers: counters.buffers.read() as i64,
            textures: counters.textures.read() as i64,
            texture_views: counters.texture_views.read() as i64,
            bind_groups: counters.bind_groups.read() as i64,
            command_encoders: counters.command_encoders.read() as i64,
            buffer_bytes: counters.buffer_memory.read() as i64,
            texture_bytes: counters.texture_memory.read() as i64,
            ..Default::default()
        };
        #[cfg(windows)]
        {
            if let Some(device) = unsafe { self.descriptors.device.as_hal::<wgpu::hal::api::Dx12>() } {
                let convert = |s: wgpu::hal::dx12::NativeAllocationStats| ruffle_render::backend::RenderResourceCategoryStats {
                    live_count:s.live_count, live_allocation_bytes:s.live_bytes, peak_allocation_bytes:s.peak_bytes,
                    created_count:s.created_count, released_count:s.released_count,
                    created_allocation_bytes:s.created_bytes, released_allocation_bytes:s.released_bytes,
                    ..Default::default()
                };
                let [buffers, textures] = device.native_allocation_stats();
                stats.native_buffers = Some(convert(buffers));
                stats.native_textures = Some(convert(textures));
                let [copy, sampler] = device.native_buffer_role_stats();
                stats.native_copy_buffers = Some(convert(copy));
                stats.native_sampler_buffers = Some(convert(sampler));
            }
            use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL};
            for (segment, usage, budget) in [
                (DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut stats.local_usage, &mut stats.local_budget),
                (DXGI_MEMORY_SEGMENT_GROUP_NON_LOCAL, &mut stats.non_local_usage, &mut stats.non_local_budget),
            ] {
                if let Some((used, limit)) = crate::dxgi_cache_pressure::memory_usage(&self.descriptors.adapter, segment) {
                    *usage = Some(used);
                    *budget = Some(limit);
                }
            }
        }
        Some(stats)
    }

    fn set_viewport_dimensions(&mut self, dimensions: ViewportDimensions) {
        // Avoid panics from creating 0-sized framebuffers.
        // TODO: find a way to bubble an error when the size is too large
        let width = std::cmp::max(
            std::cmp::min(
                dimensions.width,
                self.descriptors.limits.max_texture_dimension_2d,
            ),
            1,
        );
        let height = std::cmp::max(
            std::cmp::min(
                dimensions.height,
                self.descriptors.limits.max_texture_dimension_2d,
            ),
            1,
        );
        if self.target.width() != width || self.target.height() != height {
            // Commands may still hold retired textures. Drop idle pool owners
            // before waiting so wgpu can retire those resources, then allocate
            // the new surface. Active BitmapData and live pool entries survive.
            let submission = self.active_frame.submit_direct(&self.descriptors);
            self.texture_pool.clear();
            self.offscreen_texture_pool.clear();
            self.offscreen_buffer_pool.clear_available();
            #[cfg(not(target_family = "wasm"))]
            if let Err(error) = self.descriptors.device.poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(std::time::Duration::from_secs(2)),
            }) {
                tracing::warn!("Delaying render target resize because GPU submission did not complete: {error}");
                return;
            }
            #[cfg(target_family = "wasm")]
            let _ = submission;
        }
        self.target.resize(&self.descriptors.device, width, height);

        self.surface = Surface::new(
            &self.descriptors,
            self.surface.quality(),
            width,
            height,
            self.target.format(),
        );

        self.viewport_scale_factor = dimensions.scale_factor;
    }

    fn create_context3d(
        &mut self,
        profile: Context3DProfile,
    ) -> Result<Box<dyn Context3D>, BitmapError> {
        Ok(Box::new(WgpuContext3D::new(
            self.descriptors.clone(),
            profile,
        )))
    }

    fn debug_info(&self) -> Cow<'static, str> {
        let mut result = vec![];
        result.push("Renderer: wgpu".to_string());

        let info = self.descriptors.adapter.get_info();
        result.push(format!("Adapter Backend: {:?}", info.backend));
        result.push(format!("Adapter Name: {:?}", info.name));
        result.push(format!("Adapter Device Type: {:?}", info.device_type));
        result.push(format!("Adapter Driver Name: {:?}", info.driver));
        result.push(format!("Adapter Driver Info: {:?}", info.driver_info));

        let enabled_features = self.descriptors.device.features();
        let available_features = self.descriptors.adapter.features() - enabled_features;
        let current_limits = &self.descriptors.limits;

        result.push(format!("Enabled features: {enabled_features:?}"));
        result.push(format!("Available features: {available_features:?}"));
        result.push(format!("Current limits: {current_limits:?}"));
        result.push(format!("Surface quality: {}", self.surface.quality()));
        result.push(format!("Surface samples: {}", self.surface.sample_count()));
        result.push(format!("Surface size: {:?}", self.surface.size()));

        Cow::Owned(result.join("\n"))
    }

    fn name(&self) -> &'static str {
        if cfg!(target_family = "wasm") {
            let info = self.descriptors.adapter.get_info();
            if info.backend == wgpu::Backend::BrowserWebGpu {
                "webgpu"
            } else {
                "wgpu-webgl"
            }
        } else {
            "wgpu"
        }
    }

    fn set_quality(&mut self, quality: StageQuality) {
        self.surface = Surface::new(
            &self.descriptors,
            quality,
            self.surface.size().width,
            self.surface.size().height,
            self.target.format(),
        );
    }

    fn viewport_dimensions(&self) -> ViewportDimensions {
        ViewportDimensions {
            width: self.target.width(),
            height: self.target.height(),
            scale_factor: self.viewport_scale_factor,
        }
    }

    #[instrument(level = "debug", skip_all)]
    fn register_shape(
        &mut self,
        shape: DistilledShape,
        bitmap_source: &dyn BitmapSource,
    ) -> ShapeHandle {
        let mesh = self.register_shape_internal(shape, bitmap_source, 1.0);
        ShapeHandle(Arc::new(mesh))
    }

    #[instrument(level = "debug", skip_all)]
    fn register_shape_with_scale(
        &mut self,
        shape: DistilledShape,
        bitmap_source: &dyn BitmapSource,
        scale: f32,
    ) -> ShapeHandle {
        let mesh = self.register_shape_internal(shape, bitmap_source, scale);
        ShapeHandle(Arc::new(mesh))
    }

    #[instrument(level = "debug", skip_all)]
    fn submit_frame(
        &mut self,
        clear: Color,
        commands: CommandList,
        cache_entries: Vec<BitmapCacheEntry>,
    ) {
        let acquire_started = web_time::Instant::now();
        let Some(frame_output) = self.target.get_next_texture() else {
            // Attempt to recreate the swap chain in this case.
            self.target.resize(
                &self.descriptors.device,
                self.target.width(),
                self.target.height(),
            );
            return;
        };
        self.descriptors.resource_metrics.record_work(|s| {
            s.target_acquire_ns += acquire_started.elapsed().as_nanos() as u64;
            s.cached_surfaces += cache_entries.len() as u64;
        });

        let caches_started = web_time::Instant::now();
        for entry in cache_entries {
            let (encoder, belt) = self.active_frame.recording();
            let texture = as_texture(&entry.handle);
            let surface = Surface::new(
                &self.descriptors,
                self.surface.quality(),
                texture.texture.width(),
                texture.texture.height(),
                wgpu::TextureFormat::Rgba8Unorm,
            );
            if entry.filters.is_empty() {
                surface.draw_commands(
                    RenderTargetMode::ExistingWithColor(
                        texture.texture.clone(),
                        wgpu::Color {
                            r: f64::from(entry.clear.r) / 255.0,
                            g: f64::from(entry.clear.g) / 255.0,
                            b: f64::from(entry.clear.b) / 255.0,
                            a: f64::from(entry.clear.a) / 255.0,
                        },
                    ),
                    &self.descriptors,
                    &self.meshes,
                    entry.commands,
                    belt,
                    &self.dynamic_transforms,
                    &mut self.profiler.scope("Draw to CAB", encoder),
                    LayerRef::None,
                    &mut self.offscreen_texture_pool,
                );
            } else {
                let mut scope = self.profiler.scope("Filters", encoder);
                // We're relying on there being no impotent filters here,
                // so that we can safely start by using the actual CAB texture.
                // It's guaranteed that at least one filter would have used it and moved the target to something else,
                // letting us safely copy back to it later.
                let mut target = surface.draw_commands(
                    RenderTargetMode::ExistingWithColor(
                        texture.texture.clone(),
                        wgpu::Color {
                            r: f64::from(entry.clear.r) / 255.0,
                            g: f64::from(entry.clear.g) / 255.0,
                            b: f64::from(entry.clear.b) / 255.0,
                            a: f64::from(entry.clear.a) / 255.0,
                        },
                    ),
                    &self.descriptors,
                    &self.meshes,
                    entry.commands,
                    belt,
                    &self.dynamic_transforms,
                    &mut scope.scope("Draw to CAB"),
                    LayerRef::None,
                    &mut self.offscreen_texture_pool,
                );
                let filters_started = web_time::Instant::now();
                let filter_count = entry.filters.len() as u64;
                let copy_glow_cache = crate::buffer_pool::battle_glow_reuse_enabled()
                    && self.descriptors.backend == wgpu::Backend::Dx12
                    && entry.filters.iter().any(|filter| matches!(filter, Filter::GlowFilter(_)));
                let dest = &texture.texture;
                for (index, filter) in entry.filters.into_iter().enumerate() {
                    // The filter only samples resolved color. Return auxiliary
                    // MSAA/stencil/blend targets before allocating filter output.
                    let source = target.take_color_texture();
                    target = self.descriptors.filters.apply(
                        &self.descriptors,
                        &mut scope.scope(filter.name()),
                        &mut self.offscreen_texture_pool,
                        belt,
                        source.filter_source(),
                        filter,
                        (copy_glow_cache && index as u64 + 1 == filter_count).then_some(dest),
                    );
                }
                let source = target.color_texture();
                let direct_output = copy_glow_cache && source == dest;
                // A full RGBA8 cache with no resampling or format conversion
                // can receive the resolved pixels without a fullscreen draw.
                let native_copy = copy_glow_cache && source != dest
                    && source.format() == wgpu::TextureFormat::Rgba8Unorm && dest.format() == source.format()
                    && source.sample_count() == 1 && dest.sample_count() == 1 && source.size() == dest.size()
                    && source.usage().contains(wgpu::TextureUsages::COPY_SRC)
                    && dest.usage().contains(wgpu::TextureUsages::COPY_DST);
                self.descriptors.resource_metrics.record_work(|s| {
                    s.cache_filter_ns += filters_started.elapsed().as_nanos() as u64;
                    s.filter_passes += filter_count;
                    s.glow_cache_native_copies += u64::from(native_copy);
                    s.glow_cache_direct_outputs += u64::from(direct_output);
                });
                if native_copy {
                    scope.copy_texture_to_texture(source.as_image_copy(), dest.as_image_copy(), dest.size());
                } else if !direct_output {
                    run_copy_pipeline(
                        &self.descriptors,
                        dest.format(),
                        &dest.create_view(&Default::default()),
                        target.color_view(),
                        target.globals(),
                        source.sample_count(),
                        &mut scope.scope("Copy filtered to CAB"),
                    );
                }
            }
            // Retain the existing large-workload flush guard. Fixed batches of
            // eight regressed live battles, adding many costly queue submissions.
            self.active_frame.maybe_flush(&self.descriptors);
        }
        self.descriptors.resource_metrics.record_work(|s| {
            s.cache_draw_ns += caches_started.elapsed().as_nanos() as u64;
        });

        let main_started = web_time::Instant::now();
        let (encoder, belt) = self.active_frame.recording();
        self.surface.draw_commands_and_copy_to(
            frame_output.view(),
            RenderTargetMode::FreshWithColor(wgpu::Color {
                r: f64::from(clear.r) / 255.0,
                g: f64::from(clear.g) / 255.0,
                b: f64::from(clear.b) / 255.0,
                a: f64::from(clear.a) / 255.0,
            }),
            &self.descriptors,
            belt,
            &self.dynamic_transforms,
            &mut self.profiler.scope("Frame commands", encoder),
            &self.meshes,
            commands,
            LayerRef::None,
            &mut self.texture_pool,
        );
        self.descriptors.resource_metrics.record_work(|s| {
            s.main_draw_ns += main_started.elapsed().as_nanos() as u64;
        });
        self.profiler.resolve_queries(encoder);

        self.active_frame
            .submit_for_target(&self.descriptors, &self.target, frame_output);
        let cleanup_started = web_time::Instant::now();
        self.texture_pool.end_frame();
        #[cfg(windows)]
        self.poll_cache_pressure();
        self.bitmap_caches.end_frame();
        // Temporary targets now share the bounded cache and can survive across
        // frames. Render passes initialize their contents before reading them.
        self.offscreen_texture_pool.prune_globals();
        self.profiler
            .end_frame()
            .expect("Frame should end successfully");
        let timestamp_period = self.descriptors.queue.get_timestamp_period();
        self.profiler.process_finished_frame(timestamp_period);
        self.descriptors.resource_metrics.record_work(|s| {
            s.cleanup_ns += cleanup_started.elapsed().as_nanos() as u64;
        });
    }

    #[instrument(level = "debug", skip_all)]
    fn register_bitmap(&mut self, bitmap: Bitmap<'_>) -> Result<BitmapHandle, BitmapError> {
        self.register_bitmap_rgba(bitmap, 1)
    }

    fn mipmapped_bitmap_bytes(&self, width: u32, height: u32, max_levels: u32) -> u64 {
        let (w, h) = self.clamped_bitmap_dimensions(width, height);
        mip_chain_bytes(w, h, mip_level_count(w, h, max_levels))
    }

    #[instrument(level = "debug", skip_all)]
    fn register_bitmap_mipmapped(
        &mut self,
        bitmap: Bitmap<'_>,
        max_levels: u32,
    ) -> Result<BitmapHandle, BitmapError> {
        self.register_bitmap_rgba(bitmap, max_levels)
    }

    #[instrument(level = "debug", skip_all)]
    fn update_texture(
        &mut self,
        handle: &BitmapHandle,
        bitmap: Bitmap<'_>,
        mut region: PixelRegion,
    ) -> Result<(), BitmapError> {
        if region.width() == 0 || region.height() == 0 {
            // Nothing to do. It's important to bail out now, as the
            // write_texture call panics when the source buffer is of zero size.
            return Ok(());
        }

        let texture = as_texture(handle);

        let mut bitmap = bitmap.to_rgba();
        if self.clamp_bitmap(&mut bitmap) {
            // If we're updating a resized texture, just redo the whole thing.
            // We can't trivially map pixel regions as we use a filter to resize.
            region = PixelRegion::for_whole_size(bitmap.width(), bitmap.height());
        }

        let extent = wgpu::Extent3d {
            width: region.width(),
            height: region.height(),
            depth_or_array_layers: 1,
        };

        self.active_frame.before_texture_upload(&self.descriptors, extent);
        self.descriptors.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: region.x_min,
                    y: region.y_min,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &bitmap.data()[(region.y_min * texture.texture.width() * 4) as usize
                ..(region.y_max * texture.texture.width() * 4) as usize],
            wgpu::TexelCopyBufferLayout {
                offset: (region.x_min * 4) as wgpu::BufferAddress,
                bytes_per_row: Some(4 * texture.texture.width()),
                rows_per_image: None,
            },
            extent,
        );

        if texture.texture.mip_level_count() > 1 {
            self.generate_mipmaps(&texture.texture);
        }
        Ok(())
    }

    #[instrument(level = "debug", skip_all)]
    fn render_offscreen(
        &mut self,
        handle: BitmapHandle,
        commands: CommandList,
        quality: StageQuality,
        bounds: PixelRegion,
    ) -> Option<Box<dyn SyncHandle>> {
        let texture = as_texture(&handle);

        let extent = wgpu::Extent3d {
            width: texture.texture.width(),
            height: texture.texture.height(),
            depth_or_array_layers: 1,
        };

        let mut target = TextureTarget {
            size: extent,
            texture: texture.texture.clone(),
            format: wgpu::TextureFormat::Rgba8Unorm,
            buffer: None,
        };

        let frame_output = target
            .get_next_texture()
            .expect("TextureTargetFrame.get_next_texture is infallible");

        let surface = Surface::new(
            &self.descriptors,
            quality,
            texture.texture.width(),
            texture.texture.height(),
            wgpu::TextureFormat::Rgba8Unorm,
        );
        let (encoder, belt) = self.active_frame.recording();
        surface.draw_commands_and_copy_to(
            frame_output.view(),
            RenderTargetMode::FreshWithTexture(target.get_texture()),
            &self.descriptors,
            belt,
            &self.dynamic_transforms,
            &mut self.profiler.scope("Offscreen commands", encoder),
            &self.meshes,
            commands,
            LayerRef::Current,
            &mut self.offscreen_texture_pool,
        );

        self.active_frame.maybe_flush(&self.descriptors);
        Some(self.make_queue_sync_handle(target, None, handle, bounds))
    }

    fn is_filter_supported(&self, filter: &Filter) -> bool {
        matches!(
            filter,
            Filter::BlurFilter(_)
                | Filter::GlowFilter(_)
                | Filter::DropShadowFilter(_)
                | Filter::ColorMatrixFilter(_)
                | Filter::ShaderFilter(_)
                | Filter::BevelFilter(_)
                | Filter::DisplacementMapFilter(_)
        )
    }

    fn is_offscreen_supported(&self) -> bool {
        true
    }

    fn apply_filter(
        &mut self,
        source: BitmapHandle,
        source_point: (u32, u32),
        source_size: (u32, u32),
        destination: BitmapHandle,
        dest_point: (i32, i32),
        filter: Filter,
    ) -> Option<Box<dyn SyncHandle>> {
        let source_texture = as_texture(&source);
        let dest_texture = as_texture(&destination);

        let copy_area = PixelRegion::for_whole_size(
            dest_texture.texture.width(),
            dest_texture.texture.height(),
        );

        let target = TextureTarget {
            size: wgpu::Extent3d {
                width: dest_texture.texture.width(),
                height: dest_texture.texture.height(),
                depth_or_array_layers: 1,
            },
            texture: dest_texture.texture.clone(),
            format: wgpu::TextureFormat::Rgba8Unorm,
            buffer: None,
        };

        let (encoder, belt) = self.active_frame.recording();
        let applied_filter = self.descriptors.filters.apply(
            &self.descriptors,
            encoder,
            &mut self.offscreen_texture_pool,
            belt,
            FilterSource {
                bindings: None,
                view: None,
                texture: &source_texture.texture,
                point: source_point,
                size: source_size,
            },
            filter,
            None,
        );

        let (dest_x, dest_y) = dest_point;

        let src_offset_x = dest_x.min(0).unsigned_abs();
        let src_offset_y = dest_y.min(0).unsigned_abs();

        let final_dest_x = dest_x.max(0) as u32;
        let final_dest_y = dest_y.max(0) as u32;

        let available_width = applied_filter.width().saturating_sub(src_offset_x);
        let available_height = applied_filter.height().saturating_sub(src_offset_y);
        let dest_available_width = dest_texture.texture.width().saturating_sub(final_dest_x);
        let dest_available_height = dest_texture.texture.height().saturating_sub(final_dest_y);

        let copy_width = available_width.min(dest_available_width);
        let copy_height = available_height.min(dest_available_height);

        if copy_width == 0 || copy_height == 0 {
            return None;
        }

        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: applied_filter.color_texture(),
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: src_offset_x,
                    y: src_offset_y,
                    z: 0,
                },
                aspect: Default::default(),
            },
            wgpu::TexelCopyTextureInfo {
                texture: &dest_texture.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: final_dest_x,
                    y: final_dest_y,
                    z: 0,
                },
                aspect: Default::default(),
            },
            wgpu::Extent3d {
                width: copy_width,
                height: copy_height,
                depth_or_array_layers: 1,
            },
        );

        self.active_frame.maybe_flush(&self.descriptors);
        Some(self.make_queue_sync_handle(target, None, destination, copy_area))
    }

    fn compile_pixelbender_shader(
        &mut self,
        shader: PixelBenderShader,
    ) -> Result<PixelBenderShaderHandle, BitmapError> {
        self.compile_pixelbender_shader_impl(shader)
    }

    fn run_pixelbender_shader(
        &mut self,
        shader: PixelBenderShaderHandle,
        arguments: &[PixelBenderShaderArgument],
        target: &PixelBenderTarget,
    ) -> Result<PixelBenderOutput, BitmapError> {
        let output_channels = shader
            .0
            .parsed_shader()
            .output_channels()
            .expect("No output parameter");
        let has_padding = output_channels == 3;

        let texture_format =
            crate::pixel_bender::temporary_texture_format_for_channels(output_channels as u32);

        let target_handle = match target {
            PixelBenderTarget::Bitmap(handle) => handle.clone(),
            PixelBenderTarget::Bytes { width, height } => {
                let creation_started = web_time::Instant::now();
                let extent = wgpu::Extent3d {
                    width: *width,
                    height: *height,
                    depth_or_array_layers: 1,
                };
                // FIXME - cache this texture somehow. We might also want to consider using
                // a compute shader
                let texture_label = create_debug_label!("Temporary pixelbender output texture");
                let texture = self
                    .descriptors
                    .device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: texture_label.as_deref(),
                        size: extent,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: texture_format,
                        view_formats: &[texture_format],
                        usage: wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_DST
                            | wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                    });
                let bytes = u64::from(extent.width) * u64::from(extent.height) * u64::from(texture_format.block_copy_size(None).expect("PixelBender color format"));
                let allocated = crate::resource_metrics::allocation_bytes(&self.descriptors.device, &texture, bytes);
                BitmapHandle(Arc::new(Texture {
                    texture,
                    repeating_linear: Default::default(),
                    repeating_nearest: Default::default(),
                    clamped_linear: Default::default(),
                    clamped_nearest: Default::default(),
                    copy_count: Cell::new(0),
                    _resource_lease: Some(Arc::new(self.descriptors.resource_metrics.texture_lease(ResourceKind::TemporaryTexture, bytes, allocated, creation_started.elapsed()))),
                }))
            }
        };

        let target_texture = as_texture(&target_handle);

        let extent = wgpu::Extent3d {
            width: target_texture.texture.width(),
            height: target_texture.texture.height(),
            depth_or_array_layers: 1,
        };

        let copy_dimensions = BufferDimensions::new(
            target_texture.texture.width() as usize,
            target_texture.texture.height() as usize,
            target_texture.texture.format(),
        );
        let buffer_info = Some(TextureBufferInfo {
            buffer: MaybeOwnedBuffer::Borrowed(
                self.offscreen_buffer_pool
                    .take(&self.descriptors, copy_dimensions.clone()),
                copy_dimensions,
            ),
            copy_area: PixelRegion::for_whole_size(
                target_texture.texture.width(),
                target_texture.texture.height(),
            ),
        });

        let mut texture_target = TextureTarget {
            size: extent,
            texture: target_texture.texture.clone(),
            format: target_texture.texture.format(),
            buffer: buffer_info,
        };

        let frame_output = texture_target
            .get_next_texture()
            .expect("TextureTargetFrame.get_next_texture is infallible");

        run_pixelbender_shader_impl(
            &self.descriptors,
            shader,
            ShaderMode::ShaderJob,
            arguments,
            &target_texture.texture,
            self.active_frame.recording().0,
            Some(wgpu::RenderPassColorAttachment {
                view: frame_output.view(),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            }),
            1,
            // When running a standalone shader, we always process the entire image
            &FilterSource::for_entire_texture(&target_texture.texture),
        )?;

        let index = Some(self.active_frame.submit_for_target(
            &self.descriptors,
            &texture_target,
            frame_output,
        ));

        let sync_handle = self.make_queue_sync_handle(
            texture_target,
            index,
            target_handle,
            PixelRegion::for_whole_size(extent.width, extent.height),
        );

        match target {
            PixelBenderTarget::Bitmap(_) => Ok(PixelBenderOutput::Bitmap(sync_handle)),
            PixelBenderTarget::Bytes { width, .. } => {
                let mut output = None;
                self.resolve_sync_handle(
                    sync_handle,
                    Box::new(|raw_pixels, buffer_width| {
                        let width = *width as usize;

                        if buffer_width as usize
                            != width * output_channels * std::mem::size_of::<f32>()
                        {
                            let mut new_pixels = Vec::new();
                            for row in raw_pixels.chunks(buffer_width as usize) {
                                let actual_row = &row[0..(width * std::mem::size_of::<[f32; 4]>())];

                                for pixel in actual_row
                                    .as_chunks::<{ std::mem::size_of::<[f32; 4]>() }>()
                                    .0
                                {
                                    if has_padding {
                                        // Take the first three channels
                                        new_pixels.extend_from_slice(
                                            &pixel[0..(3 * std::mem::size_of::<f32>())],
                                        );
                                    } else {
                                        // Copy the pixel as-is
                                        new_pixels.extend_from_slice(pixel);
                                    }
                                }
                            }
                            output = Some(new_pixels);
                        } else {
                            output = Some(raw_pixels.to_vec());
                        };
                    }),
                )?;
                Ok(PixelBenderOutput::Bytes(output.unwrap()))
            }
        }
    }

    fn create_empty_texture(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<BitmapHandle, BitmapError> {
        self.create_bitmap_texture(width, height, ResourceKind::OffscreenBitmap)
    }

    fn create_bitmap_cache_texture(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<Arc<BitmapCacheHandle>, BitmapError> {
        if width.get() > self.descriptors.limits.max_texture_dimension_2d
            || height.get() > self.descriptors.limits.max_texture_dimension_2d
        {
            return Err(BitmapError::TooLarge);
        }
        let bytes = u64::from(width.get()) * u64::from(height.get()) * 4;
        let charge = budget_bytes(width.get(), height.get(), self.descriptors.backend == wgpu::Backend::Dx12);
        let lookup_started = web_time::Instant::now();
        let permitted = self.bitmap_caches.make_room(charge, self.bitmap_cache_budget);
        self.descriptors.resource_metrics.record_work(|s| {
            s.cache_lookup_ns += lookup_started.elapsed().as_nanos() as u64;
        });
        if !permitted {
            self.descriptors.resource_metrics.cache_budget_rejected(bytes);
            return Err(BitmapError::CacheBudgetExceeded);
        }
        if !self.descriptors.resource_metrics.permit_cache(charge, self.bitmap_cache_budget) {
            return Err(BitmapError::CacheBudgetExceeded);
        }
        let bitmap = self.create_bitmap_texture(width, height, ResourceKind::BitmapCache)?;
        let charge = as_texture(&bitmap)._resource_lease.as_ref().unwrap().allocation_bytes;
        if !self.bitmap_caches.make_room(charge, self.bitmap_cache_budget)
            || self.descriptors.resource_metrics.snapshot().bitmap_cache.live_allocation_bytes > self.bitmap_cache_budget {
            self.descriptors.resource_metrics.cache_budget_rejected(charge);
            return Err(BitmapError::CacheBudgetExceeded);
        }
        let handle = BitmapCacheHandle::new(bitmap);
        self.bitmap_caches.register(&handle, charge);
        Ok(handle)
    }

    fn resolve_sync_handle(
        &mut self,
        handle: Box<dyn SyncHandle>,
        with_rgba: RgbaBufRead,
    ) -> Result<(), ruffle_render::error::Error> {
        let handle = Box::<dyn Any>::downcast::<QueueSyncHandle>(handle).unwrap();
        handle.capture(with_rgba, &mut self.active_frame);
        Ok(())
    }
}

pub async fn request_adapter_and_device(
    backend: wgpu::Backends,
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'static>>,
    power_preference: wgpu::PowerPreference,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), Error> {
    let adapter = instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference,
        compatible_surface: surface,
        force_fallback_adapter: false,
        apply_limit_buckets: false,
    }).await
        .map_err(|_e| {
            let names = get_backend_names(backend);
            if names.is_empty() {
                "Ruffle requires hardware acceleration, but no compatible graphics device was found (no backend provided?)".to_string()
            } else if cfg!(target_vendor = "apple") {
                "Ruffle does not support OpenGL on macOS/iOS.".to_string()
            } else {
                format!("Ruffle requires hardware acceleration, but no compatible graphics device was found supporting {}", format_list(&names, "or"))
            }
        })?;

    let (device, queue) = request_device(&adapter).await?;
    Ok((adapter, device, queue))
}

// We try to request the highest limits we can get away with
async fn request_device(
    adapter: &wgpu::Adapter,
) -> Result<(wgpu::Device, wgpu::Queue), wgpu::RequestDeviceError> {
    // We start off with the lowest limits we actually need - basically GL-ES 3.0
    let mut limits = wgpu::Limits::downlevel_webgl2_defaults();
    // Then we increase parts of it to the maximum supported by the adapter, to take advantage of
    // more powerful hardware or capabilities
    limits = limits.using_resolution(adapter.limits());
    limits = limits.using_alignment(adapter.limits());
    limits.max_uniform_buffer_binding_size = adapter.limits().max_uniform_buffer_binding_size;
    limits.max_inter_stage_shader_variables = adapter.limits().max_inter_stage_shader_variables;
    // This will be a default limit in a future wgpu version (down from 8).
    // It's required for some WebGL devices to be supported.
    limits.max_color_attachments = 4;

    let mut features = Default::default();

    let optional_features = wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | wgpu::Features::TEXTURE_COMPRESSION_BC
        | wgpu::Features::FLOAT32_FILTERABLE
        | GpuProfiler::ALL_WGPU_TIMER_FEATURES;

    features |= optional_features & adapter.features();

    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: features,
            required_limits: limits,
            memory_hints: Default::default(),
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
        })
        .await
}

/// Determines how we choose our frame buffer
#[derive(Clone)]
pub enum RenderTargetMode {
    // Construct a new frame buffer, clearng it with the provided color.
    // This is used when rendering to the actual display,
    // or when applying a filter. In both cases, we have a fixed background color,
    // and don't need to blend with anything else
    FreshWithColor(wgpu::Color),
    // Construct a new frame buffer, cleared with an existing texture.
    // we will blend with the previous contents of the texture.
    // This is used in `render_offscreen`, as we need to blend with the previous
    // contents of our `BitmapData` texture
    FreshWithTexture(wgpu::Texture),
    // Use the provided texture as our frame buffer, and clear it with the given color.
    ExistingWithColor(wgpu::Texture, wgpu::Color),
}

impl RenderTargetMode {
    pub fn color(&self) -> Option<wgpu::Color> {
        match self {
            RenderTargetMode::FreshWithColor(color) => Some(*color),
            RenderTargetMode::FreshWithTexture(_) => None,
            RenderTargetMode::ExistingWithColor(_, color) => Some(*color),
        }
    }
}

pub struct ActiveFrame {
    mesh_pool: MeshBufferPool,
    uniform_pool: MeshBufferPool,
    gradient_atlas: GradientAtlas,
    staging_belt: wgpu::util::StagingBelt,
    staging_dirty: bool,
    pub command_encoder: wgpu::CommandEncoder,
    draws_since_flush: u32,
    batch_small_uploads: bool,
    small_upload_slots: u8,
}

impl ActiveFrame {
    const MAX_DRAWS_PER_FLUSH: u32 = 100;
    const MAX_SMALL_UPLOADS: u8 = 8;

    pub fn new(descriptors: &Descriptors) -> Self {
        Self {
            mesh_pool: MeshBufferPool::default(),
            uniform_pool: MeshBufferPool::uniforms(),
            gradient_atlas: GradientAtlas::default(),
            command_encoder: descriptors
                .device
                .create_command_encoder(&Default::default()),
            staging_belt: wgpu::util::StagingBelt::new(descriptors.device.clone(), 65536),
            staging_dirty: false,
            draws_since_flush: 0,
            batch_small_uploads: ruffle_render::backend::aola_long_run_maintenance(),
            small_upload_slots: 0,
        }
    }

    // A queued write executes before commands in the next submit. Break upload runs
    // before recording even if the operation may return early (e.g. a clipped filter).
    fn recording(&mut self) -> (&mut wgpu::CommandEncoder, &mut wgpu::util::StagingBelt) {
        self.small_upload_slots = 0;
        self.staging_dirty = true;
        (&mut self.command_encoder, &mut self.staging_belt)
    }

    fn before_texture_upload(&mut self, descriptors: &Descriptors, extent: wgpu::Extent3d) {
        // Only combine small queue writes following an upload that flushed the encoder.
        // Eight 64x64 RGBA updates need at most 128 KiB of DX12 row-padded copy data.
        let small = self.batch_small_uploads && extent.width <= 64 && extent.height <= 64;
        if small && self.small_upload_slots > 0 {
            self.small_upload_slots -= 1;
            descriptors.resource_metrics.record_work(|s| s.small_upload_submissions_skipped += 1);
        } else {
            self.submit_direct(descriptors);
            if small {
                self.small_upload_slots = Self::MAX_SMALL_UPLOADS - 1;
            }
        }
    }

    fn flush_mesh_uploads(&self, queue: &wgpu::Queue) {
        self.mesh_pool.flush_upload(queue);
        self.uniform_pool.flush_upload(queue);
        self.gradient_atlas.flush_upload(queue);
    }

    fn on_mesh_submit(&self) {
        self.mesh_pool.on_queue_submit();
        self.uniform_pool.on_queue_submit();
        self.gradient_atlas.on_queue_submit();
    }

    pub fn submit_for_target<T: RenderTarget>(
        &mut self,
        descriptors: &Descriptors,
        target: &T,
        frame: T::Frame,
    ) -> SubmissionIndex {
        let started = web_time::Instant::now();
        self.draws_since_flush = 0;
        self.small_upload_slots = 0;
        self.staging_belt.finish();
        let staging_finish_ns = started.elapsed().as_nanos() as u64;
        #[cfg(not(target_arch = "wasm32"))]
        let native_before = wgpu::wgc::aoqi_timing::snapshot();
        #[cfg(not(target_arch = "wasm32"))]
        let counts_before = wgpu::wgc::aoqi_timing::counts();
        #[cfg(windows)]
        let recording_before = wgpu::hal::dx12::command_recording_stats();
        let finish_started = web_time::Instant::now();
        let draw_encoder = std::mem::replace(
            &mut self.command_encoder,
            descriptors
                .device
                .create_command_encoder(&Default::default()),
        );
        let encoder_create_ns = finish_started.elapsed().as_nanos() as u64;
        let commands = draw_encoder.finish();
        let command_finish_ns = finish_started.elapsed().as_nanos() as u64;
        let queue_started = web_time::Instant::now();
        self.flush_mesh_uploads(&descriptors.queue);
        let index = target.submit(
            &descriptors.device,
            &descriptors.queue,
            Some(commands),
            frame,
        );
        let queue_execute_ns = queue_started.elapsed().as_nanos() as u64;
        self.on_mesh_submit();
        #[cfg(not(target_arch = "wasm32"))]
        let native_after = wgpu::wgc::aoqi_timing::snapshot();
        #[cfg(not(target_arch = "wasm32"))]
        let counts_after = wgpu::wgc::aoqi_timing::counts();
        #[cfg(windows)]
        let recording_after = wgpu::hal::dx12::command_recording_stats();
        let recall_started = web_time::Instant::now();
        self.staging_belt.recall();
        self.staging_dirty = false;
        let staging_recall_ns = recall_started.elapsed().as_nanos() as u64;
        descriptors.resource_metrics.record_work(|s| {
            s.queue_submit_ns += started.elapsed().as_nanos() as u64;
            s.queue_submissions += 1;
            s.staging_finish_ns += staging_finish_ns;
            s.command_finish_ns += command_finish_ns;
            s.encoder_create_ns += encoder_create_ns;
            #[cfg(not(target_arch = "wasm32"))]
            for i in 0..s.native_submit_ns.len() { s.native_submit_ns[i] += native_after[i].saturating_sub(native_before[i]); }
            #[cfg(not(target_arch = "wasm32"))]
            for i in 0..s.native_submit_counts.len() { s.native_submit_counts[i] += counts_after[i].saturating_sub(counts_before[i]); }
            #[cfg(windows)]
            for i in 0..s.native_command_recording.len() { s.native_command_recording[i] += recording_after[i].saturating_sub(recording_before[i]); }
            s.queue_execute_ns += queue_execute_ns;
            s.staging_recall_ns += staging_recall_ns;
        });
        index
    }

    pub fn submit_direct(&mut self, descriptors: &Descriptors) -> SubmissionIndex {
        let started = web_time::Instant::now();
        self.draws_since_flush = 0;
        self.small_upload_slots = 0;
        self.staging_belt.finish();
        let staging_finish_ns = started.elapsed().as_nanos() as u64;
        #[cfg(not(target_arch = "wasm32"))]
        let native_before = wgpu::wgc::aoqi_timing::snapshot();
        #[cfg(not(target_arch = "wasm32"))]
        let counts_before = wgpu::wgc::aoqi_timing::counts();
        #[cfg(windows)]
        let recording_before = wgpu::hal::dx12::command_recording_stats();
        let finish_started = web_time::Instant::now();
        let draw_encoder = std::mem::replace(
            &mut self.command_encoder,
            descriptors
                .device
                .create_command_encoder(&Default::default()),
        );
        let encoder_create_ns = finish_started.elapsed().as_nanos() as u64;
        let commands = draw_encoder.finish();
        let command_finish_ns = finish_started.elapsed().as_nanos() as u64;
        let queue_started = web_time::Instant::now();
        self.flush_mesh_uploads(&descriptors.queue);
        let index = descriptors.queue.submit(Some(commands));
        let queue_execute_ns = queue_started.elapsed().as_nanos() as u64;
        self.on_mesh_submit();
        #[cfg(not(target_arch = "wasm32"))]
        let native_after = wgpu::wgc::aoqi_timing::snapshot();
        #[cfg(not(target_arch = "wasm32"))]
        let counts_after = wgpu::wgc::aoqi_timing::counts();
        #[cfg(windows)]
        let recording_after = wgpu::hal::dx12::command_recording_stats();
        let recall_started = web_time::Instant::now();
        self.staging_belt.recall();
        self.staging_dirty = false;
        let staging_recall_ns = recall_started.elapsed().as_nanos() as u64;
        descriptors.resource_metrics.record_work(|s| {
            s.queue_submit_ns += started.elapsed().as_nanos() as u64;
            s.queue_submissions += 1;
            s.direct_submissions += 1;
            s.staging_finish_ns += staging_finish_ns;
            s.command_finish_ns += command_finish_ns;
            s.encoder_create_ns += encoder_create_ns;
            #[cfg(not(target_arch = "wasm32"))]
            for i in 0..s.native_submit_ns.len() { s.native_submit_ns[i] += native_after[i].saturating_sub(native_before[i]); }
            #[cfg(not(target_arch = "wasm32"))]
            for i in 0..s.native_submit_counts.len() { s.native_submit_counts[i] += counts_after[i].saturating_sub(counts_before[i]); }
            #[cfg(windows)]
            for i in 0..s.native_command_recording.len() { s.native_command_recording[i] += recording_after[i].saturating_sub(recording_before[i]); }
            s.queue_execute_ns += queue_execute_ns;
            s.staging_recall_ns += staging_recall_ns;
        });
        index
    }

    pub fn maybe_flush(&mut self, descriptors: &Descriptors) {
        // [NA] This is kind of a hack.
        // If we do "too much" during one frame, the submission ends up being way too large and goes OutOfMemory.
        // What it is that we're OOMing on is likely buffers and temporary textures and such from render_offscreen
        // Hard to track that though... so let's just flush it out if we do more than X draws per frame
        self.draws_since_flush += 1;

        if self.draws_since_flush > Self::MAX_DRAWS_PER_FLUSH {
            self.submit_direct(descriptors);
        }
    }
}
