use crate::Descriptors;
use crate::mesh_pool::RETIRE_LATENCY_SUBMISSIONS;
use crate::resource_metrics::{ResourceKind, ResourceLease, allocation_bytes};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, Weak};

pub(crate) const GRADIENT_SIZE: usize = 256;
const ROW_BYTES: usize = GRADIENT_SIZE * 4;
type Ramp = [u8; ROW_BYTES];

#[derive(Debug)]
struct Page {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    lease: Arc<ResourceLease>,
    free: Vec<u8>,
}

impl Page {
    fn new(descriptors: &Descriptors) -> Self {
        let started = web_time::Instant::now();
        let texture = descriptors.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Gradient atlas"),
            size: wgpu::Extent3d {
                width: GRADIENT_SIZE as u32,
                height: GRADIENT_SIZE as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let bytes = (ROW_BYTES * GRADIENT_SIZE) as u64;
        let allocated = allocation_bytes(&descriptors.device, &texture, bytes);
        let lease = descriptors.resource_metrics.texture_lease(
            ResourceKind::GradientTexture, bytes, allocated, started.elapsed(),
        );
        Self { texture, view, lease: Arc::new(lease), free: (0..=u8::MAX).rev().collect() }
    }
}

#[derive(Debug)]
struct Upload {
    page: usize,
    first: u32,
    bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct Atlas {
    pages: Vec<Option<Page>>,
    rows: HashMap<Arc<Ramp>, Weak<GradientRowLease>>,
    pending: Option<Upload>,
    // (first reusable main submission, page, row). A mipmap submission
    // doesn't cover draws still in the renderer's command encoder.
    retired: VecDeque<(u64, usize, u8)>,
    submitted: u64,
}

impl Atlas {
    fn flush(&mut self, queue: &wgpu::Queue) {
        let Some(upload) = self.pending.take() else { return };
        let texture = &self.pages[upload.page].as_ref().unwrap().texture;
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: upload.first, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &upload.bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ROW_BYTES as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: GRADIENT_SIZE as u32,
                height: (upload.bytes.len() / ROW_BYTES) as u32,
                depth_or_array_layers: 1,
            },
        );
    }

    fn reclaim(&mut self) {
        while let Some(&(due, id, row)) = self.retired.front() {
            if due > self.submitted { break; }
            self.retired.pop_front();
            let slot = &mut self.pages[id];
            let page = slot.as_mut().unwrap();
            page.free.push(row);
            if page.free.len() == GRADIENT_SIZE {
                *slot = None;
            }
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct GradientAtlas(Arc<Mutex<Atlas>>);

impl GradientAtlas {
    pub fn allocate(&self, descriptors: &Descriptors, colors: Ramp) -> Arc<GradientRowLease> {
        let mut atlas = self.0.lock().unwrap();
        if let Some(row) = atlas.rows.get(&colors).and_then(Weak::upgrade) {
            return row;
        }

        let id = atlas.pages.iter().position(|p| p.as_ref().is_some_and(|p| !p.free.is_empty()))
            .unwrap_or_else(|| {
                let id = atlas.pages.iter().position(Option::is_none).unwrap_or(atlas.pages.len());
                if id == atlas.pages.len() { atlas.pages.push(None); }
                atlas.pages[id] = Some(Page::new(descriptors));
                id
            });
        let page = atlas.pages[id].as_mut().unwrap();
        let row = page.free.pop().unwrap();
        let colors = Arc::new(colors);
        let lease = Arc::new(GradientRowLease {
            atlas: self.0.clone(), page: id, row, colors: colors.clone(),
            view: page.view.clone(), resource: page.lease.clone(),
        });

        if atlas.pending.as_ref().is_some_and(|u| {
            u.page != id || u.first as usize + u.bytes.len() / ROW_BYTES != row as usize
        }) {
            atlas.flush(&descriptors.queue);
        }
        atlas.pending.get_or_insert_with(|| Upload {
            page: id, first: u32::from(row), bytes: Vec::new(),
        }).bytes.extend_from_slice(colors.as_ref());
        atlas.rows.insert(colors, Arc::downgrade(&lease));
        lease
    }

    pub fn flush_upload(&self, queue: &wgpu::Queue) {
        self.0.lock().unwrap().flush(queue);
    }

    pub fn on_queue_submit(&self) {
        let mut atlas = self.0.lock().unwrap();
        debug_assert!(atlas.pending.is_none());
        atlas.submitted += 1;
        atlas.reclaim();
    }

    pub fn reclaim_retired(&self) {
        let mut atlas = self.0.lock().unwrap();
        atlas.reclaim();
        atlas.rows.retain(|_, weak| weak.strong_count() != 0);
    }

    #[cfg(all(test, windows))]
    pub fn suballocations(&self) -> usize {
        let atlas = self.0.lock().unwrap();
        atlas.pages.iter().flatten().map(|p| GRADIENT_SIZE - p.free.len()).sum::<usize>()
            - atlas.retired.len()
    }
}

#[derive(Debug)]
pub(crate) struct GradientRowLease {
    atlas: Arc<Mutex<Atlas>>,
    colors: Arc<Ramp>,
    page: usize,
    pub row: u8,
    pub view: wgpu::TextureView,
    pub resource: Arc<ResourceLease>,
}

impl Drop for GradientRowLease {
    fn drop(&mut self) {
        let mut atlas = self.atlas.lock().unwrap();
        // Another thread may already have replaced this expired weak entry.
        if atlas.rows.get(&self.colors).is_some_and(|weak| std::ptr::eq(weak.as_ptr(), self)) {
            atlas.rows.remove(&self.colors);
        }
        let due = atlas.submitted + RETIRE_LATENCY_SUBMISSIONS;
        atlas.retired.push_back((due, self.page, self.row));
    }
}

#[test]
fn gradient_uniforms_use_exact_row_centers() {
    use crate::{GradientType, GradientUniforms, TessGradient};
    assert_eq!(std::mem::size_of::<GradientUniforms>(), 32);
    assert_eq!(std::mem::offset_of!(GradientUniforms, tex_v), 16);
    for row in 0..=u8::MAX {
        let uniforms = GradientUniforms::new(TessGradient {
            gradient_type: GradientType::Linear,
            repeat_mode: swf::GradientSpread::Pad,
            focal_point: swf::Fixed8::ZERO,
            interpolation: swf::GradientInterpolation::Rgb,
            records: Vec::new(),
        }, row);
        assert_eq!(uniforms.tex_v * 256.0 - 0.5, f32::from(row));
    }
}
