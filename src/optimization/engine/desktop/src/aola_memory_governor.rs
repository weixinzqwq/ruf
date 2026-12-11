//! Windows process-heap maintenance outside the player and renderer threads.
use crate::aoqi_host::{process_memory_counters, process_memory_record};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapCompact};
use windows_sys::Win32::System::ProcessStatus::{K32EmptyWorkingSet, PROCESS_MEMORY_COUNTERS_EX};
use windows_sys::Win32::System::SystemInformation::GetTickCount;
use windows_sys::Win32::System::Threading::GetCurrentProcess;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

const CHECK_INTERVAL: Duration = Duration::from_secs(60);
const PRIVATE_LIMIT: usize = 3584 * 1024 * 1024;
const WORKING_SET_LIMIT: usize = 2560 * 1024 * 1024;
const INPUT_IDLE_MS: u32 = 5_000;
static BATTLE_ACTIVE: AtomicBool = AtomicBool::new(false);
static CLOSING: AtomicBool = AtomicBool::new(false);

pub(crate) fn battle_event(row: &Value) {
    // An older fight can finish disposal after the next fight was constructed.
    // The engine only emits a battle ID when the event applies to its current fight.
    if row["battleId"].is_u64() {
        match row["operation"].as_str() {
            Some("battle-enter") => BATTLE_ACTIVE.store(true, Ordering::Release),
            Some("battle-exit") => BATTLE_ACTIVE.store(false, Ordering::Release),
            _ => {}
        }
    }
}

pub(crate) fn stop() {
    CLOSING.store(true, Ordering::Release);
}

