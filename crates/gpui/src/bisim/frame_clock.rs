//! When the frame being built will be on screen, for a wheel glide to show
//! where it is at that moment ([`pace`]).
//!
//! A glide sampled at the time its frame is built steps unevenly: frames are
//! built a little early or late within the display's period, but shown on
//! its vblanks. So a glide is sampled at the frame's present time instead:
//! the first vblank after the frame is built, or, for the first frame after
//! a pause, the first it can still reach. On Windows the vblanks come
//! from the compositor (`DwmGetCompositionTimingInfo`: the time of a vblank
//! and the period, on the performance counter), read again every 250 ms and
//! used only while they make sense: a period of 2 to 50 ms, a vblank within
//! a second of now. Otherwise, and on other platforms, the frame is taken to
//! be shown one refresh interval of the window's display after now. In tests
//! the clock is the executor's and the period 1/60 s.

use crate::{App, Window};
use scheduler::Instant;
use std::{cell::Cell, time::Duration};

/// How many vblanks after it is built a frame is shown: 1, the first.
const PIPELINE_FRAMES: u32 = 1;
/// How often the compositor's vblanks are read again: their period drifts
/// slowly, and a display can change its rate.
const CLOCK_REREAD: Duration = Duration::from_millis(250);
/// The shortest and the longest period a read of the vblanks may give
/// (500 Hz and 20 Hz): anything else is not a display's.
const SHORTEST_PERIOD: Duration = Duration::from_millis(2);
const LONGEST_PERIOD: Duration = Duration::from_millis(50);
/// How far from now a read's vblank may lie.
const VBLANK_NEAR: Duration = Duration::from_secs(1);
/// The period when the display's is not known, and in tests.
const SIXTY_HZ: Duration = Duration::from_nanos(16_666_667);
/// How many periods may pass between two frames before the clock takes the
/// next to come after a pause: built at once, at any point of a period, not
/// just after a vblank as frames paced on the vblanks are.
const PAUSE_PERIODS: u32 = 2;
/// How long the first frame after a pause is taken to need to build and
/// reach the compositor: a vblank closer than this when it starts is taken
/// to pass before it is ready, so it is shown at the next. Measured at
/// 140 Hz over 191 glides: with no margin 29 first frames were ready only
/// after the vblank they were credited to, with 1.5 ms 5, and none that was
/// ready in time was credited to the next. With 2 ms 9 were, and the frame
/// after each to the same vblank.
const FIRST_FRAME_DRAW: Duration = Duration::from_micros(1500);

/// When a frame will be shown, and the display's period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pace {
    pub(crate) present: Instant,
    pub(crate) period: Duration,
}

/// The display's vblanks, as read once: one of them, and the period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    pub(crate) vblank: Instant,
    pub(crate) period: Duration,
}

impl Grid {
    /// Whether this read makes sense at `now`.
    fn holds(&self, now: Instant) -> bool {
        (SHORTEST_PERIOD..=LONGEST_PERIOD).contains(&self.period)
            && nanos(self.vblank, now).unsigned_abs() <= VBLANK_NEAR.as_nanos()
    }

    /// The first vblank after `now`: a frame built at a vblank is shown at
    /// the next.
    fn next(&self, now: Instant) -> Instant {
        let period = self.period.as_nanos() as i128;
        let periods = nanos(now, self.vblank).div_euclid(period) + 1;
        shifted(self.vblank, periods * period)
    }
}

/// What a window's clock keeps from frame to frame: the last read of the
/// vblanks and when it was made, the last present time given, which no
/// later one goes before, and when the last frame was built.
#[derive(Debug, Default)]
pub(crate) struct FrameClock {
    grid: Cell<Option<Grid>>,
    read: Cell<Option<Instant>>,
    last: Cell<Option<Instant>>,
    built: Cell<Option<Instant>>,
}

impl FrameClock {
    /// The pace of a frame built at `now`: on the vblanks `read` gives, read
    /// again once the last read is CLOCK_REREAD old, or `fallback` after now
    /// while they make no sense. On the vblanks, the first frame after a
    /// pause of over PAUSE_PERIODS periods is shown at the first vblank
    /// FIRST_FRAME_DRAW after now.
    pub(crate) fn pace(
        &self,
        now: Instant,
        fallback: Duration,
        read: impl FnOnce() -> Option<Grid>,
    ) -> Pace {
        if self
            .read
            .get()
            .is_none_or(|read| now.saturating_duration_since(read) >= CLOCK_REREAD)
        {
            self.read.set(Some(now));
            self.grid.set(read().filter(|grid| grid.holds(now)));
        }
        let built = self.built.replace(Some(now));
        let pace = match self.grid.get() {
            Some(grid) => {
                let paused = built.is_none_or(|built| {
                    now.saturating_duration_since(built) > grid.period * PAUSE_PERIODS
                });
                let ready = if paused { now + FIRST_FRAME_DRAW } else { now };
                Pace {
                    present: grid.next(ready) + grid.period * (PIPELINE_FRAMES - 1),
                    period: grid.period,
                }
            }
            None => Pace {
                present: now + fallback,
                period: fallback,
            },
        };
        let present = self
            .last
            .get()
            .map_or(pace.present, |last| pace.present.max(last));
        self.last.set(Some(present));
        Pace { present, ..pace }
    }
}

