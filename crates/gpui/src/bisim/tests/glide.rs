//! Bisim Glide's motion model, in model seconds with no window: the numbers
//! its spec pins, its promises (never back, never past the target, exactly
//! N notches), and the same positions as the reference model it was
//! designed with, at every step of `glide_reference.txt`.

use crate::bisim::glide::{Glide, Kind, Notch, WheelRate, lead_bound};
use crate::{Point, point};
use rand::{Rng as _, SeedableRng as _, rngs::StdRng};
use scheduler::Instant;
use std::time::Duration;

const INF: f64 = f64::INFINITY;

/// A vertical distance or position.
fn y(y: f64) -> Point<f64> {
    point(0., y)
}

/// No range on either axis.
fn open() -> (Point<f64>, Point<f64>) {
    (point(-INF, -INF), point(INF, INF))
}

/// `seconds` after `base`.
fn after(base: Instant, seconds: f64) -> Instant {
    base + Duration::from_nanos((seconds * 1e9).round() as u64)
}

/// `count` notches of `distance`, `gap` seconds apart, from 0.
fn train(count: usize, gap: f64, distance: f64) -> Vec<(f64, f64)> {
    (0..count).map(|i| (i as f64 * gap, distance)).collect()
}

fn close(value: f64, expected: f64, within: f64) -> bool {
    (value - expected).abs() <= within
}

/// Round half toward zero, as a glide's offset is snapped to device pixels.
fn snap(value: f64) -> f64 {
    let floor = value.floor();
    let rest = value - floor;
    if rest > 0.5 {
        floor + 1.
    } else if rest < 0.5 {
        floor
    } else if value > 0. {
        floor
    } else {
        floor + 1.
    }
}

/// A vertical glide driven in model seconds: each notch is applied before
/// the first time asked at or after it, as frames see them. Times asked
/// must not go back.
struct Wheel {
    glide: Glide,
    notches: Vec<(f64, f64, f64)>,
    applied: usize,
    kinds: Vec<Option<Kind>>,
}

impl Wheel {
    /// Notches as (time, distance), with no range.
    fn new(notches: &[(f64, f64)]) -> Self {
        Self::within(notches, INF)
    }

    /// Notches as (time, distance), the target kept at or under `hi`.
    fn within(notches: &[(f64, f64)], hi: f64) -> Self {
        Self {
            glide: Glide::new(Instant::now(), None),
            notches: notches.iter().map(|&(t, d)| (t, d, hi)).collect(),
            applied: 0,
            kinds: Vec::new(),
        }
    }

    fn upto(&mut self, t: f64) {
        while let Some(&(at, distance, hi)) = self.notches.get(self.applied)
            && at <= t + 1e-12
        {
            let kind = self
                .glide
                .notch_at(at, at, y(distance), point(-INF, -INF), point(INF, hi));
            assert_eq!(kind.x, None);
            self.kinds.push(kind.y);
            self.applied += 1;
        }
    }

    /// Every notch applied.
    fn all(mut self) -> Self {
        self.upto(INF);
        self
    }

    fn value(&mut self, t: f64) -> f64 {
        self.upto(t);
        let value = self.glide.value_at(t);
        assert_eq!(value.x, 0.);
        value.y
    }

    fn velocity(&mut self, t: f64) -> f64 {
        self.upto(t);
        self.glide.velocity_at(t).y
    }

    /// A frame at `t`.
    fn sample(&mut self, t: f64) -> f64 {
        self.upto(t);
        self.glide.sample_at(t).y
    }

    fn end(&self) -> f64 {
        self.glide.end()
    }
}

/// When the glide of `notches` ends, once all came.
fn end_of(notches: &[(f64, f64)]) -> f64 {
    Wheel::new(notches).all().end()
}

/// The kinds of the plans the notches made, held ones left out.
fn plans(wheel: &Wheel) -> Vec<Kind> {
    wheel.kinds.iter().flatten().copied().collect()
}

// 1
#[test]
fn one_notch_60hz_frames() {
    let mut wheel = Wheel::new(&[(0., 100.)]);
    let expected = [
        14.68, 31.68, 48.58, 63.79, 76.36, 85.94, 92.59, 96.71, 98.88, 100.,
    ];
    for (frame, expected) in expected.into_iter().enumerate() {
        let value = wheel.sample((frame + 1) as f64 / 60.);
        assert!(close(value, expected, 0.01), "frame {frame}: {value}");
        assert_eq!(wheel.glide.is_done(), frame == 9, "frame {frame}");
    }
    assert_eq!(wheel.sample(10. / 60.), 100.);
}

// 2
#[test]
fn one_notch_shape() {
    let mut wheel = Wheel::new(&[(0., 100.)]);
    assert!(close(wheel.velocity(0.), 750., 0.01));
    assert_eq!(wheel.kinds, [Some(Kind::Push)]);
    assert!(close(wheel.velocity(0.032), 1037.23, 0.01));
    assert!(close(wheel.value(0.032), 30.30, 0.01));
    assert!(close(wheel.end() * 1e3, 166.24, 0.1));
    let wheel = Wheel::new(&[(0., 100.)]).all();
    assert!(close(wheel.glide.value_at(1. / 144.).y, 5.65, 0.01));
    assert!(close(wheel.glide.value_at(1. / 240.).y, 3.29, 0.01));
}

