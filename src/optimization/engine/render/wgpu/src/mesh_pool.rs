use crate::Descriptors;
use crate::buffer_builder::BufferBuilder;
use crate::resource_metrics::{ResourceKind, ResourceLease};
use ruffle_render::backend::MeshPoolStats;
use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use wgpu::BufferUsages;

const SLAB_SIZE: u64 = 2 * 1024 * 1024;
const MAX_SUBALLOC_BYTES: u64 = 64 * 1024;
const SUBALLOC_ALIGN: u64 = 16;
const RETIRE_LATENCY_SUBMISSIONS: u64 = 2;

#[derive(Debug)]
struct Backing {
    buffer: wgpu::Buffer,
    lease: ResourceLease,
}

impl Backing {
    fn new(descriptors: &Descriptors, size: u64) -> Self {
        let started = web_time::Instant::now();
        let buffer = descriptors.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Shared mesh buffer"),
            size,
            usage: BufferUsages::VERTEX | BufferUsages::INDEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lease = descriptors.resource_metrics.buffer_lease(
            &descriptors.device, ResourceKind::MeshBacking, &buffer, started.elapsed(),
        );
        Self { buffer, lease }
    }
}

#[derive(Debug)]
struct Slab {
    backing: Backing,
    free: Vec<Range<u64>>,
    live_count: usize,
    used_bytes: u64,
    retired_count: usize,
}

impl Slab {
    fn allocate(&mut self, size: u64) -> Option<u64> {
        let i = self.free.iter().position(|r| r.end - r.start >= size)?;
        let offset = self.free[i].start;
        self.free[i].start += size;
        if self.free[i].is_empty() {
            self.free.remove(i);
        }
        self.live_count += 1;
        self.used_bytes += size;
        Some(offset)
    }
}

fn coalesce(free: &mut Vec<Range<u64>>, mut range: Range<u64>) {
    let i = free.partition_point(|r| r.start < range.start);
    if i < free.len() && free[i].start == range.end {
        range.end = free.remove(i).end;
    }
    if i > 0 && free[i - 1].end == range.start {
        free[i - 1].end = range.end;
    } else {
        free.insert(i, range);
    }
}

#[derive(Debug)]
struct RetiredSlice {
    slab_id: usize,
    range: Range<u64>,
    freed_at_epoch: u64,
}

// On DX12 each queue.write_buffer can itself allocate a committed staging
// buffer. Batch consecutive slices, never writing across a still-live gap.
#[derive(Debug)]
struct PendingUpload {
    slab_id: usize,
    offset: u64,
    bytes: Vec<u8>,
}

#[derive(Debug, Default)]
struct MeshBufferPoolInner {
    // Indices stay stable until the last slice, including quarantined ones, is gone.
    slabs: Vec<Option<Slab>>,
    dummy: Option<Backing>,
    pending: Option<PendingUpload>,
    retired: VecDeque<RetiredSlice>,
    dedicated_count: u64,
    last_encoder_submit: u64,
}

impl MeshBufferPoolInner {
    fn flush_upload(&mut self, queue: &wgpu::Queue) {
        if let Some(upload) = self.pending.take() {
            let slab = self.slabs[upload.slab_id].as_ref().unwrap();
            queue.write_buffer(&slab.backing.buffer, upload.offset, &upload.bytes);
        }
    }

    fn reclaim(&mut self, epoch: u64) {
        while let Some(first) = self.retired.front() {
            // A mipmap submit can advance the queue while the active encoder still
            // contains unsubmitted draws. At least one flush must cover this drop.
            if self.last_encoder_submit <= first.freed_at_epoch
                || epoch - first.freed_at_epoch < RETIRE_LATENCY_SUBMISSIONS
            {
                break;
            }
            let retired = self.retired.pop_front().unwrap();
            let slot = &mut self.slabs[retired.slab_id];
            let slab = slot.as_mut().unwrap();
            slab.retired_count -= 1;
            if slab.live_count == 0 && slab.retired_count == 0 {
                *slot = None;
            } else {
                coalesce(&mut slab.free, retired.range);
            }
        }
    }

    fn reserve(&mut self, descriptors: &Descriptors, size: u64) -> (usize, wgpu::Buffer, u64) {
        for (id, slot) in self.slabs.iter_mut().enumerate() {
            if let Some(slab) = slot
                && let Some(offset) = slab.allocate(size)
            {
                return (id, slab.backing.buffer.clone(), offset);
            }
        }
        let backing = Backing::new(descriptors, SLAB_SIZE);
        let buffer = backing.buffer.clone();
        let slab = Slab {
            backing,
            free: vec![size..SLAB_SIZE],
            live_count: 1,
            used_bytes: size,
            retired_count: 0,
        };
        let id = self.slabs.iter().position(Option::is_none).unwrap_or(self.slabs.len());
        if id == self.slabs.len() {
            self.slabs.push(None);
        }
        self.slabs[id] = Some(slab);
        (id, buffer, 0)
    }
}

/// One pool per active encoder. A second renderer sharing the device cannot
/// advance our retirement fence by flushing its own command buffers.
#[derive(Clone, Debug, Default)]
pub(crate) struct MeshBufferPool {
    inner: Arc<Mutex<MeshBufferPoolInner>>,
    submission_epoch: Arc<AtomicU64>,
}

