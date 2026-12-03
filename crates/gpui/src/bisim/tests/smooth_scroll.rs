//! The smooth wheel's glide as the wheel drives it: notches at the instants
//! they were dispatched, frames sampled at the instants they are shown. The
//! numbers are the reference model's (see `glide.rs`).

use crate::bisim::glide::{Glide, Kind, Notch};
use crate::{Point, point};
use scheduler::Instant;
use std::time::Duration;

const INF: f64 = f64::INFINITY;
/// A 60 Hz frame period.
const PERIOD: Duration = Duration::from_nanos(16_666_667);

/// A vertical position.
fn y(y: f64) -> Point<f64> {
    point(0., y)
}

/// `seconds` after `base`.
fn after(base: Instant, seconds: f64) -> Instant {
    base + Duration::from_nanos((seconds * 1e9).round() as u64)
}

fn close(value: f64, expected: f64, within: f64) -> bool {
    (value - expected).abs() <= within
}

/// A notch of `delta`, dispatched at `at`, with no range.
fn notch(at: Instant, delta: Point<f64>) -> Notch {
    notch_within(at, delta, INF)
}

/// A notch of `delta`, dispatched at `at`, the target kept at or under `hi`.
fn notch_within(at: Instant, delta: Point<f64>, hi: f64) -> Notch {
    Notch {
        dispatched: at,
        delta,
        lo: point(-INF, -INF),
        hi: point(INF, hi),
    }
}

/// A glide of `notches`, (seconds after the first, delta), none sampled yet:
/// model time runs from the first notch.
fn glide(notches: &[(f64, Point<f64>)]) -> (Instant, Glide) {
    let base = Instant::now();
    let mut glide = Glide::new(base, None);
    for &(t, delta) in notches {
        glide.notch(&notch(after(base, t), delta));
    }
    (base, glide)
}

/// `count` notches of `distance` px down, `gap` seconds apart.
fn burst(count: usize, gap: f64, distance: f64) -> Glide {
    let notches: Vec<_> = (0..count).map(|k| (k as f64 * gap, y(distance))).collect();
    glide(&notches).1
}

/// Whole milliseconds from 0 to past the glide's end, in seconds.
fn millis(glide: &Glide) -> impl Iterator<Item = f64> + use<> {
    let last = (glide.end() * 1000.).ceil() as usize + 5;
    (0..=last).map(|ms| ms as f64 / 1000.)
}

#[test]
fn one_notch_glides_100_px_in_10_frames() {
    let (base, mut glide) = glide(&[(0., y(100.))]);
    let expected = [
        14.6836, 31.6808, 48.584, 63.786, 76.3598, 85.9375, 92.5904, 96.7078, 98.877, 100.,
    ];
    for (k, expected) in expected.iter().enumerate() {
        // The first frame is shown a period after the notch.
        let value = glide.sample(base + PERIOD * (k as u32 + 1), PERIOD);
        assert!(close(value.y, *expected, 1e-3), "frame {k}: {value:?}");
        assert_eq!(value.x, 0.);
        assert_eq!(glide.is_done(), k == 9, "frame {k}");
    }
    assert!(close(glide.end(), 0.166236, 1e-6), "{}", glide.end());
    assert_eq!(glide.sample(base + PERIOD * 20, PERIOD), y(100.));
    assert_eq!(glide.value_at(0.), y(0.));
}

#[test]
fn a_push_lasts_by_its_distance() {
    for (distance, duration, end) in [
        (33.333, 0.138672, 0.107502),
        (100., 0.2, 0.166236),
        (166.667, 0.237126, 0.202042),
        (300., 0.288450, 0.251755),
        (700., 0.382586, 0.343396),
        (2000., 0.4, 0.368629),
    ] {
        for delta in [y(distance), y(-distance), point(distance, 0.)] {
            let (_, glide) = glide(&[(0., delta)]);
            let kinds = glide.kinds();
            let durations = glide.durations();
            let (kind, seconds) = if delta.x != 0. {
                (kinds.x, durations.x)
            } else {
                (kinds.y, durations.y)
            };
            assert_eq!(kind, Kind::Push, "{delta:?}");
            assert!(close(seconds, duration, 1e-6), "{delta:?}: {seconds} s");
            assert!(close(glide.end(), end, 1e-6), "{delta:?}: {}", glide.end());
        }
    }
}

#[test]
fn one_notch_starts_at_750_px_a_second_and_peaks_at_1037() {
    let (_, glide) = glide(&[(0., y(100.))]);
    assert!(close(glide.velocity_at(0.).y, 750., 1e-6));
    let peak = glide.velocity_at(0.032).y;
    assert!(close(peak, 1037.232, 0.01), "{peak}");
    for t in millis(&glide) {
        assert!(glide.velocity_at(t).y <= peak + 1e-6, "{t}");
        assert!(glide.velocity_at(t).y >= 0., "{t}");
    }
    assert_eq!(glide.velocity_at(glide.end()).y, 0.);
    // Upward too, as a negative speed.
    let (_, up) = self::glide(&[(0., y(-100.))]);
    assert!(close(up.velocity_at(0.032).y, -peak, 1e-6));
}

