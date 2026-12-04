//! When a frame is taken to be shown (`bisim::frame_clock`), from a timing
//! source the test makes up: which reads of the vblanks are used, how often
//! they are read, what stands in for them, and a glide sampled on them.

use crate::bisim::frame_clock::{FrameClock, Grid, Pace, on_counter};
use crate::bisim::glide::{Glide, Notch};
use crate::point;
use scheduler::Instant;
use std::{cell::Cell, time::Duration};

/// A 60 Hz period.
const PERIOD: Duration = Duration::from_nanos(16_666_667);
/// What the window's display would say, when the vblanks are not used.
const FALLBACK: Duration = Duration::from_millis(7);

fn ms(ms: f64) -> Duration {
    Duration::from_nanos((ms * 1e6).round() as u64)
}

/// The vblanks of a 60 Hz display, one at `vblank`.
fn sixty(vblank: Instant) -> Option<Grid> {
    Some(Grid {
        vblank,
        period: PERIOD,
    })
}

fn fallback(now: Instant) -> Pace {
    Pace {
        present: now + FALLBACK,
        period: FALLBACK,
    }
}

#[test]
fn a_frame_is_shown_at_the_first_vblank_after_it_is_built() {
    let base = Instant::now();
    let clock = FrameClock::default();
    // 5 ms after a vblank, the next is 11.7 ms away.
    let now = base + ms(5.);
    assert_eq!(
        clock.pace(now, FALLBACK, || sixty(base)),
        Pace {
            present: base + PERIOD,
            period: PERIOD,
        }
    );
    // A vblank read from a later frame, or from one before: the same grid.
    for vblank in [base + PERIOD * 3, base - PERIOD * 2] {
        let clock = FrameClock::default();
        assert_eq!(
            clock.pace(now, FALLBACK, || sixty(vblank)).present,
            base + PERIOD
        );
    }
    // Built at a vblank, it is shown at the next.
    let clock = FrameClock::default();
    let at = base + PERIOD * 2;
    assert_eq!(
        clock.pace(at, FALLBACK, || sixty(base)).present,
        base + PERIOD * 3
    );
}

#[test]
fn a_read_that_makes_no_sense_is_not_used() {
    let base = Instant::now() + Duration::from_secs(5);
    let now = base + ms(5.);
    let period = |period: Duration| {
        Some(Grid {
            vblank: base,
            period,
        })
    };
    for (read, why) in [
        (None, "no read"),
        (period(ms(1.9)), "a period under 2 ms"),
        (period(ms(50.1)), "a period over 50 ms"),
        (period(Duration::ZERO), "no period"),
        (sixty(now - ms(1001.)), "a vblank over a second ago"),
        (sixty(now + ms(1001.)), "a vblank over a second ahead"),
    ] {
        let clock = FrameClock::default();
        assert_eq!(clock.pace(now, FALLBACK, || read), fallback(now), "{why}");
    }
    // The edges of what makes sense are used.
    for read in [
        period(ms(2.)),
        period(ms(50.)),
        sixty(now - ms(999.)),
        sixty(now + ms(999.)),
    ] {
        let clock = FrameClock::default();
        assert_ne!(
            clock.pace(now, FALLBACK, || read),
            fallback(now),
            "{read:?}"
        );
    }
}

#[test]
fn the_vblanks_are_read_again_every_250_ms() {
    let base = Instant::now();
    let clock = FrameClock::default();
    let reads = Cell::new(0);
    let read = |grid: Option<Grid>| {
        reads.set(reads.get() + 1);
        grid
    };
    clock.pace(base, FALLBACK, || read(sixty(base)));
    assert_eq!(reads.get(), 1);
    // Within 250 ms, the last read stands.
    let pace = clock.pace(base + ms(248.), FALLBACK, || read(None));
    assert_eq!(reads.get(), 1);
    assert_eq!(pace.period, PERIOD);
    // At 250 ms it is read again; a read that fails falls back until the
    // next, 250 ms later.
    let now = base + ms(250.);
    assert_eq!(clock.pace(now, FALLBACK, || read(None)), fallback(now));
    assert_eq!(reads.get(), 2);
    let now = base + ms(400.);
    assert_eq!(
        clock.pace(now, FALLBACK, || read(sixty(now))),
        fallback(now)
    );
    assert_eq!(reads.get(), 2);
    let now = base + ms(500.);
    let shifted = base + ms(3.);
    let pace = clock.pace(now, FALLBACK, || read(sixty(shifted)));
    assert_eq!(reads.get(), 3);
    assert_eq!(pace.period, PERIOD);
    assert_eq!(pace.present, shifted + PERIOD * 30);
}

#[test]
fn a_present_never_goes_before_the_last() {
    let base = Instant::now();
    let clock = FrameClock::default();
    let slow = ms(40.);
    assert_eq!(clock.pace(base, slow, || None).present, base + slow);
    // The display's rate rose: a frame built 10 ms later would be shown
    // before the last one.
    let pace = clock.pace(base + ms(10.), FALLBACK, || None);
    assert_eq!(pace.present, base + slow);
    assert_eq!(pace.period, FALLBACK);
    let mut last = pace.present;
    // Presents on a grid read again, frame after frame, never go back.
    for k in 1..60 {
        let now = base + ms(10.) + ms(9.) * k;
        let present = clock.pace(now, FALLBACK, || sixty(base + ms(1.))).present;
        assert!(present >= last, "{k}");
        assert!(present > now, "{k}");
        last = present;
    }
}