impl MeshBufferPool {
    // Queue writes precede the submitted draws, including the first use of
    // each new mesh. Previously submitted reads are ordered on the same queue.
    pub fn flush_upload(&self, queue: &wgpu::Queue) {
        self.inner.lock().unwrap().flush_upload(queue);
    }

    pub fn on_queue_submit(&self) {
        let mut inner = self.inner.lock().unwrap();
        debug_assert!(inner.pending.is_none());
        let epoch = self.submission_epoch.fetch_add(1, Ordering::Relaxed) + 1;
        inner.last_encoder_submit = epoch;
        inner.reclaim(epoch);
    }

    pub fn on_auxiliary_submit(&self) {
        self.submission_epoch.fetch_add(1, Ordering::Relaxed);
    }

    pub fn reclaim_retired(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.reclaim(self.submission_epoch.load(Ordering::Relaxed));
    }

    pub fn allocate(&self, descriptors: &Descriptors, builder: BufferBuilder, kind: ResourceKind,
                    label: Option<String>) -> MeshBufferSlice {
        let bytes = builder.data().len() as u64;
        let size = bytes.next_multiple_of(SUBALLOC_ALIGN);
        let mut inner = self.inner.lock().unwrap();
        inner.reclaim(self.submission_epoch.load(Ordering::Relaxed));
        let (slab_id, buffer, offset, lease) = if bytes == 0 {
            let dummy = inner.dummy.get_or_insert_with(|| Backing::new(descriptors, 64));
            (None, dummy.buffer.clone(), 0, descriptors.resource_metrics.mesh_slice_lease(kind, 0))
        } else if size > MAX_SUBALLOC_BYTES {
            inner.dedicated_count += 1;
            drop(inner);
            let usage = match kind {
                ResourceKind::MeshVertexBuffer => BufferUsages::VERTEX,
                ResourceKind::MeshIndexBuffer => BufferUsages::INDEX,
                _ => unreachable!(),
            };
            let started = web_time::Instant::now();
            let buffer = builder.finish(&descriptors.device, label, usage);
            let lease = descriptors.resource_metrics.buffer_lease(
                &descriptors.device, kind, &buffer, started.elapsed(),
            );
            (None, buffer, 0, lease)
        } else {
            let (id, buffer, offset) = inner.reserve(descriptors, size);
            if inner.pending.as_ref().is_some_and(|p| {
                p.slab_id != id || p.offset + p.bytes.len() as u64 != offset
            }) {
                inner.flush_upload(&descriptors.queue);
            }
            let upload = inner.pending.get_or_insert_with(|| PendingUpload {
                slab_id: id, offset, bytes: Vec::new(),
            });
            let end = upload.bytes.len() + size as usize;
            upload.bytes.extend_from_slice(builder.data());
            upload.bytes.resize(end, 0);
            drop(inner);
            (Some(id), buffer, offset, descriptors.resource_metrics.mesh_slice_lease(kind, bytes))
        };
        MeshBufferSlice { buffer, offset, size, slab_id, pool: self.clone(), _lease: lease }
    }

    pub fn stats(&self) -> MeshPoolStats {
        let inner = self.inner.lock().unwrap();
        let mut stats = MeshPoolStats {
            dedicated_count: inner.dedicated_count,
            retired_slices: inner.retired.len() as u64,
            ..Default::default()
        };
        for slab in inner.slabs.iter().flatten() {
            stats.slab_count += 1;
            stats.slab_allocation_bytes += slab.backing.lease.allocation_bytes;
            stats.slab_used_bytes += slab.used_bytes;
            stats.suballocations += slab.live_count as u64;
        }
        stats
    }
}

#[derive(Debug)]
pub(crate) struct MeshBufferSlice {
    buffer: wgpu::Buffer,
    pub(crate) offset: u64,
    size: u64,
    slab_id: Option<usize>,
    pool: MeshBufferPool,
    _lease: ResourceLease,
}

impl MeshBufferSlice {
    pub fn slice(&self, range: Range<u64>) -> wgpu::BufferSlice<'_> {
        debug_assert!(range.end <= self.size);
        self.buffer.slice(self.offset + range.start..self.offset + range.end)
    }
}

impl Drop for MeshBufferSlice {
    fn drop(&mut self) {
        let mut inner = self.pool.inner.lock().unwrap();
        if let Some(slab_id) = self.slab_id {
            let slab = inner.slabs[slab_id].as_mut().unwrap();
            slab.live_count -= 1;
            slab.used_bytes -= self.size;
            slab.retired_count += 1;
            inner.retired.push_back(RetiredSlice {
                slab_id,
                range: self.offset..self.offset + self.size,
                freed_at_epoch: self.pool.submission_epoch.load(Ordering::Relaxed),
            });
        } else if self.size != 0 {
            inner.dedicated_count -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_adjacent_ranges_in_both_directions() {
        let mut free = Vec::new();
        for range in [64..80, 0..16, 48..64, 16..32, 32..48] {
            coalesce(&mut free, range);
        }
        assert_eq!(free, [0..80]);
    }
}