// 3
#[test]
fn distances() {
    for (distance, end_ms, peak) in [
        (33.333, 108., 499.),
        (166.667, 202., 1458.),
        (700., 343., 3796.),
    ] {
        let wheel = Wheel::new(&[(0., distance)]).all();
        let fastest = (0..6000)
            .map(|k| wheel.glide.velocity_at(k as f64 * 1e-4).y)
            .fold(0., f64::max);
        assert!(
            close(wheel.end() * 1e3, end_ms, 1.),
            "{distance}: {}",
            wheel.end()
        );
        assert!(close(fastest, peak, 1.), "{distance}: {fastest}");
        assert_eq!(wheel.glide.value_at(wheel.end()).y, distance);
    }
}

// 4
#[test]
fn exact_arithmetic() {
    for gap in [0.008, 0.02, 0.04, 0.055, 0.12, 0.2, 0.3] {
        for count in 1..=20 {
            let wheel = Wheel::new(&train(count, gap, 100.)).all();
            let total = 100. * count as f64;
            assert_eq!(wheel.glide.target(), y(total), "{count} at {gap}");
            assert_eq!(wheel.glide.value_at(wheel.end() + 1.), y(total));
        }
    }
}

// 5
#[test]
fn monotone_random() {
    for seed in 0..30 {
        let mut rng = StdRng::seed_from_u64(seed);
        let mut t = 0.;
        let mut notches = Vec::new();
        for _ in 0..rng.random_range(3..=25) {
            let distance = [12.5, 33.333, 100., 166.667, 700.][rng.random_range(0..5)];
            notches.push((t, distance));
            t += rng.random_range(0.005..0.3);
        }
        let last: f64 = notches.iter().map(|n| n.1).sum();
        let end = end_of(&notches);
        let mut wheel = Wheel::new(&notches);
        let mut before = 0.;
        let mut k = 0;
        while k as f64 * 2e-4 < end + 0.01 {
            let value = wheel.value(k as f64 * 2e-4);
            assert!(
                value >= before - 1e-9,
                "seed {seed}: back from {before} to {value}"
            );
            assert!(value <= last + 1e-9, "seed {seed}: {value} past {last}");
            before = value;
            k += 1;
        }
        assert!(close(before, last, 1e-9), "seed {seed}");
    }
}

// 6
#[test]
fn carry_speed_continuous() {
    for gap in [0.025, 0.04, 0.1] {
        let mut wheel = Wheel::new(&[]);
        for (i, (t, distance)) in train(30, gap, 100.).into_iter().enumerate() {
            let before = wheel.glide.velocity_at(t).y;
            let kind = wheel.glide.notch_at(t, t, y(distance), open().0, open().1);
            let jump = (wheel.glide.velocity_at(t).y - before).abs();
            if i == 0 {
                assert_eq!(kind.y, Some(Kind::Push));
            } else {
                assert_eq!(kind.y, Some(Kind::Carry), "{gap}: notch {i}");
                assert!(jump < 1e-6, "{gap}: notch {i} steps {jump}");
            }
        }
    }
}

// 7
#[test]
fn push_at_200ms() {
    let mut glide = Glide::new(Instant::now(), None);
    for (i, (t, distance)) in train(30, 0.2, 100.).into_iter().enumerate() {
        let kind = glide.notch_at(t, t, y(distance), open().0, open().1);
        assert_eq!(kind.y, Some(Kind::Push), "notch {i}");
        let expected = if i == 0 { 0.200 } else { 0.280 };
        assert!(close(glide.durations().y, expected, 1e-9), "notch {i}");
    }
}

// 8
#[test]
fn carry_durations() {
    for (gap, carry) in [(0.04, 0.140), (0.12, 0.220)] {
        let mut glide = Glide::new(Instant::now(), None);
        for (i, (t, distance)) in train(6, gap, 100.).into_iter().enumerate() {
            let kind = glide.notch_at(t, t, y(distance), open().0, open().1);
            let (expected, duration) = if i == 0 {
                (Kind::Push, 0.200)
            } else {
                (Kind::Carry, carry)
            };
            assert_eq!(kind.y, Some(expected), "{gap}: notch {i}");
            assert!(
                close(glide.durations().y, duration, 1e-9),
                "{gap}: notch {i}"
            );
        }
    }
}

// 9
#[test]
fn settle_ends() {
    for (count, gap, end_ms) in [
        (3, 0.04, 211.1),
        (5, 0.04, 290.8),
        (10, 0.04, 490.6),
        (5, 0.12, 683.7),
    ] {
        let end = end_of(&train(count, gap, 100.));
        assert!(close(end * 1e3, end_ms, 0.1), "{count} at {gap}: {end}");
    }
}