#[test]
fn five_notches_50_ms_apart_travel_500_px_and_settle_at_340_ms() {
    let glide = burst(5, 0.05, 100.);
    assert!(close(glide.end(), 0.339705, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(glide.end()), y(500.));
    assert!(close(glide.value_at(glide.end() - 0.001).y, 499.6724, 1e-3));
    let mut last = 0.;
    for t in millis(&glide) {
        let now = glide.value_at(t).y;
        assert!(now >= last, "{t}: back from {last} to {now}");
        last = now;
    }
}

#[test]
fn five_notches_40_ms_apart_settle_at_291_ms() {
    let glide = burst(5, 0.04, 100.);
    assert!(close(glide.end(), 0.290797, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(glide.end()), y(500.));
}

#[test]
fn three_notches_120_ms_apart_reach_300_px_at_444_ms() {
    let glide = burst(3, 0.12, 100.);
    assert!(close(glide.end(), 0.443858, 1e-6), "{}", glide.end());
    assert_eq!(glide.kinds().y, Kind::Carry);
    assert_eq!(glide.value_at(glide.end()), y(300.));
    assert!(close(glide.value_at(glide.end() - 0.001).y, 299.7024, 1e-3));
}

#[test]
fn a_notch_during_a_glide_keeps_the_speed() {
    let base = Instant::now();
    let mut glide = Glide::new(base, None);
    glide.notch(&notch(base, y(100.)));
    let mut previous = glide.velocity_at(0.).y;
    for ms in 0..=500 {
        let t = ms as f64 / 1000.;
        if ms > 0 && ms <= 200 && ms % 50 == 0 {
            let before = (glide.value_at(t).y, glide.velocity_at(t).y);
            let kind = glide.notch(&notch(after(base, t), y(100.)));
            assert_eq!(kind.y, Some(Kind::Carry), "{ms} ms");
            let at = (glide.value_at(t).y, glide.velocity_at(t).y);
            assert!(close(at.0, before.0, 1e-9), "{ms} ms: moved at the notch");
            assert!(
                close(at.1, before.1, 1e-6 * before.1),
                "{ms} ms: {} then {}",
                before.1,
                at.1
            );
        }
        // The steepest change of speed of the whole glide, from one
        // millisecond to the next, is the push's own at its start.
        let now = glide.velocity_at(t).y;
        assert!(close(now, previous, 80.4), "{ms} ms: {previous} then {now}");
        previous = now;
    }
    assert!(close(glide.end(), 0.339705, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(0.5), y(500.));
}

#[test]
fn the_same_target_does_not_start_the_glide_again() {
    let base = Instant::now();
    let (_, untouched) = glide(&[(0., y(100.))]);
    let mut glide = Glide::new(base, None);
    glide.notch(&notch(base, y(100.)));
    // A notch the range keeps at the target, a notch under 0.01 px, and a
    // retarget to the target change nothing.
    let held = glide.notch(&notch_within(after(base, 0.05), y(50.), 100.));
    assert_eq!(held, point(None, None));
    let tiny = glide.notch(&notch(after(base, 0.08), y(0.005)));
    assert_eq!(tiny, point(None, None));
    glide.retarget(after(base, 0.1), y(100.));
    assert_eq!(glide.target(), y(100.));
    assert_eq!(glide.end(), untouched.end());
    assert_eq!(glide.starts(), untouched.starts());
    for t in millis(&untouched) {
        assert_eq!(glide.value_at(t), untouched.value_at(t), "{t}");
    }
}

#[test]
fn a_reverse_notch_turns_around_at_once_and_rests_where_it_points() {
    let (_, mut glide) = glide(&[(0., y(100.))]);
    let at = glide.value_at(0.1).y;
    let before = glide.velocity_at(0.1).y;
    assert!(close(at, 85.9375, 1e-6) && close(before, 484.375, 1e-6));
    let kind = glide.notch_at(0.1, 0.1, y(-200.), point(-INF, -INF), point(INF, INF));
    assert_eq!(kind.y, Some(Kind::Catch));
    // It turns at once, never going on past where it stood.
    assert!(close(glide.value_at(0.1).y, at, 1e-9));
    assert!(close(glide.velocity_at(0.1).y, -649.6934, 1e-3));
    assert!(close(glide.value_at(0.11).y, 77.6028, 1e-3));
    for ms in 100..=400 {
        assert!(glide.value_at(ms as f64 / 1000.).y <= at + 1e-9, "{ms} ms");
    }
    assert!(close(glide.durations().y, 0.245934, 1e-6));
    assert!(close(glide.end(), 0.311995, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(glide.end()), y(-100.));
}

#[test]
fn a_notch_after_the_glide_ended_starts_from_where_it_stands() {
    let (base, mut glide) = glide(&[(0., y(100.))]);
    assert!(glide.end() < 0.25);
    glide.notch(&notch(after(base, 0.25), y(100.)));
    assert_eq!(glide.value_at(0.25), y(100.));
    // A push, stretched by the pace of the two notches.
    assert_eq!(glide.kinds().y, Kind::Push);
    assert!(close(glide.durations().y, 0.28, 1e-9));
    assert!(close(glide.velocity_at(0.25).y, 535.7143, 1e-3));
    assert!(close(glide.value_at(0.35).y, 167.6722, 1e-3));
    assert!(close(glide.end(), 0.482731, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(0.5), y(200.));
}

#[test]
fn a_notch_after_a_stop_starts_from_where_it_stopped() {
    let (base, mut stopped) = glide(&[(0., y(100.))]);
    let at = stopped.value_at(0.1);
    stopped.retarget(after(base, 0.1), at);
    assert_eq!(stopped.kinds().y, Kind::Stop);
    assert_eq!(stopped.end(), 0.1);
    assert_eq!(stopped.value_at(0.15), at);
    // Later, and at the same time as the stop: a push from rest, stretched
    // by the time since the first notch.
    for (t, duration, then, end) in [
        (0.15, 0.25, 160.0175, 0.357795),
        (0.1, 0.2, 171.875, 0.266236),
    ] {
        let mut glide = stopped.clone();
        glide.notch(&notch(after(base, t), y(100.)));
        assert_eq!(glide.kinds().y, Kind::Push, "{t}");
        assert!(close(glide.durations().y, duration, 1e-6), "{t}");
        assert!(close(glide.value_at(t).y, at.y, 1e-9), "{t}");
        assert!(close(glide.value_at(t + 0.1).y, then, 1e-3), "{t}");
        assert!(close(glide.end(), end, 1e-6), "{t}: {}", glide.end());
        assert_eq!(glide.value_at(glide.end()), at + y(100.), "{t}");
    }
}

#[test]
fn a_notch_up_mirrors_a_notch_down() {
    let down = burst(5, 0.05, 100.);
    let up = burst(5, 0.05, -100.);
    assert_eq!(down.end(), up.end());
    for t in millis(&down) {
        assert!((down.value_at(t).y + up.value_at(t).y).abs() < 1e-9, "{t}");
        assert!(
            (down.velocity_at(t).y + up.velocity_at(t).y).abs() < 1e-6,
            "{t}"
        );
    }
}

#[test]
fn each_axis_glides_on_its_own() {
    let (base, mut glide) = glide(&[(0., point(300., -40.))]);
    let durations = glide.durations();
    assert!(close(durations.x, 0.288450, 1e-6) && close(durations.y, 0.147361, 1e-6));
    // The glide is done when its later axis is.
    assert!(close(glide.end(), 0.251755, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(0.2).y, -40.);
    // A notch on x carries x on at its speed, and leaves y's plan alone.
    let before = glide.velocity_at(0.05);
    let kinds = glide.notch(&notch(after(base, 0.05), point(100., 0.)));
    assert_eq!(kinds, point(Some(Kind::Carry), None));
    assert!(close(glide.velocity_at(0.05).x, before.x, 1e-6 * before.x));
    assert!(close(before.x, 2154.3332, 1e-3));
    assert_eq!(glide.starts().y, 0.);
    assert!(close(glide.durations().y, 0.147361, 1e-6));
    assert!(close(glide.end(), 0.191915, 1e-6), "{}", glide.end());
    assert_eq!(glide.value_at(glide.end()), point(400., -40.));
}

#[test]
fn a_late_notch_takes_effect_at_the_frame_last_shown() {
    let (base, mut glide) = glide(&[(0., y(100.))]);
    for k in 1..=6 {
        glide.sample(base + PERIOD * k, PERIOD);
    }
    let shown = glide.clock().1;
    assert!(close(shown, 0.1, 1e-8));
    let at = glide.value_at(shown);
    // Dispatched 20 ms before the frame last shown: the plan starts there,
    // from where that frame showed the glide, and the cadence reads the
    // notch's own time.
    glide.notch(&notch(after(base, 0.08), y(100.)));
    assert_eq!(glide.starts().y, shown);
    assert!(close(glide.value_at(shown).y, at.y, 1e-9));
    assert_eq!(glide.kinds().y, Kind::Carry);
    assert!(close(glide.durations().y, 0.18, 1e-6));
    assert_eq!(glide.intervals().y.len(), 1);
    assert!(close(glide.intervals().y[0], 0.08, 1e-9));
    assert!(close(glide.end(), 0.267328, 1e-6), "{}", glide.end());
}

#[test]
fn seconds_count_from_the_first_notch_then_from_a_period_before_the_first_frame() {
    let base = Instant::now();
    let mut glide = Glide::new(base, None);
    glide.notch(&notch(base, y(100.)));
    assert_eq!(glide.time_of(base), 0.);
    assert!(close(glide.time_of(after(base, 0.016)), 0.016, 1e-9));
    let present = after(base, 0.03);
    glide.sample(present, PERIOD);
    assert_eq!(glide.clock().0, Some(present - PERIOD));
    let period = PERIOD.as_secs_f64();
    assert!(close(glide.time_of(present), period, 1e-9));
    // Never before the frame shown.
    assert!(close(glide.time_of(base), period, 1e-9));
}
