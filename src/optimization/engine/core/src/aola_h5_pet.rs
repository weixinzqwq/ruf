//! The request generation is published atomically with the effective toggle.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

// Bit zero publishes effective enablement in the same atomic word as its epoch.
static TOGGLE_EPOCH: AtomicU64 = AtomicU64::new(0);
static VISUAL_INVALIDATE_EPOCH: AtomicU64 = AtomicU64::new(0);
static MORPH_RULE_EPOCH: AtomicU64 = AtomicU64::new(0);
static BATTLE_SESSION_EPOCH: AtomicU64 = AtomicU64::new(0);
pub(crate) static PENDING_CLEAR_ALL_GPU: AtomicBool = AtomicBool::new(false);
pub(crate) static PENDING_TRIM_BATTLE_GPU: AtomicBool = AtomicBool::new(false);

pub fn invalidate_visuals() {
    VISUAL_INVALIDATE_EPOCH.fetch_add(1, Ordering::AcqRel);
    wake();
}

pub fn visual_epoch() -> u64 {
    VISUAL_INVALIDATE_EPOCH.load(Ordering::Acquire)
}

pub fn bump_morph_epoch() {
    MORPH_RULE_EPOCH.fetch_add(1, Ordering::AcqRel);
    invalidate_visuals();
}

pub fn on_battle_enter() {
    BATTLE_SESSION_EPOCH.fetch_add(1, Ordering::AcqRel);
    invalidate_visuals();
}

pub fn on_battle_exit() {
    PENDING_TRIM_BATTLE_GPU.store(true, Ordering::Release);
    on_battle_enter();
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Epochs {
    pub toggle: u64,
    pub rules: u64,
}

impl Epochs {
    pub(super) fn poster() -> Option<Self> {
        (!forced_off()).then(|| Self { toggle: 0, rules: MORPH_RULE_EPOCH.load(Ordering::Acquire) })
    }

    pub fn current(battle: bool) -> Option<Self> {
        Some(Self {
            toggle: generation()?,
            rules: if battle {
                &BATTLE_SESSION_EPOCH
            } else {
                &MORPH_RULE_EPOCH
            }
            .load(Ordering::Acquire),
        })
    }
}

static CPU_RESERVED: AtomicU64 = AtomicU64::new(0);
static WAKE: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

pub fn install_wake(callback: impl Fn() + Send + Sync + 'static) {
    let _ = WAKE.set(Box::new(callback));
}

pub fn wake() {
    if let Some(callback) = WAKE.get() {
        callback();
    }
}

pub fn forced_off() -> bool {
    std::env::var("AOLA_NO_H5_PET").as_deref() == Ok("1")
}

pub fn set_enabled(enabled: bool) {
    let enabled = u64::from(enabled && !forced_off());
    let changed = TOGGLE_EPOCH.try_update(Ordering::AcqRel, Ordering::Acquire, |previous| {
        (previous & 1 != enabled).then(|| ((previous & !1).wrapping_add(2)) | enabled)
    });
    if changed.is_ok() {
        if enabled == 0 {
            PENDING_CLEAR_ALL_GPU.store(true, Ordering::Release);
        }
        invalidate_visuals();
    }
}

pub fn generation() -> Option<u64> {
    let control = TOGGLE_EPOCH.load(Ordering::Acquire);
    (control & 1 != 0).then_some(control)
}

pub(crate) fn gpu_budget() -> u64 {
    static BUDGET: OnceLock<u64> = OnceLock::new();
    *BUDGET.get_or_init(|| mib_from_env("AOLA_SPINE_GPU_BUDGET_MIB", 384))
}

pub fn texture_edge() -> u32 {
    static EDGE: OnceLock<u32> = OnceLock::new();
    *EDGE.get_or_init(|| {
        std::env::var("AOLA_SPINE_MAX_TEX_DIM")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|v| *v > 0)
            .unwrap_or(4096)
    })
}

pub(crate) fn mip_levels() -> u32 {
    static LEVELS: OnceLock<u32> = OnceLock::new();
    *LEVELS.get_or_init(|| {
        std::env::var("AOLA_SPINE_MIP_LEVELS")
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(4).clamp(1, 16) as u32
    })
}

pub(crate) fn uploads_per_frame() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::env::var("AOLA_SPINE_UPLOADS_PER_FRAME")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|v| *v > 0)
            .unwrap_or(2)
    })
}

pub(crate) fn pending_hide_timeout() -> Duration {
    static TIMEOUT: OnceLock<Duration> = OnceLock::new();
    *TIMEOUT.get_or_init(|| Duration::from_millis(
        std::env::var("AOLA_SPINE_PENDING_HIDE_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(1500)
    ))
}

pub(crate) fn non_battle_idle_ttl() -> Duration {
    static TTL: OnceLock<Duration> = OnceLock::new();
    *TTL.get_or_init(|| Duration::from_secs(std::env::var("AOLA_SPINE_NON_BATTLE_IDLE_SECS")
        .ok().and_then(|v| v.parse().ok()).unwrap_or(45)))
}

pub(crate) fn retained_non_battle_models() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| std::env::var("AOLA_SPINE_RETAINED_NON_BATTLE_MODELS")
        .ok().and_then(|v| v.parse().ok()).unwrap_or(4))
}

pub(crate) fn retained_battle_models() -> usize {
    static LIMIT: OnceLock<usize> = OnceLock::new();
    *LIMIT.get_or_init(|| std::env::var("AOLA_SPINE_RETAINED_BATTLE_MODELS")
        .ok().and_then(|v| v.parse().ok()).unwrap_or(6))
}

fn mib_from_env(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(default)
        .saturating_mul(1024 * 1024)
}

pub(crate) fn cpu_budget() -> u64 {
    static BUDGET: OnceLock<u64> = OnceLock::new();
    *BUDGET.get_or_init(|| mib_from_env("AOLA_SPINE_CPU_PENDING_BUDGET_MIB", 192))
}

/// Moves with the job and with the decoded pixels, including across cancellation.
pub(crate) struct CpuReservation {
    bytes: u64,
    pool: &'static AtomicU64,
}

impl CpuReservation {
    pub fn acquire(bytes: u64) -> Option<Self> {
        let limit = crate::aola_memory::decode_budget(cpu_budget(), bytes, crate::aola_memory::system_commit());
        Self::from_pool(&CPU_RESERVED, bytes, limit)
    }

    pub(crate) fn from_pool(pool: &'static AtomicU64, bytes: u64, budget: u64) -> Option<Self> {
        pool.try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
            used.checked_add(bytes).filter(|total| *total <= budget)
        })
        .ok()
        .map(|_| Self { bytes, pool })
    }

    pub fn shrink(&mut self, bytes: u64) {
        self.pool.fetch_sub(self.bytes - bytes, Ordering::AcqRel);
        self.bytes = bytes;
    }
}

impl Drop for CpuReservation {
    fn drop(&mut self) {
        self.pool.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