// 10
#[test]
fn brake_no_turn() {
    let mut notches = train(3, 0.04, 100.);
    notches.push((0.12, -100.));
    let mut wheel = Wheel::new(&notches);
    let at = wheel.value(0.12);
    assert_eq!(wheel.kinds.last(), Some(&Some(Kind::Brake)));
    assert!(close(at, 168.39, 0.01));
    for k in 0..4000 {
        let value = wheel.value(0.12 + k as f64 * 5e-5);
        assert!(value >= at - 1e-9 && value <= 200. + 1e-9, "{k}: {value}");
    }
    assert_eq!(wheel.glide.value_at(wheel.end() + 1.).y, 200.);
    assert!(close(wheel.end() * 1e3, 159.4, 0.1));
}

// 11
#[test]
fn quick_turn() {
    let mut wheel = Wheel::new(&[(0., 100.), (0.06, -100.)]);
    let highest = (0..8000)
        .map(|k| wheel.value(k as f64 * 5e-5))
        .fold(-INF, f64::max);
    assert_eq!(plans(&wheel), [Kind::Push, Kind::Catch]);
    assert!(close(highest, 59.28, 0.01), "{highest}");
    assert!(close(wheel.glide.value_at(wheel.end() + 1.).y, 0., 0.01));
    assert!(close(wheel.end() * 1e3, 198.5, 0.1));
}

// 12
#[test]
fn brake_cap_drops_travel() {
    let mut notches = train(10, 0.025, 100.);
    notches.push((0.25, -100.));
    let wheel = Wheel::new(&notches).all();
    assert_eq!(wheel.kinds.last(), Some(&Some(Kind::Brake)));
    assert!(close(
        wheel.glide.value_at(wheel.end() + 1.).y,
        824.85,
        0.01
    ));
}

// 13
#[test]
fn debounce_edge() {
    for (after_last, kind, rest) in [(0.019, Kind::Carry, 900.), (0.021, Kind::Brake, 875.01)] {
        let mut notches = train(10, 0.04, 100.);
        notches.push((0.36 + after_last, -100.));
        let wheel = Wheel::new(&notches).all();
        assert_eq!(wheel.kinds.last(), Some(&Some(kind)), "{after_last}");
        let value = wheel.glide.value_at(wheel.end() + 1.).y;
        assert!(close(value, rest, 0.01), "{after_last}: {value}");
    }
}

// 14
#[test]
fn edge_soft() {
    let notches = train(10, 0.04, 100.);
    let mut wheel = Wheel::within(&notches, 650.);
    let mut highest = -INF;
    let mut fastest_near = 0.;
    let mut k = 0;
    while k as f64 * 5e-5 < 0.45 {
        let t = k as f64 * 5e-5;
        let value = wheel.value(t);
        highest = f64::max(highest, value);
        if 650. - value <= 5. {
            fastest_near = f64::max(fastest_near, wheel.velocity(t).abs());
        }
        k += 1;
    }
    assert!(highest <= 650. && close(highest, 650., 1e-9), "{highest}");
    assert!(close(wheel.end() * 1e3, 390., 1.), "{}", wheel.end());
    assert!(fastest_near <= 305., "{fastest_near}");
}

// 15
#[test]
fn range_shrink() {
    let at = 19. * 0.025;
    let mut wheel = Wheel::new(&train(19, 0.025, 100.));
    let hi = wheel.value(at) + 40.;
    let kind = wheel
        .glide
        .notch_at(at, at, y(100.), point(-INF, -INF), point(INF, hi));
    assert_eq!(kind.y, Some(Kind::Carry));
    let mut still = None;
    for k in 0..4000 {
        let t = at + k as f64 * 5e-5;
        assert!(wheel.value(t) <= hi + 1e-9);
        if still.is_none() && wheel.velocity(t).abs() < 1. {
            still = Some(t - at);
        }
    }
    let still = still.unwrap();
    assert!(still < 0.020, "{still}");
}

// 16
#[test]
fn pixel_back_steps() {
    for scale in [1., 1.25, 1.5, 1.75] {
        for offset in [0., 0.37, 0.81] {
            for gap in [0.04, 0.12] {
                for count in 1..=12 {
                    for distance in [100., 166.667] {
                        let notches = train(count, gap, distance);
                        let end = end_of(&notches);
                        let mut wheel = Wheel::new(&notches);
                        let mut before = snap((offset + wheel.value(0.)) * scale);
                        let mut k = 1;
                        while (k as f64) / 144. < end + 2. / 144. {
                            let now = snap((offset + wheel.value(k as f64 / 144.)) * scale);
                            assert!(
                                now >= before,
                                "scale {scale}, offset {offset}, {count} x {distance} at {gap}: \
                                 frame {k} back from {before} to {now}"
                            );
                            before = now;
                            k += 1;
                        }
                    }
                }
            }
        }
    }
}