#[test]
fn the_counter_maps_onto_the_instant_clock() {
    let now = Instant::now() + Duration::from_secs(5);
    // 10 MHz: 100 ns a tick. The instant was read between ticks 1000 and
    // 1010.
    let frequency = 10_000_000;
    let grid = on_counter(now, (1000, 1010), frequency, 1005 + 50_000, 166_667).unwrap();
    assert_eq!(grid.vblank, now + ms(5.));
    assert_eq!(grid.period, Duration::from_nanos(16_666_700));
    // A vblank before the instant.
    let grid = on_counter(now, (1000, 1010), frequency, 5, 166_667).unwrap();
    assert_eq!(grid.vblank, now - Duration::from_nanos(100_000));
    assert_eq!(on_counter(now, (0, 0), 0, 5, 1), None);
}

/// How long the first frame after a pause is taken to need to build.
const DRAW: Duration = Duration::from_micros(1500);

#[test]
fn a_frame_after_a_pause_is_shown_at_a_vblank_it_can_reach() {
    let base = Instant::now();
    let vblank = |k: u32| base + PERIOD * k;
    let clock = FrameClock::default();
    let pace = |at: Instant| clock.pace(at, FALLBACK, || sixty(base)).present;
    // The first frame, built 1 ms before a vblank, is not ready for it.
    assert_eq!(pace(vblank(1) - ms(1.)), vblank(2));
    // Frames on the vblanks are shown at the next.
    assert_eq!(pace(vblank(2) + ms(0.5)), vblank(3));
    assert_eq!(pace(vblank(3) + ms(0.5)), vblank(4));
    // One built late in its period, with no pause before it, too.
    assert_eq!(pace(vblank(5) - ms(1.)), vblank(5));
    // After a pause of over two periods, the first frame again shows at the
    // vblank it can reach.
    assert_eq!(pace(vblank(8) - ms(1.)), vblank(9));
    assert_eq!(pace(vblank(9) + ms(0.5)), vblank(10));
    assert_eq!(pace(vblank(20) - ms(2.)), vblank(20));
    assert_eq!(pace(vblank(30) - DRAW), vblank(31));
    // Not on the window's own refresh interval: it already lies a whole
    // period ahead.
    let clock = FrameClock::default();
    let now = vblank(1) - ms(1.);
    assert_eq!(clock.pace(now, FALLBACK, || None), fallback(now));
}

/// A notch of 100 px down, dispatched `at`.
fn down(at: Instant) -> Notch {
    Notch {
        dispatched: at,
        delta: point(0., 100.),
        lo: point(f64::NEG_INFINITY, f64::NEG_INFINITY),
        hi: point(f64::INFINITY, f64::INFINITY),
    }
}

/// The glide spec's test 18, its frames timed by the clock: wherever in a
/// period the notch comes, and whenever after it the frame is built, the
/// first frame shows one whole period of motion, at the first vblank it can
/// reach.
#[test]
fn the_first_frame_shows_one_period_wherever_the_notch_came() {
    let base = Instant::now();
    for phase in 0..24 {
        for built in [ms(0.3), ms(9.)] {
            let clock = FrameClock::default();
            let dispatched = base + PERIOD * 10 + PERIOD * phase / 24 + Duration::from_micros(7);
            let mut glide = Glide::new(dispatched, None);
            glide.notch(&down(dispatched));
            let pace = clock.pace(dispatched + built, FALLBACK, || sixty(base));
            assert!(pace.present > dispatched + built + DRAW);
            assert!(pace.present <= dispatched + built + DRAW + PERIOD);
            let first = glide.sample(pace.present, pace.period).y;
            assert!((first - 14.68).abs() <= 0.01, "{phase}: {first}");
            let next = clock.pace(pace.present + ms(0.5), FALLBACK, || sixty(base));
            assert_eq!(next.present, pace.present + PERIOD);
            let second = glide.sample(next.present, next.period).y;
            assert!((second - 31.68).abs() <= 0.01, "{phase}: {second}");
        }
    }
}

/// The glide spec's test 19, its frames timed by the clock: a notch between
/// two frames starts its plan at the frame last shown, and the next frame is
/// 15 to 16.7 ms into it.
#[test]
fn a_notch_between_frames_starts_at_the_frame_last_shown() {
    let base = Instant::now();
    let frame = |k: u32| base + PERIOD * k;
    // Each frame is built just after the vblank before it.
    let built = |k: u32| frame(k - 1) + ms(0.5);
    for w_ms in [1., 4., 9., 15., 16.6, 17.] {
        let clock = FrameClock::default();
        let first = base + ms(0.2);
        let mut glide = Glide::new(first, None);
        glide.notch(&down(first));
        for k in 1..=3 {
            let pace = clock.pace(built(k), FALLBACK, || sixty(base));
            assert_eq!(pace.present, frame(k));
            glide.sample(pace.present, pace.period);
        }
        let (origin, shown) = glide.clock();
        assert_eq!(origin, Some(base));

        let w = frame(2) + ms(w_ms);
        assert!(w < built(4));
        glide.notch(&down(w));
        let start = glide.starts().y;
        let at = (w - base).as_secs_f64();
        assert!((start - at.max(shown)).abs() < 1e-9, "{w_ms}: {start}");

        let pace = clock.pace(built(4), FALLBACK, || sixty(base));
        assert_eq!(pace.present, frame(4));
        glide.sample(pace.present, pace.period);
        let into = glide.clock().1 - start;
        assert!(
            (0.0150..=0.016667 + 1e-6).contains(&into),
            "{w_ms}: the next frame is {into} into the new plan"
        );
    }
}