fn idle() -> bool {
    if BATTLE_ACTIVE.load(Ordering::Acquire) || CLOSING.load(Ordering::Acquire) {
        return false;
    }
    let mut input = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    if unsafe { GetLastInputInfo(&mut input) } == 0 {
        return false;
    }
    // LASTINPUTINFO holds a 32-bit tick count which wraps on long uptimes.
    // Treat a slightly future input timestamp as recent input.
    let elapsed = unsafe { GetTickCount() }.wrapping_sub(input.dwTime);
    (INPUT_IDLE_MS..=i32::MAX as u32).contains(&elapsed)
        && !BATTLE_ACTIVE.load(Ordering::Acquire)
        && !CLOSING.load(Ordering::Acquire)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Work {
    compact: bool,
    trim: bool,
}

struct Policy {
    trim_enabled: bool,
    last_check: Instant,
    last_trim: Option<Instant>,
    battle_exits: u64,
    after_battle: bool,
}

impl Policy {
    fn new(now: Instant, trim_setting: Option<&str>) -> Self {
        Self {
            trim_enabled: trim_setting == Some("1"),
            last_check: now,
            last_trim: None,
            battle_exits: 0,
            after_battle: false,
        }
    }

    fn check(
        &mut self,
        now: Instant,
        exits: u64,
        ready: bool,
        memory: Option<&PROCESS_MEMORY_COUNTERS_EX>,
    ) -> Option<Work> {
        self.after_battle |= exits > self.battle_exits;
        self.battle_exits = exits;
        if !ready || (!self.after_battle && now.duration_since(self.last_check) < CHECK_INTERVAL) {
            return None;
        }
        let memory = memory?;
        self.last_check = now;
        self.after_battle = false;
        Some(Work {
            compact: memory.PrivateUsage > PRIVATE_LIMIT,
            trim: self.trim_enabled && memory.WorkingSetSize > WORKING_SET_LIMIT
                && self.last_trim.is_none_or(|last| {
                    now.saturating_duration_since(last) >= CHECK_INTERVAL
                }),
        })
    }
}

pub(crate) struct MemoryGovernor {
    policy: Policy,
    worker: Option<JoinHandle<(Value, Option<Instant>)>>,
    checks: u64,
    compact_attempts: u64,
    trim_attempts: u64,
    last: Option<Value>,
}

impl MemoryGovernor {
    pub(crate) fn new() -> Self {
        Self {
            policy: Policy::new(Instant::now(), std::env::var("AOLA_MEMORY_GOVERNOR_TRIM_WS").ok().as_deref()),
            worker: None,
            checks: 0,
            compact_attempts: 0,
            trim_attempts: 0,
            last: None,
        }
    }

    pub(crate) fn begin_movie(&mut self) {
        BATTLE_ACTIVE.store(false, Ordering::Release);
        self.policy.battle_exits = 0;
        self.policy.after_battle = false;
    }

    pub(crate) fn snapshot(
        &mut self,
        now: Instant,
        exits: u64,
        may_start: bool,
        memory: Option<&PROCESS_MEMORY_COUNTERS_EX>,
    ) -> Value {
        if self.worker.as_ref().is_some_and(|worker| worker.is_finished())
            && let Some(worker) = self.worker.take()
            && let Ok((event, trim_at)) = worker.join()
        {
            self.compact_attempts += u64::from(!event["heapCompact"].is_null());
            if let Some(trim_at) = trim_at {
                self.trim_attempts += 1;
                self.policy.last_trim = Some(trim_at);
            }
            self.last = Some(event);
        }
        let ready = may_start && self.worker.is_none() && idle();
        if let Some(work) = self.policy.check(now, exits, ready, memory) {
            self.checks += 1;
            if work != Work::default() {
                self.worker = thread::Builder::new()
                    .name("aola-memory-governor".into())
                    .spawn(move || reclaim(work))
                    .inspect_err(|err| tracing::warn!("Could not start memory maintenance: {err}"))
                    .ok();
            }
        }
        json!({
            "checks": self.checks,
            "heapCompactAttempts": self.compact_attempts,
            "workingSetTrimAttempts": self.trim_attempts,
            "running": self.worker.is_some(),
            "last": self.last,
        })
    }
}

fn reclaim(work: Work) -> (Value, Option<Instant>) {
    let before = process_memory_counters().ok();
    // Recheck eligibility before each call. A Windows call already in progress
    // cannot be cancelled, and HeapCompact can contend on the live process heap.
    let heap_compact = (work.compact
        && before.as_ref().is_some_and(|m| m.PrivateUsage > PRIVATE_LIMIT)
        && idle())
        .then(|| {
            let start = Instant::now();
            let heap = unsafe { GetProcessHeap() };
            let largest_free_block = if heap.is_null() { 0 } else { unsafe { HeapCompact(heap, 0) } };
            json!({"largestFreeBlockBytes":largest_free_block,"elapsedMs":start.elapsed().as_secs_f64()*1000.0})
        });
    let trim = (work.trim
        && process_memory_counters().is_ok_and(|m| m.WorkingSetSize > WORKING_SET_LIMIT)
        && idle())
        .then(|| {
            let start = Instant::now();
            let succeeded = unsafe { K32EmptyWorkingSet(GetCurrentProcess()) != 0 };
            let event = json!({"succeeded":succeeded,"elapsedMs":start.elapsed().as_secs_f64()*1000.0});
            (start, event)
        });
    let after = process_memory_counters().ok();
    (
        json!({
            "before": before.as_ref().map(process_memory_record),
            "after": after.as_ref().map(process_memory_record),
            "heapCompact": heap_compact,
            "workingSetTrim": trim.as_ref().map(|(_, event)| event),
        }),
        trim.map(|(start, _)| start),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periodic_and_post_battle_checks_wait_for_idle() {
        let start = Instant::now();
        let mut policy = Policy::new(start, None);
        let memory = PROCESS_MEMORY_COUNTERS_EX {
            PrivateUsage: PRIVATE_LIMIT + 1,
            WorkingSetSize: WORKING_SET_LIMIT + 1,
            ..Default::default()
        };
        let after_battle = start + Duration::from_secs(10);
        assert!(policy.check(start, 0, true, Some(&memory)).is_none());
        assert!(policy.check(after_battle, 1, false, Some(&memory)).is_none());
        let compact = Some(Work { compact: true, trim: false });
        assert_eq!(policy.check(after_battle, 1, true, Some(&memory)), compact);
        let due = after_battle + CHECK_INTERVAL;
        assert!(policy.check(due, 1, false, Some(&memory)).is_none());
        assert!(policy.check(due, 1, true, None).is_none());
        assert_eq!(policy.check(due, 1, true, Some(&memory)), compact);
    }

    #[test]
    fn working_set_pressure_and_cooldown_are_independent_of_private_bytes() {
        let start = Instant::now();
        let mut policy = Policy::new(start, Some("1"));
        let memory = PROCESS_MEMORY_COUNTERS_EX {
            PrivateUsage: PRIVATE_LIMIT,
            WorkingSetSize: WORKING_SET_LIMIT + 1,
            ..Default::default()
        };
        let trim = Some(Work { compact: false, trim: true });
        for setting in [None, Some("0"), Some("true")] {
            assert_eq!(Policy::new(start, setting).check(start, 1, true, Some(&memory)), Some(Work::default()));
        }
        assert_eq!(policy.check(start, 1, true, Some(&memory)), trim);
        policy.last_trim = Some(start);
        let too_soon = start + CHECK_INTERVAL - Duration::from_secs(1);
        assert_eq!(policy.check(too_soon, 2, true, Some(&memory)), Some(Work::default()));
        assert_eq!(policy.check(start + CHECK_INTERVAL, 3, true, Some(&memory)), trim);
    }
}