// 17
#[test]
fn reversal_pixels() {
    let mut three_back = train(3, 0.04, 100.);
    three_back.extend([(0.12, -100.), (0.16, -100.), (0.20, -100.)]);
    let with = |mut notches: Vec<(f64, f64)>, notch: (f64, f64)| {
        notches.push(notch);
        notches
    };
    let cases = [
        (with(train(3, 0.04, 100.), (0.12, -100.)), 0),
        (vec![(0., 100.), (0.06, -100.)], 1),
        (vec![(0., 100.), (0.12, -100.)], 1),
        (three_back, 1),
        (with(train(10, 0.04, 100.), (0.40, -100.)), 0),
        (with(train(10, 0.025, 100.), (0.25, -100.)), 0),
        (with(train(10, 0.04, 100.), (0.365, -100.)), 0),
        (
            vec![(0., 100.), (0.06, -100.), (0.12, 100.), (0.18, -100.)],
            3,
        ),
    ];
    for (case, (notches, expected)) in cases.into_iter().enumerate() {
        let end = end_of(&notches);

        // The turns of the motion itself.
        let mut wheel = Wheel::new(&notches);
        let (mut turns, mut way) = (0, 0);
        let mut k = 0;
        while k as f64 * 5e-5 < end + 0.01 {
            let v = wheel.velocity(k as f64 * 5e-5);
            let now = if v > 1. {
                1
            } else if v < -1. {
                -1
            } else {
                0
            };
            if now != 0 && way != 0 && now != way {
                turns += 1;
            }
            if now != 0 {
                way = now;
            }
            k += 1;
        }
        assert_eq!(turns, expected, "case {case}: turns");

        // The turns of what is drawn.
        for scale in [1., 1.5] {
            for offset in [0., 0.37, 0.81] {
                let mut wheel = Wheel::new(&notches);
                let mut before = snap((offset + wheel.value(0.)) * scale);
                let mut steps = Vec::new();
                let mut k = 1;
                while (k as f64) / 144. < end + 2. / 144. {
                    let now = snap((offset + wheel.value(k as f64 / 144.)) * scale);
                    if now != before {
                        steps.push(now > before);
                    }
                    before = now;
                    k += 1;
                }
                let changes = steps.windows(2).filter(|w| w[0] != w[1]).count();
                assert_eq!(
                    changes, expected,
                    "case {case}, scale {scale}, offset {offset}"
                );
            }
        }
    }
}

/// A notch of `distance` px down, dispatched `at`.
fn down(at: Instant, distance: f64) -> Notch {
    let (lo, hi) = open();
    Notch {
        dispatched: at,
        delta: y(distance),
        lo,
        hi,
    }
}

// 18
#[test]
fn first_frame_rezero() {
    let period = Duration::from_nanos(16_666_667);
    let base = Instant::now();
    for phase in 0..24 {
        // A notch anywhere in a frame period; frames are shown on the grid
        // of `base`.
        let dispatched = base + period * 10 + period * phase / 24 + Duration::from_micros(7);
        let mut frame = base + period * 11;
        while frame <= dispatched {
            frame += period;
        }
        let mut glide = Glide::new(dispatched, None);
        glide.notch(&down(dispatched, 100.));
        let first = glide.sample(frame, period).y;
        assert!(close(first, 14.68, 0.01), "phase {phase}: {first}");
        let second = glide.sample(frame + period, period).y;
        assert!(close(second, 31.68, 0.01), "phase {phase}: {second}");
    }
}

// 19
#[test]
fn notch_time() {
    let period = Duration::from_nanos(16_666_667);
    let base = Instant::now();
    let first = base + Duration::from_micros(3_100);
    // Frames shown at base + k periods; the first sample's frame is k = 1.
    let frame = |k: u32| base + period * k;
    let origin = frame(1) - period;
    // From just after the tick that drew frame 3 (just after the frame
    // before it was shown) to just before the next tick.
    for w_us in [1_000_u64, 4_000, 9_000, 15_000, 16_600, 17_000, 18_200] {
        let w = frame(2) + Duration::from_micros(w_us);
        let mut glide = Glide::new(first, None);
        glide.notch(&down(first, 100.));
        for k in 1..=3 {
            glide.sample(frame(k), period);
        }
        let (clock_origin, shown) = glide.clock();
        assert_eq!(clock_origin, Some(origin));
        assert!(close(shown, (frame(3) - origin).as_secs_f64(), 1e-9));

        glide.notch(&down(w, 100.));
        let w_model = (w - origin).as_secs_f64();
        let t0 = glide.starts().y;
        assert!(close(t0, w_model.max(shown), 1e-9), "{w_us}: {t0}");
        assert_eq!(glide.dispatches().y, Some(w));

        glide.sample(frame(4), period);
        let into = glide.clock().1 - t0;
        assert!(
            (0.0150..=0.016667 + 1e-6).contains(&into),
            "{w_us}: the next frame is {into} into the new plan"
        );
    }
}

