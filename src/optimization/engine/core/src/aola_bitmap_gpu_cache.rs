//! Reclaim BitmapData GPU copies whose pixels can be rebuilt from CPU memory.

use std::cell::RefCell;
use std::sync::{Arc, Mutex, Weak};

use ruffle_render::bitmap::BitmapHandle;

const MIB: u64 = 1024 * 1024;
const DEFAULT_BUDGET_MB: u64 = 256;
const EXPIRY_FRAMES: u64 = 360;
const RECENT_FRAMES: u64 = 180;
const SWEEP_EVERY: u64 = 16;

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::new(Cache::new(budget_from_env()));
}

fn budget_from_env() -> Option<u64> {
    if std::env::var("AOLA_BITMAP_GPU_CACHE").as_deref() == Ok("0") {
        return None;
    }
    let mb = std::env::var("AOLA_BITMAP_GPU_CACHE_MB")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_BUDGET_MB);
    Some(mb.saturating_mul(MIB))
}

#[derive(Clone, Debug)]
pub(crate) enum ManagedBitmapHandle {
    Unmanaged(BitmapHandle),
    Managed(Arc<Mutex<Entry>>),
}

#[derive(Debug)]
pub(crate) struct Entry {
    handle: Option<BitmapHandle>,
    estimated_bytes: u64,
    last_used_frame: u64,
    /// The GPU pixels have yet to be read back or replaced by a full CPU write.
    gpu_authoritative: bool,
}

impl ManagedBitmapHandle {
    pub(crate) fn new(handle: BitmapHandle, width: u32, height: u32) -> Self {
        CACHE.with_borrow_mut(|cache| {
            if cache.stats.budget_bytes.is_none() {
                return Self::Unmanaged(handle);
            }
            let estimated_bytes = (u64::from(width) * u64::from(height)).saturating_mul(4);
            let entry = Arc::new(Mutex::new(Entry {
                handle: Some(handle),
                estimated_bytes,
                last_used_frame: cache.frame,
                gpu_authoritative: false,
            }));
            cache.entries.push(Arc::downgrade(&entry));
            cache.stats.live_entries += 1;
            cache.stats.live_bytes = cache.stats.live_bytes.saturating_add(estimated_bytes);
            Self::Managed(entry)
        })
    }

    pub(crate) fn get(&self) -> Option<BitmapHandle> {
        match self {
            Self::Unmanaged(handle) => Some(handle.clone()),
            Self::Managed(entry) => {
                let mut entry = entry.lock().unwrap();
                let handle = entry.handle.as_ref()?.clone();
                entry.last_used_frame = CACHE.with_borrow(|cache| cache.frame);
                Some(handle)
            }
        }
    }