/// The pace of the frame `window` is about to build.
pub(crate) fn pace(window: &Window, cx: &App) -> Pace {
    let now = cx.background_executor().now();
    if cx.is_test() {
        return Pace {
            present: now + SIXTY_HZ,
            period: SIXTY_HZ,
        };
    }
    let fallback = window
        .display_id
        .and_then(|display| cx.display_refresh_interval(display))
        .filter(|period| (SHORTEST_PERIOD..=LONGEST_PERIOD).contains(period))
        .unwrap_or(SIXTY_HZ);
    crate::bisim::smooth_scroll::frame_clock(window).pace(now, fallback, compositor)
}

/// The compositor's vblanks, on Windows.
#[cfg(target_os = "windows")]
fn compositor() -> Option<Grid> {
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo},
        System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    };
    let mut info = DWM_TIMING_INFO {
        cbSize: size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    // Since Windows 8.1 the timing is the desktop's, asked for with no
    // window.
    unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.ok()?;
    let mut frequency = 0;
    unsafe { QueryPerformanceFrequency(&mut frequency) }.ok()?;
    // Both clocks read together: the counter just before and just after
    // the instant.
    let (mut before, mut after) = (0, 0);
    unsafe { QueryPerformanceCounter(&mut before) }.ok()?;
    let now = Instant::now();
    unsafe { QueryPerformanceCounter(&mut after) }.ok()?;
    // Copied out: the struct is packed.
    let (vblank, period) = (info.qpcVBlank, info.qpcRefreshPeriod);
    on_counter(now, (before, after), frequency, vblank, period)
}

#[cfg(not(target_os = "windows"))]
fn compositor() -> Option<Grid> {
    None
}

/// The vblanks at `vblank` and every `period` on the performance counter,
/// which counts `frequency` a second and read `counter` (before, after)
/// around `now`, on the `Instant` clock.
pub(crate) fn on_counter(
    now: Instant,
    counter: (i64, i64),
    frequency: i64,
    vblank: u64,
    period: u64,
) -> Option<Grid> {
    if frequency <= 0 {
        return None;
    }
    let to_nanos = |ticks: i128| ticks * 1_000_000_000 / i128::from(frequency);
    let at = (i128::from(counter.0) + i128::from(counter.1)) / 2;
    let vblank = shifted(now, to_nanos(i128::from(vblank) - at));
    let period = u64::try_from(to_nanos(i128::from(period))).ok()?;
    Some(Grid {
        vblank,
        period: Duration::from_nanos(period),
    })
}

/// Nanoseconds from `earlier` to `later`, negative when `later` came first.
fn nanos(later: Instant, earlier: Instant) -> i128 {
    if later >= earlier {
        later.duration_since(earlier).as_nanos() as i128
    } else {
        -(earlier.duration_since(later).as_nanos() as i128)
    }
}

/// `at` moved by `nanos`, or `at` where that leaves the clock.
fn shifted(at: Instant, nanos: i128) -> Instant {
    let by = Duration::from_nanos(u64::try_from(nanos.unsigned_abs()).unwrap_or(u64::MAX));
    let moved = if nanos >= 0 {
        at.checked_add(by)
    } else {
        at.checked_sub(by)
    };
    moved.unwrap_or(at)
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::compositor;
    use scheduler::Instant;

    /// The compositor's vblanks as this desktop gives them, read once: a
    /// read that makes sense, its next vblank within a period of now. A
    /// session with no desktop (a service's) gives none.
    #[test]
    fn the_compositor_gives_vblanks_that_make_sense() {
        let Some(grid) = compositor() else {
            eprintln!("no compositor timing in this session");
            return;
        };
        let now = Instant::now();
        assert!(grid.holds(now), "{grid:?}");
        let next = grid.next(now);
        assert!(next > now && next <= now + grid.period, "{grid:?}");
        eprintln!("compositor period {:?}", grid.period);
    }
}