/// Notches more than a period apart before a glide's first frame, as when
/// the main thread is busy as the glide starts: the first frame shows where
/// the glide is as the last of them comes (the first frame's model time is
/// the last plan's start, never earlier), and no frame after it stands
/// still. Notch times and the first frame in ms from the first notch, at
/// 60 Hz.
#[test]
fn notches_before_a_late_first_frame() {
    let period = Duration::from_nanos(16_666_667);
    let cases: [(&[f64], f64, &[f64]); 5] = [
        (&[0., 30.], 40., &[28.224, 46.741, 70.331]),
        (&[0., 40.], 50., &[38.560]),
        (&[0., 45.], 55., &[43.633, 61.213]),
        (&[0., 20., 40.], 50., &[41.022, 68.110]),
        (&[0., 25., 50., 75.], 85., &[98.663, 140.150, 189.870]),
    ];
    for (notches, first, expected) in cases {
        let base = Instant::now();
        let mut glide = Glide::new(base, None);
        for at in notches {
            glide.notch(&down(after(base, at / 1000.), 100.));
        }
        let total = 100. * notches.len() as f64;
        let mut previous = 0.;
        let mut k = 0;
        loop {
            let present = after(base, first / 1000.) + period * k;
            let value = glide.sample(present, period).y;
            if let Some(&expected) = expected.get(k as usize) {
                assert!(
                    close(value, expected, 0.01),
                    "{notches:?} frame {k}: {value}, not {expected}"
                );
            }
            assert!(
                value > previous,
                "{notches:?} frame {k}: {value} after {previous}"
            );
            if glide.is_done() {
                assert_eq!(value, total);
                break;
            }
            previous = value;
            k += 1;
            assert!(k < 60, "{notches:?}: the glide never settled");
        }
    }
    // A single notch keeps its first frame at one period, however late the
    // frame (spec row 18).
    let base = Instant::now();
    let mut glide = Glide::new(base, None);
    glide.notch(&down(base, 100.));
    let first = glide.sample(after(base, 0.08), period).y;
    assert!(close(first, 14.68, 0.01), "{first}");
}

/// A glide on 6 notches 250 ms apart, dropped whenever it settled, the next
/// one starting from its memory or not. The longest time, between the
/// second notch and the last, it moves under 30 px/s.
fn longest_still(keep: bool) -> f64 {
    let base = Instant::now();
    let gap = 0.25;
    let mut glide: Option<(f64, Glide)> = None;
    let mut memory = None;
    let mut rate = WheelRate::default();
    let (mut still, mut run) = (0_f64, 0.);
    let mut k = 0;
    while k as f64 * 1e-4 <= 5. * gap + 1e-9 {
        let t = k as f64 * 1e-4;
        let notch = (t / gap).round();
        if notch <= 5. && close(t, notch * gap, 1e-9) {
            let at = after(base, t);
            let (start, glide) = glide.get_or_insert_with(|| {
                let memory = if keep { memory.as_ref() } else { None };
                (t, Glide::new(at, memory))
            });
            glide.notch_at(t - *start, t - *start, y(100.), open().0, open().1);
        }
        let speed = match &mut glide {
            Some((start, running)) => {
                running.sample_at(t - *start);
                let speed = running.velocity().y;
                if running.is_done() {
                    memory = Some(running.memory(std::mem::take(&mut rate)));
                    glide = None;
                }
                speed
            }
            None => 0.,
        };
        if t >= gap {
            run = if speed.abs() < 30. { run + 1e-4 } else { 0. };
            still = still.max(run);
        }
        k += 1;
    }
    still
}

// 20
#[test]
fn memory_kept() {
    let kept = longest_still(true);
    let lost = longest_still(false);
    assert!(kept <= 0.025, "{kept}");
    assert!(lost >= 0.080, "{lost}");
}

// 21
#[test]
fn memory_dropped() {
    let base = Instant::now();
    let mut glide = Glide::new(base, None);
    glide.notch(&down(base, 100.));
    let mut t = 0.;
    while !glide.is_done() {
        t += 1e-3;
        glide.sample_at(t);
    }
    let memory = glide.memory(WheelRate::default());
    assert_eq!(memory.last, base);
    assert!(!memory.expired(after(base, 0.4)));
    assert!(memory.expired(after(base, 0.401)));
    let second = after(base, 0.3);
    for (memory, duration) in [(Some(&memory), 0.280), (None, 0.200)] {
        let mut glide = Glide::new(second, memory);
        let kind = glide.notch(&down(second, 100.));
        assert_eq!(kind.y, Some(Kind::Push));
        assert!(close(glide.durations().y, duration, 1e-9));
    }
}

// 22
#[test]
fn retarget_keeps_series() {
    let mut glide = Glide::new(Instant::now(), None);
    for (t, distance) in train(3, 0.04, 100.) {
        glide.notch_at(t, t, y(distance), open().0, open().1);
    }
    let target = glide.target() + y(50.);
    glide.retarget_at(0.1, target);
    assert_eq!(glide.target(), y(350.));
    assert_eq!(glide.intervals().y.len(), 2);
    let kind = glide.notch_at(0.12, 0.12, y(100.), open().0, open().1);
    assert_eq!(kind.y, Some(Kind::Carry));
    assert!(close(glide.durations().y, 0.140, 1e-9));
    let intervals = glide.intervals().y;
    assert_eq!(intervals.len(), 3);
    assert!(
        intervals.iter().all(|gap| close(*gap, 0.04, 1e-9)),
        "{intervals:?}"
    );
    assert_eq!(glide.target(), y(450.));
}

