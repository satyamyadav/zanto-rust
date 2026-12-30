//! For tests with a time limit. They measure the processor time of their own thread, not the time
//! on the clock, so that they fail when the work grows and not when the computer is busy. What
//! another thread does is not counted: the work they time runs on the one that asks.

use std::time::Duration;

#[repr(C)]
struct Timespec {
    seconds: i64,
    nanoseconds: i64,
}

extern "C" {
    fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
}

/// `CLOCK_THREAD_CPUTIME_ID`: 16 on the Mac, 3 on Linux.
const THIS_THREAD: i32 = if cfg!(target_os = "macos") { 16 } else { 3 };

fn now() -> Duration {
    let mut time = Timespec {
        seconds: 0,
        nanoseconds: 0,
    };
    // SAFETY: `time` has the layout of `timespec` on 64-bit Unix and lives through the call.
    let failed = unsafe { clock_gettime(THIS_THREAD, &mut time) };
    assert_eq!(failed, 0, "no clock for the time of this thread");
    Duration::new(time.seconds as u64, time.nanoseconds as u32)
}

pub(crate) struct CpuTime(Duration);

impl CpuTime {
    pub(crate) fn start() -> Self {
        Self(now())
    }

    pub(crate) fn elapsed(&self) -> Duration {
        now() - self.0
    }
}
