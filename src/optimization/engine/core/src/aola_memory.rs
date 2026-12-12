//! Process-independent Windows commit pressure. Physical residency is a separate quantity.
use std::sync::atomic::{AtomicU64, Ordering};

const MIB: u64 = 1 << 20;
static DECODE_DEFERRALS: AtomicU64 = AtomicU64::new(0);
static LAST_DENIED_BYTES: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug)]
pub struct Commit {
    pub used: u64,
    pub limit: u64,
}

impl Commit {
    pub fn available(self) -> u64 {
        self.limit.saturating_sub(self.used)
    }

    pub(crate) fn pressure(self, previous: bool) -> bool {
        self.available() < if previous { 1536 * MIB } else { 1024 * MIB }
    }

    // Leave room for the VM, the next frame and unrelated processes.
    pub(crate) fn admits(self, bytes: u64) -> bool {
        self.available() >= bytes.saturating_add(256 * MIB)
    }
}

pub fn system_commit() -> Option<Commit> {
    #[cfg(all(windows, target_arch = "x86_64"))]
    if ruffle_render::backend::aola_long_run_maintenance() {
        use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
        let mut info = PERFORMANCE_INFORMATION::default();
        // SAFETY: info is writable and sized for the documented structure.
        if unsafe { K32GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) } != 0
            && info.CommitLimit != 0 && info.PageSize != 0
        {
            return Some(Commit {
                used: (info.CommitTotal * info.PageSize) as u64,
                limit: (info.CommitLimit * info.PageSize) as u64,
            });
        }
    }
    None
}

pub(crate) fn decode_budget(budget: u64, bytes: u64, sample: Option<Commit>) -> u64 {
    // Constrain the entire in-flight pool so concurrent workers cannot spend the same headroom.
    let Some(sample) = sample else { return budget };
    let limit = budget.min(sample.available().saturating_sub(256 * MIB));
    if limit < bytes {
        DECODE_DEFERRALS.fetch_add(1, Ordering::Relaxed);
        LAST_DENIED_BYTES.store(bytes, Ordering::Relaxed);
    }
    limit
}

pub fn decode_deferrals() -> (u64, u64) {
    (DECODE_DEFERRALS.load(Ordering::Relaxed), LAST_DENIED_BYTES.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aola_commit_limits_only_new_work_and_recovers_with_hysteresis() {
        let sample = |free: u64| Commit { limit: 4096 * MIB, used: (4096 - free) * MIB };
        assert!(sample(900).pressure(false));
        assert!(!sample(1100).pressure(false));
        assert!(sample(1100).pressure(true));
        assert!(!sample(1536).pressure(true));
        assert!(!sample(400).admits(160 * MIB));
        assert!(sample(416).admits(160 * MIB));
        assert_eq!(decode_budget(192 * MIB, 64 * MIB, Some(sample(352))), 96 * MIB);
        assert_eq!(decode_budget(192 * MIB, 64 * MIB, None), 192 * MIB);
        assert_eq!(Commit {used: 3, limit: 1}.available(), 0);
    }
}