// 23
#[test]
fn rate_multiplier() {
    for (gap, expected) in [
        (0.02, [1., 1., 1., 1., 1.012, 1.096]),
        (0.01, [1., 1., 1., 1.009, 1.205, 1.529]),
    ] {
        let base = Instant::now();
        let mut rate = WheelRate::default();
        for (i, expected) in expected.into_iter().enumerate() {
            let multiplier = rate.multiplier(after(base, i as f64 * gap), 1.);
            assert!(
                close(multiplier, expected, 5e-4),
                "{gap}: {i}: {multiplier}"
            );
        }
    }
}

/// Notches of one detent `gap` apart, accelerated and lead bound in a
/// viewport of `viewport` px. Returns the glide, and the most its target was
/// ahead of it, at every millisecond.
fn accelerated(count: usize, gap: f64, viewport: f64) -> (Glide, f64) {
    let base = Instant::now();
    let mut glide = Glide::new(base, None);
    let mut rate = WheelRate::default();
    let mut applied = 0;
    let mut most_ahead = 0_f64;
    let mut k = 0;
    loop {
        let now = k as f64 * 1e-3;
        while applied < count && applied as f64 * gap <= now + 1e-12 {
            let t = applied as f64 * gap;
            let multiplier = rate.multiplier(after(base, t), 1.);
            let multiplier = lead_bound(multiplier, 100., glide.ahead_at(t).y, viewport);
            glide.notch_at(t, t, y(100. * multiplier), open().0, open().1);
            applied += 1;
        }
        if applied == count && now > glide.end() {
            return (glide, most_ahead);
        }
        most_ahead = most_ahead.max(glide.ahead_at(now).y);
        k += 1;
    }
}

// 24
#[test]
fn accel_totals() {
    for (gap_ms, total, within) in [
        (120., 1000.0, 0.1),
        (40., 1000.0, 0.1),
        (30., 1009.0, 0.1),
        (25., 1056.7, 0.1),
        (20., 1165.2, 0.1),
        (15., 1344.8, 0.1),
        (10., 1468.3, 0.1),
        (11., 1507., 1.),
        (8., 1440., 1.),
        (6., 1388., 1.),
    ] {
        let (glide, _) = accelerated(10, gap_ms / 1e3, 800.);
        let travelled = glide.target().y;
        assert!(close(travelled, total, within), "{gap_ms} ms: {travelled}");
    }
}

// 25
#[test]
fn accel_short_pane() {
    let (glide, _) = accelerated(10, 0.015, 400.);
    assert!(close(glide.target().y, 1082.3, 0.1), "{}", glide.target().y);
}

// 26
#[test]
fn accel_resets() {
    let base = Instant::now();
    let spin = || {
        let mut rate = WheelRate::default();
        for i in 0..10 {
            rate.multiplier(after(base, i as f64 * 0.015), 1.);
        }
        rate
    };
    // Going on at once accelerates; after a pause, or the other way, not.
    assert!(spin().multiplier(after(base, 0.15), 1.) > 1.5);
    assert_eq!(spin().multiplier(after(base, 0.135 + 0.3), 1.), 1.);
    assert_eq!(spin().multiplier(after(base, 0.15), -1.), 1.);
}

// 27
#[test]
fn free_spin_bound() {
    let (glide, most_ahead) = accelerated(100, 0.01, 800.);
    assert!(close(glide.target().y, 14003., 1.), "{}", glide.target().y);
    assert!(most_ahead <= 1215., "{most_ahead}");
}

#[test]
fn lands_on_n_notches_whatever_the_cadence() {
    let mut rng = StdRng::seed_from_u64(7);
    for _ in 0..200 {
        let distance = [12.5, 33.333, 100., 166.667, 700.][rng.random_range(0..5)];
        let count = rng.random_range(1..=30);
        let mut t = 0.;
        let mut glide = Glide::new(Instant::now(), None);
        let mut sum = 0.;
        for _ in 0..count {
            glide.notch_at(t, t, y(distance), open().0, open().1);
            sum += distance;
            t += rng.random_range(0.001..0.5);
        }
        assert_eq!(glide.target(), y(sum));
        assert_eq!(glide.value_at(glide.end().max(t) + 1.), y(sum));
        assert!(close(sum, distance * count as f64, 1e-9));
    }
}

