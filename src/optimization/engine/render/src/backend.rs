pub mod null;

use crate::bitmap::{Bitmap, BitmapCacheHandle, BitmapHandle, BitmapSource, PixelRegion, RgbaBufRead, SyncHandle};
use crate::commands::CommandList;
use crate::error::Error;
use crate::filters::Filter;
use crate::pixel_bender::{PixelBenderShader, PixelBenderShaderHandle};
use crate::pixel_bender_support::PixelBenderShaderArgument;
use crate::quality::StageQuality;
use crate::shape_utils::DistilledShape;
use ruffle_wstr::{FromWStr, WStr};
use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::fmt::Debug;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::Arc;
use swf::{Color, Rectangle, Twips};

/// Shared by the desktop resource pools and audio mixer. Read once per process.
pub fn aola_long_run_maintenance() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("AOLA_LONG_RUN_MAINTENANCE").as_deref() == Ok("1"))
}

/// Number of levels in a 2D texture, including level zero.
pub fn mip_level_count(width: u32, height: u32, max_levels: u32) -> u32 {
    max_levels.clamp(1, width.max(height).max(1).ilog2() + 1)
}

/// RGBA8 texel storage, before native allocation alignment.
pub fn mip_chain_bytes(mut width: u32, mut height: u32, levels: u32) -> u64 {
    let mut bytes = 0;
    for _ in 0..levels {
        bytes += u64::from(width) * u64::from(height) * 4;
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    bytes
}

pub struct BitmapCacheEntry {
    pub handle: BitmapHandle,
    pub commands: CommandList,
    pub clear: Color,
    pub filters: Vec<Filter>,
}

/// Logical resource-owner accounting, using descriptor byte estimates. Not
/// driver residency: submitted GPU commands may retain retired allocations.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderResourceCategoryStats {
    /// Native allocation requirements when available, descriptor fallback otherwise; not residency.
    pub live_allocation_bytes: u64,
    pub peak_allocation_bytes: u64,
    pub created_allocation_bytes: u64,
    pub released_allocation_bytes: u64,
    pub live_wrapper_count: u64,
    pub binding_references: u64,
    pub binding_only_allocation_bytes: u64,
    pub live_count: u64,
    pub live_estimated_bytes: u64,
    pub peak_count: u64,
    pub peak_estimated_bytes: u64,
    pub created_count: u64,
    pub released_count: u64,
    pub created_estimated_bytes: u64,
    pub released_estimated_bytes: u64,
    pub timed_creation_count: u64,
    pub creation_cpu_ns: u64,
    pub max_creation_cpu_ns: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderWorkStats {
    pub target_acquire_ns: u64,
    pub cache_draw_ns: u64,
    /// Subset of cache_draw_ns, not an additional stage.
    pub cache_filter_ns: u64,
    pub main_draw_ns: u64,
    /// Includes submissions from offscreen work too; overlaps enclosing stages.
    pub queue_submit_ns: u64,
    pub command_finish_ns: u64,
    /// Parts of finish/execute; do not add again to queue_submit_ns.
    pub encoder_create_ns: u64,
    pub native_submit_ns: [u64; 29],
    pub native_submit_counts: [u64; 19],
    /// DX12 reset/create/name/state CPU ns, then reset/create call counts.
    pub native_command_recording: [u64; 6],
    pub pool_pressure_candidates: u64,
    pub queue_execute_ns: u64,
    pub staging_finish_ns: u64,
    pub staging_recall_ns: u64,
    pub filter_calls: [u64; 9],
    pub filter_ns: [u64; 9],
    /// MSAA color, single-sample color, stencil, other temporary allocations.
    pub temporary_created: [u64; 4],
    pub temporary_creation_ns: [u64; 4],
    pub temporary_created_texels: [u64; 4],
    pub temporary_created_bytes: [u64; 4],
    /// Request area bins: <=64^2, <=256^2, <=512^2, <1200*700, remaining.
    pub temporary_size_requests: [u64; 5],
    /// Request misses by temporary_created kind and temporary_size_requests area.
    pub temporary_pool_missing_bucket: [[u64; 5]; 4],
    pub temporary_pool_empty_bucket: [[u64; 5]; 4],
    pub blend_targets: u64,
    pub bounded_blend_targets: u64,
    pub blend_full_pixels: u64,
    pub blend_target_pixels: u64,
    pub blend_padded_targets: u64,
    pub blend_padding_pixels: u64,
    pub blend_parent_copy_pixels: u64,
    pub filter_uniform_cache_hits: u64,
    pub filter_uniform_cache_misses: u64,
    pub filter_uniform_cache_evictions: u64,
    pub filter_uniform_uploads: u64,
    pub filter_uniform_prepare_ns: u64,
    pub filter_bind_group_ns: u64,
    pub filter_bind_group_reuses: u64,
    pub filter_pass_encode_ns: u64,
    pub blur_passes: u64,
    pub fused_glow_passes: u64,
    pub glow_static_vertex_draws: u64,
    pub glow_vertex_uploads: u64,
    pub full_texture_filter_quads: u64,
    pub cropped_filter_vertex_uploads: u64,
    pub cleanup_ns: u64,
    pub cache_lookup_ns: u64,
    pub temporary_pool_lookup_ns: u64,
    pub mesh_registration_ns: u64,
    pub cached_surfaces: u64,
    pub filter_passes: u64,
    pub glow_cache_native_copies: u64,
    pub glow_cache_direct_outputs: u64,
    pub surface_passes: u64,
    pub draw_commands: u64,
    pub queue_submissions: u64,
    pub direct_submissions: u64,
    pub small_upload_submissions_skipped: u64,
    pub cache_entries_examined: u64,
    pub direct_bitmap_blends: u64,
    /// Multi-bitmap groups composited without an intermediate surface.
    pub direct_bitmap_groups: u64,
}

/// Current mesh storage. Slab bytes are already charged to mesh_vertex_buffer.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshPoolStats {
    pub slab_count: u64,
    pub slab_allocation_bytes: u64,
    pub slab_used_bytes: u64,
    pub suballocations: u64,
    pub retired_slices: u64,
    pub dedicated_count: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RenderResourceStats {
    /// Registered bitmap textures, including their retained binding caches.
    pub uploaded_bitmap: RenderResourceCategoryStats,
    /// Empty BitmapData/offscreen textures; not subject to the optional cache budget.
    pub offscreen_bitmap: RenderResourceCategoryStats,
    pub bitmap_cache: RenderResourceCategoryStats,
    /// Renderer temporary textures, including checked-out and idle pool items.
    pub temporary_texture: RenderResourceCategoryStats,
    /// Renderer readback pool, including checked-out and idle buffer items.
    pub readback_buffer: RenderResourceCategoryStats,
    /// Mesh owner count; bytes are charged to its individual resources below.
    pub mesh: RenderResourceCategoryStats,
    pub mesh_pool: MeshPoolStats,
    pub mesh_vertex_buffer: RenderResourceCategoryStats,
    pub mesh_index_buffer: RenderResourceCategoryStats,
    pub mesh_uniform_buffer: RenderResourceCategoryStats,
    pub gradient_texture: RenderResourceCategoryStats,
    pub cache_budget_rejected_count: u64,
    pub cache_budget_rejected_estimated_bytes: u64,
    pub cache_allocation_failed_count: u64,
    pub cache_allocation_failed_estimated_bytes: u64,
    pub temporary_pool_hits: u64,
    pub temporary_pool_misses: u64,
    pub temporary_pool_pressure_evictions: u64,
    pub temporary_pool_return_rejections: u64,
    pub temporary_pool_probation_rejections: u64,
    pub temporary_pool_recurrent_misses: u64,
    pub temporary_pool_idle_limit_bytes: u64,
    pub temporary_pool_idle_allocation_bytes: u64,
    pub temporary_pool_idle_count: u64,
    pub temporary_pool_buckets: u64,
    pub cache_pressure_evictions: u64,
    pub cache_idle_evictions: u64,
    pub cache_reserved_bytes: u64,
    pub work: RenderWorkStats,
}

/// Native backend counters include resources outside the bitmap owner ledger.
/// Byte counters are backend estimates; DXGI usage/budget are a separate measure.
#[derive(Clone, Copy, Debug, Default)]
pub struct RenderDriverStats {
    /// DX12 allocation requirements until HAL retirement, not residency.
    pub native_buffers: Option<RenderResourceCategoryStats>,
    pub native_copy_buffers: Option<RenderResourceCategoryStats>,
    pub native_sampler_buffers: Option<RenderResourceCategoryStats>,
    pub native_textures: Option<RenderResourceCategoryStats>,
    pub buffers: i64,
    pub textures: i64,
    pub texture_views: i64,
    pub bind_groups: i64,
    pub command_encoders: i64,
    pub buffer_bytes: i64,
    pub texture_bytes: i64,
    pub local_usage: Option<u64>,
    pub local_budget: Option<u64>,
    pub non_local_usage: Option<u64>,
    pub non_local_budget: Option<u64>,
}

pub trait RenderBackend: Any {
    fn textured_mesh_limits(&self) -> Option<crate::commands::TexturedMeshLimits> {
        None
    }
    fn resource_stats(&self) -> Option<RenderResourceStats> { None }
    /// Release regenerable, idle resources without changing the live render target.
    fn trim_idle_caches(&mut self) {}
    fn driver_stats(&self) -> Option<RenderDriverStats> { None }
    fn viewport_dimensions(&self) -> ViewportDimensions;
    // Do not call this method directly - use `player.set_viewport_dimensions`,
    // which will ensure that the stage is properly updated as well.
    fn set_viewport_dimensions(&mut self, dimensions: ViewportDimensions);
    fn register_shape(
        &mut self,
        shape: DistilledShape,
        bitmap_source: &dyn BitmapSource,
    ) -> ShapeHandle;

    fn register_shape_with_scale(
        &mut self,
        shape: DistilledShape,
        bitmap_source: &dyn BitmapSource,
        _scale: f32,
    ) -> ShapeHandle {
        // Default implementation ignores scale
        self.register_shape(shape, bitmap_source)
    }

    fn render_offscreen(
        &mut self,
        handle: BitmapHandle,
        commands: CommandList,
        quality: StageQuality,
        bounds: PixelRegion,
    ) -> Option<Box<dyn SyncHandle>>;

    /// Applies the given filter with a `BitmapHandle` source onto a destination `BitmapHandle`.
    /// The `destination_rect` must be calculated by the caller and is assumed to be correct.
    /// Both `source_rect` and `destination_rect` must be valid (`BoundingBox::valid`).
    /// `source` may equal `destination`, in which case a temporary buffer is used internally.
    ///
    /// Returns None if the backend does not support this filter.
    fn apply_filter(
        &mut self,
        _source: BitmapHandle,
        _source_point: (u32, u32),
        _source_size: (u32, u32),
        _destination: BitmapHandle,
        _dest_point: (i32, i32),
        _filter: Filter,
    ) -> Option<Box<dyn SyncHandle>> {
        None
    }

    fn is_filter_supported(&self, _filter: &Filter) -> bool {
        false
    }

    fn is_offscreen_supported(&self) -> bool {
        false
    }

    fn submit_frame(
        &mut self,
        clear: swf::Color,
        commands: CommandList,
        cache_entries: Vec<BitmapCacheEntry>,
    );

    fn create_empty_texture(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<BitmapHandle, Error>;

    /// Optional, regenerable display cache. On failure the caller must render
    /// normal commands instead; this must not be used for real BitmapData.
    fn create_bitmap_cache_texture(
        &mut self,
        width: NonZeroU32,
        height: NonZeroU32,
    ) -> Result<Arc<BitmapCacheHandle>, Error> {
        self.create_empty_texture(width, height).map(BitmapCacheHandle::new)
    }

    fn register_bitmap(&mut self, bitmap: Bitmap<'_>) -> Result<BitmapHandle, Error>;

    /// RGBA8 texel bytes that register_bitmap_mipmapped will allocate, before device alignment.
    fn mipmapped_bitmap_bytes(&self, width: u32, height: u32, _max_mip_levels: u32) -> u64 {
        u64::from(width) * u64::from(height) * 4
    }

    fn register_bitmap_mipmapped(
        &mut self,
        bitmap: Bitmap<'_>,
        _max_mip_levels: u32,
    ) -> Result<BitmapHandle, Error> {
        self.register_bitmap(bitmap)
    }
    fn update_texture(
        &mut self,
        handle: &BitmapHandle,
        bitmap: Bitmap<'_>,
        region: PixelRegion,
    ) -> Result<(), Error>;

    fn create_context3d(&mut self, profile: Context3DProfile) -> Result<Box<dyn Context3D>, Error>;

    fn debug_info(&self) -> Cow<'static, str>;
    /// An internal name that is used to identify the render-backend.
    fn name(&self) -> &'static str;

    fn set_quality(&mut self, quality: StageQuality);

    fn compile_pixelbender_shader(
        &mut self,
        shader: PixelBenderShader,
    ) -> Result<PixelBenderShaderHandle, Error>;

    fn run_pixelbender_shader(
        &mut self,
        handle: PixelBenderShaderHandle,
        arguments: &[PixelBenderShaderArgument],
        target: &PixelBenderTarget,
    ) -> Result<PixelBenderOutput, Error>;

    fn resolve_sync_handle(
        &mut self,
        handle: Box<dyn SyncHandle>,
        with_rgba: RgbaBufRead,
    ) -> Result<(), Error>;
}

pub enum PixelBenderTarget {
    // The shader will write to the provided bitmap texture,
    // producing a `PixelBenderOutput::Bitmap` with the corresponding
    // `SyncHandle`
    Bitmap(BitmapHandle),
    // The shader will write to a temporary texture, which will then
    // be immediately read back as bytes (in `PixelBenderOutput::Bytes`)
    Bytes { width: u32, height: u32 },
}

pub enum PixelBenderOutput {
    Bitmap(Box<dyn SyncHandle>),
    Bytes(Vec<u8>),
}

pub trait IndexBuffer: Any {}
pub trait VertexBuffer: Any {}

pub trait ShaderModule: Any {}

pub trait Texture: Any + Debug {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
}

pub trait RawTexture: Any + Debug {
    fn equals(&self, other: &dyn RawTexture) -> bool;
}

#[cfg(feature = "wgpu")]
impl RawTexture for wgpu::Texture {
    fn equals(&self, other: &dyn RawTexture) -> bool {
        if let Some(other_texture) = (other as &dyn Any).downcast_ref::<wgpu::Texture>() {
            std::ptr::eq(self, other_texture)
        } else {
            false
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub enum Context3DTextureFormat {
    Bgra,
    BgraPacked,
    BgrPacked,
    Compressed,
    CompressedAlpha,
    RgbaHalfFloat,
}

impl FromWStr for Context3DTextureFormat {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"bgra" {
            Ok(Context3DTextureFormat::Bgra)
        } else if s == b"bgraPacked4444" {
            Ok(Context3DTextureFormat::BgraPacked)
        } else if s == b"bgrPacked565" {
            Ok(Context3DTextureFormat::BgrPacked)
        } else if s == b"compressed" {
            Ok(Context3DTextureFormat::Compressed)
        } else if s == b"compressedAlpha" {
            Ok(Context3DTextureFormat::CompressedAlpha)
        } else if s == b"rgbaHalfFloat" {
            Ok(Context3DTextureFormat::RgbaHalfFloat)
        } else {
            Err(())
        }
    }
}

#[derive(Debug, Copy, Clone)]
pub enum Context3DBlendFactor {
    DestinationAlpha,
    DestinationColor,
    One,
    OneMinusDestinationAlpha,
    OneMinusDestinationColor,
    OneMinusSourceAlpha,
    OneMinusSourceColor,
    SourceAlpha,
    SourceColor,
    Zero,
}

impl FromWStr for Context3DBlendFactor {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"destinationAlpha" {
            Ok(Context3DBlendFactor::DestinationAlpha)
        } else if s == b"destinationColor" {
            Ok(Context3DBlendFactor::DestinationColor)
        } else if s == b"one" {
            Ok(Context3DBlendFactor::One)
        } else if s == b"oneMinusDestinationAlpha" {
            Ok(Context3DBlendFactor::OneMinusDestinationAlpha)
        } else if s == b"oneMinusDestinationColor" {
            Ok(Context3DBlendFactor::OneMinusDestinationColor)
        } else if s == b"oneMinusSourceAlpha" {
            Ok(Context3DBlendFactor::OneMinusSourceAlpha)
        } else if s == b"oneMinusSourceColor" {
            Ok(Context3DBlendFactor::OneMinusSourceColor)
        } else if s == b"sourceAlpha" {
            Ok(Context3DBlendFactor::SourceAlpha)
        } else if s == b"sourceColor" {
            Ok(Context3DBlendFactor::SourceColor)
        } else if s == b"zero" {
            Ok(Context3DBlendFactor::Zero)
        } else {
            Err(())
        }
    }
}

pub enum BufferUsage {
    DynamicDraw,
    StaticDraw,
}

pub enum ProgramType {
    Vertex,
    Fragment,
}

impl FromWStr for ProgramType {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"vertex" {
            Ok(ProgramType::Vertex)
        } else if s == b"fragment" {
            Ok(ProgramType::Fragment)
        } else {
            Err(())
        }
    }
}

pub trait Context3D: Any {
    fn profile(&self) -> Context3DProfile;
    // The BitmapHandle for the texture we're rendering to
    fn bitmap_handle(&self) -> BitmapHandle;
    // Whether or not we should actually render the texture
    // as part of stage rendering
    fn should_render(&self) -> bool;

    // Get a 'disposed' handle - this is what we store in all IndexBuffer3D
    // objects after dispose() has been called.
    fn disposed_index_buffer_handle(&self) -> Rc<dyn IndexBuffer>;

    // Get a 'disposed' handle - this is what we store in all VertexBuffer3D
    // objects after dispose() has been called.
    fn disposed_vertex_buffer_handle(&self) -> Rc<dyn VertexBuffer>;

    fn create_index_buffer(&mut self, usage: BufferUsage, num_indices: u32)
    -> Box<dyn IndexBuffer>;
    fn create_vertex_buffer(
        &mut self,
        usage: BufferUsage,
        num_vertices: u32,
        data_32_per_vertex: u8,
    ) -> Rc<dyn VertexBuffer>;

    fn create_texture(
        &mut self,
        width: u32,
        height: u32,
        format: Context3DTextureFormat,
        optimize_for_render_to_texture: bool,
        streaming_levels: u32,
    ) -> Result<Rc<dyn Texture>, Error>;
    fn create_cube_texture(
        &mut self,
        size: u32,
        format: Context3DTextureFormat,
        optimize_for_render_to_texture: bool,
        streaming_levels: u32,
    ) -> Result<Rc<dyn Texture>, Error>;

    fn upload_shaders(
        &mut self,
        module: &RefCell<Option<Rc<dyn ShaderModule>>>,
        vertex_shader_agal: Vec<u8>,
        fragment_shader_agal: Vec<u8>,
    ) -> Result<(), naga_agal::AgalError>;

    fn process_command(&mut self, command: Context3DCommand<'_>);

    fn present(&mut self);
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DVertexBufferFormat {
    Float1,
    Float2,
    Float3,
    Float4,
    Bytes4,
}

impl FromWStr for Context3DVertexBufferFormat {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"float1" {
            Ok(Context3DVertexBufferFormat::Float1)
        } else if s == b"float2" {
            Ok(Context3DVertexBufferFormat::Float2)
        } else if s == b"float3" {
            Ok(Context3DVertexBufferFormat::Float3)
        } else if s == b"float4" {
            Ok(Context3DVertexBufferFormat::Float4)
        } else if s == b"bytes4" {
            Ok(Context3DVertexBufferFormat::Bytes4)
        } else {
            Err(())
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DTriangleFace {
    None,
    Back,
    Front,
    FrontAndBack,
}

impl FromWStr for Context3DTriangleFace {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"none" {
            Ok(Context3DTriangleFace::None)
        } else if s == b"back" {
            Ok(Context3DTriangleFace::Back)
        } else if s == b"front" {
            Ok(Context3DTriangleFace::Front)
        } else if s == b"frontAndBack" {
            Ok(Context3DTriangleFace::FrontAndBack)
        } else {
            Err(())
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DProfile {
    Baseline,
    BaselineConstrained,
    BaselineExtended,
    Standard,
    StandardConstrained,
    StandardExtended,
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DCompareMode {
    Never,
    Less,
    Equal,
    LessEqual,
    Greater,
    NotEqual,
    GreaterEqual,
    Always,
}

impl FromWStr for Context3DCompareMode {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"never" {
            Ok(Context3DCompareMode::Never)
        } else if s == b"less" {
            Ok(Context3DCompareMode::Less)
        } else if s == b"equal" {
            Ok(Context3DCompareMode::Equal)
        } else if s == b"lessEqual" {
            Ok(Context3DCompareMode::LessEqual)
        } else if s == b"greater" {
            Ok(Context3DCompareMode::Greater)
        } else if s == b"notEqual" {
            Ok(Context3DCompareMode::NotEqual)
        } else if s == b"greaterEqual" {
            Ok(Context3DCompareMode::GreaterEqual)
        } else if s == b"always" {
            Ok(Context3DCompareMode::Always)
        } else {
            Err(())
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DStencilAction {
    DecrementSaturate,
    DecrementWrap,
    IncrementSaturate,
    IncrementWrap,
    Invert,
    Keep,
    Set,
    Zero,
}

impl FromWStr for Context3DStencilAction {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"decrementSaturate" {
            Ok(Context3DStencilAction::DecrementSaturate)
        } else if s == b"decrementWrap" {
            Ok(Context3DStencilAction::DecrementWrap)
        } else if s == b"incrementSaturate" {
            Ok(Context3DStencilAction::IncrementSaturate)
        } else if s == b"incrementWrap" {
            Ok(Context3DStencilAction::IncrementWrap)
        } else if s == b"invert" {
            Ok(Context3DStencilAction::Invert)
        } else if s == b"keep" {
            Ok(Context3DStencilAction::Keep)
        } else if s == b"set" {
            Ok(Context3DStencilAction::Set)
        } else if s == b"zero" {
            Ok(Context3DStencilAction::Zero)
        } else {
            Err(())
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DWrapMode {
    Clamp,
    ClampURepeatV,
    Repeat,
    RepeatUClampV,
}

impl FromWStr for Context3DWrapMode {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"clamp" {
            Ok(Context3DWrapMode::Clamp)
        } else if s == b"clamp_u_repeat_v" {
            Ok(Context3DWrapMode::ClampURepeatV)
        } else if s == b"repeat" {
            Ok(Context3DWrapMode::Repeat)
        } else if s == b"repeat_u_clamp_v" {
            Ok(Context3DWrapMode::RepeatUClampV)
        } else {
            Err(())
        }
    }
}

#[derive(Copy, Clone, Debug)]
pub enum Context3DTextureFilter {
    Anisotropic16X,
    Anisotropic2X,
    Anisotropic4X,
    Anisotropic8X,
    Linear,
    Nearest,
}

impl FromWStr for Context3DTextureFilter {
    type Err = ();

    fn from_wstr(s: &WStr) -> Result<Self, Self::Err> {
        if s == b"anisotropic16x" {
            Ok(Context3DTextureFilter::Anisotropic16X)
        } else if s == b"anisotropic2x" {
            Ok(Context3DTextureFilter::Anisotropic2X)
        } else if s == b"anisotropic4x" {
            Ok(Context3DTextureFilter::Anisotropic4X)
        } else if s == b"anisotropic8x" {
            Ok(Context3DTextureFilter::Anisotropic8X)
        } else if s == b"linear" {
            Ok(Context3DTextureFilter::Linear)
        } else if s == b"nearest" {
            Ok(Context3DTextureFilter::Nearest)
        } else {
            Err(())
        }
    }
}
pub enum Context3DCommand<'a> {
    Clear {
        red: f64,
        green: f64,
        blue: f64,
        alpha: f64,
        depth: f64,
        stencil: u32,
        mask: u32,
    },
    ConfigureBackBuffer {
        width: u32,
        height: u32,
        anti_alias: u32,
        depth_and_stencil: bool,
        wants_best_resolution: bool,
        wants_best_resolution_on_browser_zoom: bool,
    },
    SetRenderToTexture {
        texture: Rc<dyn Texture>,
        enable_depth_and_stencil: bool,
        anti_alias: u32,
        surface_selector: u32,
    },
    SetRenderToBackBuffer,

    UploadToIndexBuffer {
        buffer: &'a mut dyn IndexBuffer,
        start_offset: usize,
        data: &'a [u8],
    },

    UploadToVertexBuffer {
        buffer: Rc<dyn VertexBuffer>,
        start_vertex: usize,
        data32_per_vertex: u8,
        data: &'a [u8],
    },

    DrawTriangles {
        index_buffer: &'a dyn IndexBuffer,
        first_index: usize,
        num_triangles: isize,
    },

    SetVertexBufferAt {
        index: u32,
        buffer: Option<(Rc<dyn VertexBuffer>, Context3DVertexBufferFormat)>,
        buffer_offset: u32,
    },

    SetShaders {
        module: Option<Rc<dyn ShaderModule>>,
    },
    SetProgramConstants {
        program_type: ProgramType,
        first_register: u32,
        matrix_raw_data_column_major: &'a [[u8; 4]],
    },
    SetCulling {
        face: Context3DTriangleFace,
    },
    CopyBitmapToTexture {
        source: &'a [u8],
        source_width: u32,
        source_height: u32,
        dest: Rc<dyn Texture>,
        layer: u32,
    },
    SetTextureAt {
        sampler: u32,
        texture: Option<Rc<dyn Texture>>,
        cube: bool,
    },
    SetColorMask {
        red: bool,
        green: bool,
        blue: bool,
        alpha: bool,
    },
    SetDepthTest {
        depth_mask: bool,
        pass_compare_mode: Context3DCompareMode,
    },
    SetBlendFactors {
        source_factor: Context3DBlendFactor,
        destination_factor: Context3DBlendFactor,
    },
    SetSamplerStateAt {
        sampler: u32,
        wrap: Context3DWrapMode,
        filter: Context3DTextureFilter,
    },
    SetScissorRectangle {
        rect: Option<Rectangle<Twips>>,
    },
    SetStencilActions {
        triangle_face: Context3DTriangleFace,
        compare_mode: Context3DCompareMode,
        on_both_pass: Context3DStencilAction,
        on_depth_fail: Context3DStencilAction,
        on_depth_pass_stencil_fail: Context3DStencilAction,
    },
    SetStencilReferenceValue {
        reference_value: u32,
        read_mask: u32,
        write_mask: u32,
    },
}

#[derive(Clone, Debug)]
pub struct ShapeHandle(pub Arc<dyn ShapeHandleImpl>);

pub trait ShapeHandleImpl: Any + Debug {}

#[derive(Copy, Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(deny_unknown_fields))]
pub struct ViewportDimensions {
    /// The dimensions of the stage's containing viewport.
    pub width: u32,
    pub height: u32,

    /// The scale factor of the containing viewport from standard-size pixels
    /// to device-scale pixels.
    pub scale_factor: f64,
}