    pub(crate) fn set_gpu_authoritative(&self, pinned: bool) {
        if let Self::Managed(entry) = self {
            entry.lock().unwrap().gpu_authoritative = pinned;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BitmapDataGpuCacheStats {
    pub budget_bytes: Option<u64>,
    pub evicted_idle: u64,
    pub evicted_pressure: u64,
    pub live_entries: usize,
    pub live_bytes: u64,
}

struct Cache {
    frame: u64,
    entries: Vec<Weak<Mutex<Entry>>>,
    stats: BitmapDataGpuCacheStats,
}

impl Cache {
    fn new(budget_bytes: Option<u64>) -> Self {
        Self {
            frame: 0,
            entries: Vec::new(),
            stats: BitmapDataGpuCacheStats {
                budget_bytes,
                ..Default::default()
            },
        }
    }

    fn sweep(&mut self, budget: u64) {
        let over_budget = self.stats.live_bytes > budget;
        let mut pressure_candidates = Vec::new();
        let mut live_entries = 0;
        let mut live_bytes = 0_u64;
        self.entries.retain(|weak| {
            let Some(entry) = weak.upgrade() else {
                return false;
            };
            let mut cached = entry.lock().unwrap();
            let Some(handle) = &cached.handle else {
                return false;
            };
            let age = self.frame.saturating_sub(cached.last_used_frame);
            if age >= RECENT_FRAMES
                && (over_budget || age >= EXPIRY_FRAMES)
                && !cached.gpu_authoritative
                // Bitmap fills and render bindings can outlive their request for this handle.
                && Arc::strong_count(&handle.0) == 1
                && !handle.0.has_external_bindings()
            {
                if age >= EXPIRY_FRAMES {
                    cached.handle = None;
                    self.stats.evicted_idle += 1;
                    return false;
                }
                pressure_candidates.push((cached.last_used_frame, entry.clone()));
            }
            live_entries += 1;
            live_bytes = live_bytes.saturating_add(cached.estimated_bytes);
            true
        });

        if live_bytes > budget {
            pressure_candidates.sort_unstable_by_key(|(frame, _)| *frame);
            for (_, entry) in pressure_candidates {
                let mut cached = entry.lock().unwrap();
                cached.handle = None;
                self.stats.evicted_pressure += 1;
                live_entries -= 1;
                live_bytes -= cached.estimated_bytes;
                if live_bytes <= budget {
                    break;
                }
            }
        }

        self.stats.live_entries = live_entries;
        self.stats.live_bytes = live_bytes;
    }
}

pub(crate) fn begin_frame() {
    CACHE.with_borrow_mut(|cache| {
        if let Some(budget) = cache.stats.budget_bytes {
            cache.frame += 1;
            if cache.frame.is_multiple_of(SWEEP_EVERY) {
                cache.sweep(budget);
            }
        }
    });
}

/// Cache counters for the current render thread, with dropped owners pruned on the next sweep.
pub fn bitmap_data_gpu_cache_stats() -> BitmapDataGpuCacheStats {
    CACHE.with_borrow(|cache| cache.stats)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bitmap::bitmap_data::BitmapRawData;
    use ruffle_render::backend::{ViewportDimensions, null::NullRenderer};
    use ruffle_render::bitmap::BitmapHandleImpl;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[derive(Debug, Default)]
    struct Texture(Arc<AtomicBool>);

    impl BitmapHandleImpl for Texture {
        fn has_external_bindings(&self) -> bool {
            self.0.load(Ordering::Relaxed)
        }
    }

    fn init(budget: Option<u64>) {
        CACHE.with_borrow_mut(|cache| *cache = Cache::new(budget));
    }

    fn register() -> ManagedBitmapHandle {
        ManagedBitmapHandle::new(BitmapHandle(Arc::new(Texture::default())), 1, 1)
    }

    fn advance(frames: u64) {
        for _ in 0..frames {
            begin_frame();
        }
    }

    #[test]
    fn idle_sweep_releases_the_texture_and_prunes_dropped_entries() {
        init(Some(MIB));
        let cached = register();
        let texture = Arc::downgrade(&cached.get().unwrap().0);
        drop(register());

        advance(EXPIRY_FRAMES);
        assert!(texture.upgrade().is_some());
        assert_eq!(bitmap_data_gpu_cache_stats().live_entries, 1);
        advance(SWEEP_EVERY);

        assert!(cached.get().is_none());
        assert!(texture.upgrade().is_none());
        let stats = bitmap_data_gpu_cache_stats();
        assert_eq!((stats.evicted_idle, stats.evicted_pressure), (1, 0));
        assert_eq!((stats.live_entries, stats.live_bytes), (0, 0));
    }

    #[test]
    fn bitmap_data_uploads_again_after_eviction() {
        init(Some(MIB));
        let mut bitmap = BitmapRawData::new(2, 2, false, 0xff12_3456);
        let pixels = bitmap.pixels_rgba().to_vec();
        let mut renderer = NullRenderer::new(ViewportDimensions {
            width: 2,
            height: 2,
            scale_factor: 1.0,
        });

        let original = bitmap.try_bitmap_handle(&mut renderer).unwrap();
        // Model the missing texture directly: NullRenderer conservatively reports bindings.
        CACHE.with_borrow(|cache| {
            let entry = cache.entries[0].upgrade().unwrap();
            entry.lock().unwrap().handle = None;
        });

        let rebuilt = bitmap.try_bitmap_handle(&mut renderer).unwrap();
        assert_ne!(original, rebuilt);
        assert_eq!(bitmap.try_bitmap_handle(&mut renderer).unwrap(), rebuilt);
        assert_eq!(bitmap.pixels_rgba(), pixels);
        advance(SWEEP_EVERY);
        let stats = bitmap_data_gpu_cache_stats();
        assert_eq!((stats.live_entries, stats.live_bytes), (1, 16));
    }

    #[test]
    fn gpu_authoritative_texture_stays_until_unpinned() {
        init(Some(0));
        let cached = register();
        let texture = Arc::downgrade(&cached.get().unwrap().0);
        cached.set_gpu_authoritative(true);
        advance(1024);
        assert!(texture.upgrade().is_some());
        assert_eq!(bitmap_data_gpu_cache_stats().live_bytes, 4);

        cached.set_gpu_authoritative(false);
        advance(SWEEP_EVERY);
        assert!(cached.get().is_none());
        assert_eq!(bitmap_data_gpu_cache_stats().evicted_idle, 1);
    }

    #[test]
    fn pressure_evicts_least_recently_used_and_protects_recent_textures() {
        init(Some(8));
        let first = register();
        let least_recent = register();
        advance(SWEEP_EVERY);
        assert!(first.get().is_some());
        advance(RECENT_FRAMES);

        let recent = register();
        advance(SWEEP_EVERY);
        assert!(least_recent.get().is_none());
        assert!(first.get().is_some());
        assert!(recent.get().is_some());
        assert_eq!(bitmap_data_gpu_cache_stats().evicted_pressure, 1);

        let newest = register();
        advance(SWEEP_EVERY);
        assert!(newest.get().is_some());
        let stats = bitmap_data_gpu_cache_stats();
        assert_eq!((stats.evicted_pressure, stats.live_bytes), (1, 12));
    }

    #[test]
    fn shared_handles_and_backend_bindings_keep_the_same_texture() {
        init(Some(0));
        let bindings = Arc::new(AtomicBool::new(false));
        let drawing = BitmapHandle(Arc::new(Texture(bindings.clone())));
        let cached = ManagedBitmapHandle::new(drawing.clone(), 1, 1);
        advance(EXPIRY_FRAMES + SWEEP_EVERY);
        assert_eq!(bitmap_data_gpu_cache_stats().live_entries, 1);

        bindings.store(true, Ordering::Relaxed);
        drop(drawing);
        advance(SWEEP_EVERY);
        assert_eq!(bitmap_data_gpu_cache_stats().live_entries, 1);

        bindings.store(false, Ordering::Relaxed);
        advance(SWEEP_EVERY);
        assert!(cached.get().is_none());
    }

    #[test]
    fn disabled_cache_passes_the_texture_through() {
        init(None);
        let cached = register();
        assert!(matches!(cached, ManagedBitmapHandle::Unmanaged(_)));
        let original = cached.get().unwrap();
        advance(1024);
        assert_eq!(cached.get(), Some(original));
        assert_eq!(bitmap_data_gpu_cache_stats().live_entries, 0);
    }
}