#[test]
fn never_back_never_past_with_edges_and_fine_wheels() {
    // Same-way notches into a range that may cut them, with wheels of
    // finer steps: no frame goes back, and none passes the range or the
    // final target.
    for seed in 0..40 {
        let mut rng = StdRng::seed_from_u64(100 + seed);
        let hi = if seed % 2 == 0 {
            rng.random_range(50.0..2000.)
        } else {
            INF
        };
        let mut notches = Vec::new();
        let mut t = 0.;
        for _ in 0..rng.random_range(3..=40) {
            let distance = [12.5, 33.333, 100., 166.667, 700.][rng.random_range(0..5)];
            notches.push((t, distance));
            t += rng.random_range(0.001..0.3);
        }
        let end = end_of(&notches);
        let mut wheel = Wheel::within(&notches, hi);
        let mut before = 0.;
        let mut k = 0;
        while k as f64 * 5e-4 < end + 0.01 {
            let value = wheel.value(k as f64 * 5e-4);
            assert!(
                value >= before - 1e-9,
                "seed {seed}: back from {before} to {value}"
            );
            assert!(value <= hi + 1e-9, "seed {seed}: {value} past {hi}");
            before = value;
            k += 1;
        }
        let last = wheel.glide.target().y;
        assert!(last <= hi);
        assert_eq!(wheel.glide.value_at(end + 1.).y, last);
    }
}

#[test]
fn finite_when_a_plan_has_almost_no_time() {
    // A fling stopped by a notch back a hair before its target, a fling into
    // a range a hair ahead, and a notch back right at the end: the plans
    // take next to no time, and every value stays finite.
    let mut cases = Vec::new();
    for hair in [0.011, 0.02, 0.5] {
        let mut wheel = Wheel::new(&train(19, 0.025, 100.));
        let at = 19. * 0.025;
        let hi = wheel.value(at) + hair;
        wheel
            .glide
            .notch_at(at, at, y(100.), point(-INF, -INF), point(INF, hi));
        cases.push((wheel, at));

        let mut wheel = Wheel::new(&train(10, 0.01, 700.));
        let at = 0.2;
        let value = wheel.value(at);
        let target = wheel.glide.target().y;
        let kind = wheel
            .glide
            .notch_at(at, at, y(-(target - value) + hair), open().0, open().1);
        assert_eq!(kind.y, Some(Kind::Brake), "{hair}");
        assert!(wheel.glide.durations().y < 1e-3, "{hair}");
        cases.push((wheel, at));
    }
    for (case, (wheel, at)) in cases.iter().enumerate() {
        let glide = &wheel.glide;
        for k in 0..20_000 {
            let t = at + k as f64 * 1e-6;
            let (value, speed) = (glide.value_at(t), glide.velocity_at(t));
            assert!(
                value.y.is_finite() && speed.y.is_finite(),
                "case {case}: {t}"
            );
        }
        assert!(glide.end().is_finite(), "case {case}");
        assert_eq!(glide.value_at(glide.end()), glide.target(), "case {case}");
    }
}

#[test]
fn tiny_and_huge_distances() {
    for distance in [1e-4, 0.009, 0.011, 0.05, 1e5, 1e7, -1e7] {
        let mut wheel = Wheel::new(&[(0., distance), (0.03, distance)]);
        let mut before = 0.;
        for k in 0..2000 {
            let value = wheel.value(k as f64 * 5e-4);
            assert!(value.is_finite(), "{distance}");
            assert!(
                (value - before) * distance.signum() >= -1e-9 * distance.abs().max(1.),
                "{distance}: back from {before} to {value}"
            );
            before = value;
        }
        assert_eq!(wheel.glide.target(), y(distance + distance));
        assert_eq!(
            wheel.glide.value_at(wheel.end() + 1.),
            y(distance + distance)
        );
        assert!(wheel.end() < 1., "{distance}: {}", wheel.end());
    }
}

#[test]
fn a_notch_on_both_axes_moves_each_on_its_own() {
    let base = Instant::now();
    let (mut both, mut across, mut down) = (
        Glide::new(base, None),
        Glide::new(base, None),
        Glide::new(base, None),
    );
    let across_notches = [(0., -33.), (0.03, -33.), (0.2, 33.), (0.21, -33.)];
    let down_notches = [(0., 100.), (0.03, 100.), (0.05, -100.), (0.35, 100.)];
    for (&(t, dx), &(_, dy)) in across_notches.iter().zip(&down_notches) {
        let kinds = both.notch_at(t, t, point(dx, dy), open().0, open().1);
        let x = across.notch_at(t, t, point(dx, 0.), open().0, open().1);
        let y = down.notch_at(t, t, point(0., dy), open().0, open().1);
        assert_eq!(kinds, point(x.x, y.y), "{t}");
    }
    for k in 0..800 {
        let t = k as f64 * 1e-3;
        let expected = point(across.value_at(t).x, down.value_at(t).y);
        assert_eq!(both.value_at(t), expected, "{t}");
    }
    assert_eq!(both.end(), across.end().max(down.end()));
}

/// One sequence of `glide_reference.txt`.
struct Reference {
    axis: usize,
    viewport: f64,
    /// (dispatch in microseconds, distance, lo, hi).
    notches: Vec<(u64, f64, f64, f64)>,
    kinds: String,
    last: f64,
    samples: Vec<f64>,
}

fn references() -> Vec<Reference> {
    let mut references = Vec::new();
    for line in include_str!("glide_reference.txt").lines() {
        let mut words = line.split(' ');
        let (Some(tag), Some(first)) = (words.next(), words.next()) else {
            continue;
        };
        let number = |word: &str| word.parse::<f64>().unwrap();
        match tag {
            "q" => references.push(Reference {
                axis: if first == "x" { 0 } else { 1 },
                viewport: number(words.next().unwrap()),
                notches: Vec::new(),
                kinds: String::new(),
                last: 0.,
                samples: Vec::new(),
            }),
            "n" => {
                let rest: Vec<f64> = words.map(number).collect();
                references.last_mut().unwrap().notches.push((
                    first.parse().unwrap(),
                    rest[0],
                    rest[1],
                    rest[2],
                ));
            }
            "k" => references.last_mut().unwrap().kinds = first.to_string(),
            "f" => references.last_mut().unwrap().last = number(first),
            "s" => {
                references.last_mut().unwrap().samples =
                    std::iter::once(first).chain(words).map(number).collect()
            }
            _ => {}
        }
    }
    references
}

/// `value` on `axis`, 0 on the other.
fn on(axis: usize, value: f64, other: f64) -> Point<f64> {
    if axis == 0 {
        point(value, other)
    } else {
        point(other, value)
    }
}

fn along(point: Point<f64>, axis: usize) -> f64 {
    if axis == 0 { point.x } else { point.y }
}

#[test]
fn the_same_positions_as_the_reference_model() {
    let references = references();
    assert_eq!(references.len(), 50);
    let mut compared = 0;
    for (index, reference) in references.iter().enumerate() {
        let axis = reference.axis;
        let base = Instant::now();
        let mut glide = Glide::new(base, None);
        let mut rate = WheelRate::default();
        let mut applied = 0;
        let mut kinds = String::new();
        for (k, expected) in reference.samples.iter().enumerate() {
            let now = k as f64 * 0.01;
            while let Some(&(us, distance, lo, hi)) = reference.notches.get(applied)
                && us as f64 / 1e6 <= now + 1e-12
            {
                let t = us as f64 / 1e6;
                let mut moved = distance;
                if reference.viewport > 0. {
                    let multiplier =
                        rate.multiplier(base + Duration::from_micros(us), distance / 100.);
                    let ahead = along(glide.ahead_at(t), axis);
                    moved = distance * lead_bound(multiplier, distance, ahead, reference.viewport);
                }
                let kind = glide.notch_at(
                    t,
                    t,
                    on(axis, moved, 0.),
                    on(axis, lo, -INF),
                    on(axis, hi, INF),
                );
                kinds.push(match along_kind(kind, axis) {
                    Some(Kind::Push) => 'p',
                    Some(Kind::Carry) => 'c',
                    Some(Kind::Catch) => 'a',
                    Some(Kind::Brake) => 'b',
                    Some(Kind::Stop) => 's',
                    None => 'h',
                });
                applied += 1;
            }
            let value = glide.value_at(now);
            assert_eq!(along(value, 1 - axis), 0.);
            let value = along(value, axis);
            assert!(
                close(value, *expected, 1e-6),
                "sequence {index}, {now} s: {value}, the reference {expected}"
            );
            compared += 1;
        }
        assert_eq!(applied, reference.notches.len(), "sequence {index}");
        assert_eq!(kinds, reference.kinds, "sequence {index}");
        let last = along(glide.target(), axis);
        assert!(
            close(last, reference.last, 1e-6),
            "sequence {index}: {last}"
        );
    }
    assert!(compared > 4000, "{compared}");
}

fn along_kind(kind: Point<Option<Kind>>, axis: usize) -> Option<Kind> {
    if axis == 0 { kind.x } else { kind.y }
}

/// A notch back on a fast glide whose target the range then puts behind
/// the glide (an area that shrank under it): the glide catches the target,
/// turning once, rather than braking toward a target it has passed, which
/// would take a plan of negative length.
#[test]
fn a_target_the_range_puts_behind_a_brake_is_caught() {
    let mut glide = Glide::new(Instant::now(), None);
    glide.notch_at(0., 0., y(100.), open().0, open().1);
    let x = glide.value_at(0.05).y;
    assert!(close(x, 48.584, 1e-3) && glide.velocity_at(0.05).y > 900.);
    let kind = glide.notch_at(0.05, 0.05, y(-10.), open().0, point(INF, 30.));
    assert_eq!(kind.y, Some(Kind::Catch));
    assert!(glide.durations().y > 0. && glide.end() > 0.05);
    let mut highest = x;
    for k in 0..4000 {
        let value = glide.value_at(0.05 + k as f64 * 1e-4).y;
        assert!(value.is_finite() && value >= 30. - 1e-9, "{k}: {value}");
        highest = highest.max(value);
    }
    assert!(highest < 100., "{highest}");
    assert_eq!(glide.value_at(glide.end()).y, 30.);
}
