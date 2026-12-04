//! Bisim Glide: how a mouse wheel notch moves a scroll area under
//! `WheelScrolling::Smooth`. Bisim's own motion model, in pure math: no
//! window, no clock, no element.
//!
//! Each axis follows one plan: a polynomial of the fifth degree in time that
//! goes from where the glide stands, at its speed and its acceleration, to
//! the target, and arrives there with no speed and no acceleration left. A
//! notch makes a new plan, of one of four kinds:
//!
//! - a push, from rest or nearly: it starts at once at 1.5 times the notch's
//!   distance over its duration and eases out, 200 ms for 100 px, longer for
//!   a longer notch;
//! - a carry, while the wheel spins the same way: it starts at the glide's
//!   own speed and acceleration, so the speed never steps, and lasts the time
//!   between notches plus 100 ms;
//! - a catch, for a notch whose target lies behind the motion: one smooth
//!   turn;
//! - a brake, for a notch against a fast glide: it stops the glide within
//!   80 ms without turning, so a notch back near the end of a fling does not
//!   fly back.
//!
//! No plan passes its target, and none but a catch, in its one turn, moves
//! away from it. N notches land exactly on N times the notch: the target is
//! the old target plus the notch, and a plan that has come within a quarter
//! pixel of its target is there.
//!
//! The planner works in model seconds. [`Glide::notch_at`] and the other
//! `_at` methods take model time directly; [`Glide::notch`] and
//! [`Glide::sample`] map the window's clock onto it. The first sample sets
//! model time so that the first frame shows one whole frame period of
//! motion, whenever in the period the notch came: 14.7 px at 60 Hz.
//!
//! The cadence (the mean of the last four gaps between notches) sets how long
//! a carry lasts and how far a slow roll stretches a push. It outlives a
//! settled glide for 400 ms ([`Memory`]), so a slow roll keeps its pace from
//! one glide to the next. Wheel acceleration ([`WheelRate`], [`lead_bound`])
//! lengthens the notches of a fast spin, up to 2.5 times, but never while
//! the target is already 1.5 viewports ahead.

use crate::{Point, point};
use scheduler::Instant;
use std::time::Duration;

// What the glide feels like. Seconds and logical pixels.

/// How long one notch of D0 glides from rest: longer is softer, shorter
/// snappier.
const T0: f64 = 0.200;
/// The notch distance T0 is for: Windows' default of three lines.
const D0: f64 = 100.;
/// How much longer a farther notch glides: the duration grows as the
/// distance to this power, so a page glides longer than a line, not faster.
const P: f64 = 1. / 3.;
/// The shortest glide from rest, for the smallest notches.
const T_MIN: f64 = 0.100;
/// The longest glide from rest, for the largest notches.
const T_MAX: f64 = 0.400;
/// How fast a push starts, in its distance over its duration: higher leaves
/// the mark sooner.
const B0: f64 = 1.5;
/// Below this share of a push's own start speed a glide counts as nearly at
/// rest, and a notch pushes it instead of carrying it.
const PUSH_FRAC: f64 = 0.25;
/// How much longer than the time between notches a glide lasts: more keeps a
/// slow spin moving between notches, less lets it pause.
const T_PLUS: f64 = 0.100;
/// The shortest carry: how soon a fast spin may end after its last notch.
const T_LO: f64 = 0.140;
/// The longest carry: how long a slow spin may coast after its last notch.
const T_HI: f64 = 0.220;
/// The longest a slow roll's pace may stretch a push.
const T_SLOW: f64 = 0.280;
/// The shortest carry into a target an edge cut: how softly a fling lands at
/// the end of a list.
const T_EDGE: f64 = 0.280;
/// The longest a notch against a fast glide takes to stop it.
const T_BRAKE: f64 = 0.080;
/// The fastest start a plan may take, in its distance over its duration; at
/// this one it only slows down, from the first instant.
const B_MAX: f64 = 4.;
/// A notch back sooner than this after the last one is the wheel's own
/// chatter, not a hand turning back: it is added, and brakes nothing.
const DEBOUNCE: f64 = 0.020;
/// A pause longer than this ends a spin: the cadence starts again.
const GAP: f64 = 0.400;
/// How many of the last gaps between notches the cadence is the mean of: more
/// is steadier, fewer follows a change of pace sooner.
const CADENCE: usize = 4;
/// Slower than this, in px/s, a glide counts as still: a notch back then
/// does not brake.
const V_REST: f64 = 1.;
/// How close to its target a plan must stay to be done; the last frame
/// covers the rest.
const SETTLE: f64 = 0.25;
/// Targets closer than this, in px, are the same target.
const EPS: f64 = 0.01;
/// How fast the wheel's rate forgets earlier detents: shorter needs a
/// steadier spin to accelerate.
const TAU: f64 = 0.100;
/// The wheel's rate, in detents per second, where acceleration starts.
const R0: f64 = 28.;
/// The rate where acceleration reaches its most.
const R1: f64 = 64.;
/// The most acceleration multiplies a notch's distance by.
const M_MAX: f64 = 2.5;
/// While the target is this many viewports ahead of the content, a faster
/// spin moves no farther than a steady one.
const LEAD: f64 = 1.5;

// How the planner computes; nothing a hand can feel.

/// Points of a plan scanned for its end, before the end is narrowed down.
const SCAN: usize = 256;
/// Halvings that narrow down a plan's end.
const BISECTIONS: usize = 50;
/// A plan this short takes no time.
const INSTANT: f64 = 1e-9;

/// What a notch made of an axis's glide, for traces and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    /// From rest, or nearly: a start at once, then an ease out.
    Push,
    /// On from the glide's own speed and acceleration, the same way.
    Carry,
    /// A target behind the motion: one smooth turn.
    Catch,
    /// A notch against a fast glide: it stops ahead, without turning.
    Brake,
    /// At the target already: no motion.
    #[default]
    Stop,
}

/// One axis's motion: a quintic in the share of its duration gone,
/// `x = c0 + c1 s + ... + c5 s^5`, from (x0, v0, a0) at `t0` to the target
/// with no speed or acceleration at `t0 + duration`.
#[derive(Clone, Debug)]
struct Plan {
    t0: f64,
    duration: f64,
    target: f64,
    c: [f64; 6],
    /// When it is done: the last time it is more than SETTLE from its target.
    end: f64,
    kind: Kind,
}

impl Plan {
    /// Standing at `target` from `t0` on.
    fn stop(t0: f64, target: f64) -> Self {
        Self {
            t0,
            duration: INSTANT,
            target,
            c: [target, 0., 0., 0., 0., 0.],
            end: t0,
            kind: Kind::Stop,
        }
    }

    /// An axis no notch has moved: at 0, done before any time.
    fn rest() -> Self {
        Self {
            end: f64::NEG_INFINITY,
            ..Self::stop(0., 0.)
        }
    }

    /// The plan from (x0, v0, a0) at `t0` to `target` over `duration`.
    fn new(t0: f64, x0: f64, v0: f64, a0: f64, target: f64, duration: f64, kind: Kind) -> Self {
        let r = target - x0;
        let v = v0 * duration;
        let a = a0 * duration * duration;
        let c = [
            x0,
            v,
            a / 2.,
            10. * r - 6. * v - 1.5 * a,
            -15. * r + 8. * v + 1.5 * a,
            6. * r - 3. * v - 0.5 * a,
        ];
        let mut plan = Self {
            t0,
            duration,
            target,
            c,
            end: t0,
            kind,
        };
        plan.end = t0 + plan.settles();
        plan
    }

    /// The position at the share `s` of the duration.
    fn x(&self, s: f64) -> f64 {
        let c = &self.c;
        c[0] + s * (c[1] + s * (c[2] + s * (c[3] + s * (c[4] + s * c[5]))))
    }

    /// Seconds from `t0` until the plan stays within SETTLE of its target.
    fn settles(&self) -> f64 {
        if self.duration <= INSTANT {
            return 0.;
        }
        let away = |s: f64| (self.target - self.x(s)).abs() > SETTLE;
        let share = |i: usize| i as f64 / SCAN as f64;
        let Some(last) = (0..=SCAN).rev().find(|&i| away(share(i))) else {
            return 0.;
        };
        if last >= SCAN {
            return self.duration;
        }
        let (mut lo, mut hi) = (share(last), share(last + 1));
        for _ in 0..BISECTIONS {
            let mid = 0.5 * (lo + hi);
            if away(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        hi * self.duration
    }

    /// The share of the duration gone at `t`.
    fn share(&self, t: f64) -> f64 {
        ((t - self.t0).max(0.) / self.duration).min(1.)
    }

    fn running(&self, t: f64) -> bool {
        t < self.end
    }

    fn value(&self, t: f64) -> f64 {
        if !self.running(t) {
            return self.target;
        }
        self.x(self.share(t))
    }

    /// Pixels per second.
    fn velocity(&self, t: f64) -> f64 {
        if !self.running(t) {
            return 0.;
        }
        let s = self.share(t);
        let c = &self.c;
        (c[1] + s * (2. * c[2] + s * (3. * c[3] + s * (4. * c[4] + s * 5. * c[5])))) / self.duration
    }

    /// Pixels per second squared.
    fn accel(&self, t: f64) -> f64 {
        if !self.running(t) {
            return 0.;
        }
        let s = self.share(t);
        let c = &self.c;
        (2. * c[2] + s * (6. * c[3] + s * (12. * c[4] + s * 20. * c[5])))
            / (self.duration * self.duration)
    }
}

/// The pace of one axis's notches: when the last came, which way, and the
/// last few gaps between them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cadence {
    last: Option<Instant>,
    gaps: [f64; CADENCE],
    len: usize,
    sign: i8,
}

impl Cadence {
    /// Whether a notch `sign` dispatched `at` is chatter: back the other way
    /// within DEBOUNCE of the last.
    fn bounces(&self, at: Instant, sign: i8) -> bool {
        self.last
            .is_some_and(|last| self.sign != 0 && self.sign != sign && seconds(at, last) < DEBOUNCE)
    }

    /// Notes a notch that is not chatter. A notch the other way, against
    /// the motion, or after a pause longer than GAP starts a new series.
    fn note(&mut self, at: Instant, sign: i8, reverse: bool) {
        match self.last {
            Some(last) if !reverse && self.sign == sign && seconds(at, last) <= GAP => {
                let gap = seconds(at, last);
                if self.len == CADENCE {
                    self.gaps.copy_within(1.., 0);
                    self.gaps[CADENCE - 1] = gap;
                } else {
                    self.gaps[self.len] = gap;
                    self.len += 1;
                }
            }
            _ => {
                self.len = 0;
                self.sign = sign;
            }
        }
        self.last = Some(at);
    }

    /// The mean gap, once there is one.
    fn mean(&self) -> Option<f64> {
        let gaps = &self.gaps[..self.len];
        (!gaps.is_empty()).then(|| gaps.iter().fold(0., |sum, gap| sum + gap) / gaps.len() as f64)
    }
}

/// One axis: its plan and its cadence.
#[derive(Clone, Debug)]
struct Axis {
    plan: Plan,
    cadence: Cadence,
}

impl Axis {
    fn new(cadence: Cadence) -> Self {
        Self {
            plan: Plan::rest(),
            cadence,
        }
    }

    /// Position, speed and acceleration at `t`.
    fn state(&self, t: f64) -> (f64, f64, f64) {
        if self.plan.running(t) {
            (
                self.plan.value(t),
                self.plan.velocity(t),
                self.plan.accel(t),
            )
        } else {
            (self.plan.target, 0., 0.)
        }
    }

    /// Whether a notch of `distance` px dispatched `at` is the wheel's
    /// chatter: back the other way within DEBOUNCE of the last notch.
    fn chatters(&self, at: Instant, distance: f64) -> bool {
        distance != 0. && self.cadence.bounces(at, if distance > 0. { 1 } else { -1 })
    }

    /// A notch of `distance` px at `t`, dispatched `at`, the target kept
    /// within `lo..hi`. None when the target did not move and the plan goes
    /// on as it was.
    fn notch(&mut self, t: f64, at: Instant, distance: f64, lo: f64, hi: f64) -> Option<Kind> {
        let running = self.plan.running(t);
        let (x, v, a) = self.state(t);
        let old = self.plan.target;

        let sign = if distance > 0. { 1 } else { -1 };
        let bounce = self.chatters(at, distance);
        let moving = v.abs() > V_REST;
        let reverse = moving && (v > 0.) != (distance > 0.) && !bounce;
        if !bounce {
            self.cadence.note(at, sign, reverse);
        }

        // A notch back on a moving glide keeps the notches' sum unless that
        // lies farther ahead than a brake within T_BRAKE reaches.
        let mut target = old + distance;
        let ahead = if v > 0. { 1. } else { -1. };
        if reverse {
            let reach = v.abs() * T_BRAKE / B_MAX;
            if ahead * (target - x) > reach {
                target = x + ahead * reach;
            }
        }

        let kept = target.max(lo).min(hi);
        let cut = (kept - target).abs() > EPS;
        let target = kept;
        // A brake only while the target, kept within the range, still lies
        // ahead: one the range put behind the glide is caught up with.
        let brake = reverse && ahead * (target - x) > 0.;

        if running && (target - old).abs() < EPS {
            return None;
        }
        self.plan = self.plan_to(t, (x, v, a), target, distance, cut, brake);
        Some(self.plan.kind)
    }

    /// The target moved to `target` at `t` by something other than a notch:
    /// no brake, no chatter, and the cadence stays.
    fn retarget(&mut self, t: f64, target: f64) -> Option<Kind> {
        let old = self.plan.target;
        if target == old || (self.plan.running(t) && (target - old).abs() < EPS) {
            return None;
        }
        let state = self.state(t);
        self.plan = self.plan_to(t, state, target, target - old, false, false);
        Some(self.plan.kind)
    }

    /// The plan from `state` at `t` to `target`, for a notch of `distance`.
    fn plan_to(
        &self,
        t: f64,
        (x, v, a): (f64, f64, f64),
        target: f64,
        distance: f64,
        cut: bool,
        brake: bool,
    ) -> Plan {
        let r = target - x;
        if r.abs() < EPS {
            return Plan::stop(t, target);
        }
        let dist = r.abs();
        let dirn = if r > 0. { 1. } else { -1. };
        // Speed and acceleration toward the target.
        let va = v * dirn;
        let aa = a * dirn;
        let mean = self.cadence.mean();

        // A push's duration: by its distance, stretched by a slow roll's pace.
        let mut push_duration = (T0 * (dist / D0).powf(P)).clamp(T_MIN, T_MAX);
        if let Some(mean) = mean {
            push_duration = push_duration.max((mean + T_PLUS).min(T_SLOW));
        }
        let kick = B0 * dist / push_duration;
        let push_speed = PUSH_FRAC * B0 * distance.abs() / T0;

        if brake {
            // The push family's fastest start: from the glide's own speed it
            // only slows down, and stops at the target.
            let duration = B_MAX * dist / va;
            let a0 = dirn * (20. - 8. * B_MAX) * dist / (duration * duration);
            return Plan::new(t, x, v, a0, target, duration, Kind::Brake);
        }
        let (kind, duration, start) = if va < 0. {
            (Kind::Catch, push_duration, va + kick)
        } else if va < push_speed {
            // The kick fades as the glide's own speed rises, so a push turns
            // into a carry with no cliff in between.
            (
                Kind::Push,
                push_duration,
                va.max((1. - va / push_speed) * kick),
            )
        } else {
            // Only an acceleration toward the target carries on: a glide
            // slowing down starts the carry from a steady speed.
            let aa = aa.max(0.);
            let mut duration = mean.map_or(T_HI, |mean| (mean + T_PLUS).clamp(T_LO, T_HI));
            if cut {
                duration = duration.max(T_EDGE);
            }
            // The longest plan that cannot pass its target: the root of
            // 1.5 aa T^2 + 12 va T = 30 dist, in the form that keeps its
            // precision when aa is small.
            let monotone = 60. * dist / (12. * va + (144. * va * va + 180. * aa * dist).sqrt());
            let duration = duration.min(monotone);
            return Plan::new(t, x, v, dirn * aa, target, duration, Kind::Carry);
        };

        // The push family: x = X - R (1 - s)^4 (1 + (4 - b) s), which never
        // moves back for b from 0 to 4.
        let mut duration = duration;
        let mut b = start * duration / dist;
        if b > B_MAX {
            duration = B_MAX * dist / start;
            b = B_MAX;
        }
        Plan::new(
            t,
            x,
            dirn * start,
            dirn * (20. - 8. * b) * dist / (duration * duration),
            target,
            duration,
            kind,
        )
    }
}

/// A notch for [`Glide::notch`].
#[derive(Clone, Debug)]
pub(crate) struct Notch {
    /// When the event was dispatched.
    pub(crate) dispatched: Instant,
    /// The distance on each axis, signed, after acceleration; 0 where the
    /// notch does not move.
    pub(crate) delta: Point<f64>,
    /// Where the target may go, in glide coordinates (0 where the glide
    /// began): the scroll area's range.
    pub(crate) lo: Point<f64>,
    pub(crate) hi: Point<f64>,
}

/// What a settled glide leaves for the next one on the same scroll area:
/// each axis's cadence, and the wheel's rate.
#[derive(Clone, Debug)]
pub(crate) struct Memory {
    pub(crate) cadence: [Cadence; 2],
    pub(crate) rate: WheelRate,
    /// When the glide's last notch was dispatched.
    pub(crate) last: Instant,
}

impl Memory {
    /// Whether a notch at `now` comes after a pause longer than GAP, so the
    /// memory has nothing left to give.
    pub(crate) fn expired(&self, now: Instant) -> bool {
        seconds(now, self.last) > GAP
    }
}

/// A wheel glide on both axes, in glide coordinates: 0 where it began.
#[derive(Clone, Debug)]
pub(crate) struct Glide {
    axes: [Axis; 2],
    /// When the first notch was dispatched: model time 0 until the first
    /// sample.
    first: Instant,
    /// Model time 0 from the first sample on: one frame period before the
    /// first frame is shown.
    origin: Option<Instant>,
    /// The model time of the last frame sampled.
    shown: f64,
    /// When the last notch was dispatched.
    last: Instant,
}

impl Glide {
    /// A glide whose first notch was dispatched at `first`, keeping the
    /// cadence a settled glide left.
    pub(crate) fn new(first: Instant, memory: Option<&Memory>) -> Self {
        let cadence = |axis: usize| memory.map(|memory| memory.cadence[axis].clone());
        Self {
            axes: [
                Axis::new(cadence(0).unwrap_or_default()),
                Axis::new(cadence(1).unwrap_or_default()),
            ],
            first,
            origin: None,
            shown: 0.,
            last: first,
        }
    }

    /// What model time is measured from.
    fn base(&self) -> Instant {
        self.origin.unwrap_or(self.first)
    }

    /// The model time a notch or a retarget at `at` takes effect: when it
    /// came, but never before the frame last shown.
    pub(crate) fn time_of(&self, at: Instant) -> f64 {
        seconds(at, self.base()).max(self.shown)
    }

    /// A notch, at its dispatch time. The kind of plan each axis made; None
    /// where the notch does not move or the plan went on as it was.
    pub(crate) fn notch(&mut self, notch: &Notch) -> Point<Option<Kind>> {
        let t = self.time_of(notch.dispatched);
        self.plan(t, notch.dispatched, notch.delta, notch.lo, notch.hi)
    }

    /// A notch in model seconds: it takes effect at `t`, and was dispatched
    /// at `td`, which the cadence and the chatter rule read.
    #[cfg(test)]
    pub(crate) fn notch_at(
        &mut self,
        t: f64,
        td: f64,
        delta: Point<f64>,
        lo: Point<f64>,
        hi: Point<f64>,
    ) -> Point<Option<Kind>> {
        let at = moved(self.base(), td);
        self.plan(t, at, delta, lo, hi)
    }

    fn plan(
        &mut self,
        t: f64,
        at: Instant,
        delta: Point<f64>,
        lo: Point<f64>,
        hi: Point<f64>,
    ) -> Point<Option<Kind>> {
        self.last = at;
        let [x, y] = &mut self.axes;
        let kind = |axis: &mut Axis, distance: f64, lo: f64, hi: f64| {
            (distance != 0.)
                .then(|| axis.notch(t, at, distance, lo, hi))
                .flatten()
        };
        point(kind(x, delta.x, lo.x, hi.x), kind(y, delta.y, lo.y, hi.y))
    }

    /// Whether a notch of `delta` dispatched `at` is the wheel's chatter on
    /// each axis: back the other way within DEBOUNCE of the last notch.
    /// Such a notch turns nothing around: it is added.
    pub(crate) fn chatters(&self, at: Instant, delta: Point<f64>) -> Point<bool> {
        let [x, y] = &self.axes;
        point(x.chatters(at, delta.x), y.chatters(at, delta.y))
    }

    /// Moves the target to `target` at `at` for something that is not a
    /// notch: a list's end moving while the glide is bound for it.
    pub(crate) fn retarget(&mut self, at: Instant, target: Point<f64>) {
        let t = self.time_of(at);
        self.retarget_at(t, target);
    }

    /// [`Glide::retarget`] in model seconds.
    pub(crate) fn retarget_at(&mut self, t: f64, target: Point<f64>) -> Point<Option<Kind>> {
        let [x, y] = &mut self.axes;
        point(x.retarget(t, target.x), y.retarget(t, target.y))
    }

    /// The position to draw a frame shown at `present`, `period` after the
    /// one before. The first sample sets model time so that it shows one
    /// whole period of motion, or, when a notch came more than a period
    /// after the first before it (a busy start), where the glide stands as
    /// the last plan begins: each axis follows only its last plan, and a
    /// frame before that plan's start would show its start again and again.
    pub(crate) fn sample(&mut self, present: Instant, period: Duration) -> Point<f64> {
        let origin = match self.origin {
            Some(origin) => origin,
            None => {
                let [x, y] = &self.axes;
                let started = x.plan.t0.max(y.plan.t0);
                let first = Duration::try_from_secs_f64(started).map_or(period, |s| s.max(period));
                *self
                    .origin
                    .insert(present.checked_sub(first).unwrap_or(present))
            }
        };
        self.sample_at(seconds(present, origin))
    }

    /// [`Glide::sample`] in model seconds: never earlier than the frame
    /// before.
    pub(crate) fn sample_at(&mut self, t: f64) -> Point<f64> {
        self.shown = self.shown.max(t);
        self.value_at(self.shown)
    }

    /// The position at `t`.
    pub(crate) fn value_at(&self, t: f64) -> Point<f64> {
        let [x, y] = &self.axes;
        point(x.plan.value(t), y.plan.value(t))
    }

    /// The speed at `t`, in px/s.
    #[cfg(test)]
    pub(crate) fn velocity_at(&self, t: f64) -> Point<f64> {
        let [x, y] = &self.axes;
        point(x.plan.velocity(t), y.plan.velocity(t))
    }

    /// How far the target lies from the position at `t`.
    pub(crate) fn ahead_at(&self, t: f64) -> Point<f64> {
        let at = self.value_at(t);
        let target = self.target();
        point((target.x - at.x).abs(), (target.y - at.y).abs())
    }

    /// Where the glide is going.
    pub(crate) fn target(&self) -> Point<f64> {
        let [x, y] = &self.axes;
        point(x.plan.target, y.plan.target)
    }

    /// The speed at the frame last shown, in px/s.
    #[cfg(test)]
    pub(crate) fn velocity(&self) -> Point<f64> {
        self.velocity_at(self.shown)
    }

    /// When the glide is done, in model seconds: the later axis.
    pub(crate) fn end(&self) -> f64 {
        let [x, y] = &self.axes;
        x.plan.end.max(y.plan.end)
    }

    /// Whether the frame last shown was the glide's last.
    pub(crate) fn is_done(&self) -> bool {
        self.shown >= self.end()
    }

    /// What the next glide on this scroll area keeps of this one.
    pub(crate) fn memory(&self, rate: WheelRate) -> Memory {
        let [x, y] = &self.axes;
        Memory {
            cadence: [x.cadence.clone(), y.cadence.clone()],
            rate,
            last: self.last,
        }
    }

    /// The kind of each axis's running plan.
    #[cfg(test)]
    pub(crate) fn kinds(&self) -> Point<Kind> {
        let [x, y] = &self.axes;
        Point {
            x: x.plan.kind,
            y: y.plan.kind,
        }
    }

    /// When each axis's plan began, in model seconds.
    #[cfg(test)]
    pub(crate) fn starts(&self) -> Point<f64> {
        let [x, y] = &self.axes;
        point(x.plan.t0, y.plan.t0)
    }

    /// How long each axis's plan lasts, in seconds.
    #[cfg(test)]
    pub(crate) fn durations(&self) -> Point<f64> {
        let [x, y] = &self.axes;
        point(x.plan.duration, y.plan.duration)
    }

    /// When each axis's cadence last noted a notch.
    #[cfg(test)]
    pub(crate) fn dispatches(&self) -> Point<Option<Instant>> {
        let [x, y] = &self.axes;
        point(x.cadence.last, y.cadence.last)
    }

    /// Each axis's cadence: the gaps it holds, in seconds.
    #[cfg(test)]
    pub(crate) fn intervals(&self) -> Point<Vec<f64>> {
        let [x, y] = &self.axes;
        point(
            x.cadence.gaps[..x.cadence.len].to_vec(),
            y.cadence.gaps[..y.cadence.len].to_vec(),
        )
    }

    /// Model time 0 since the first sample, and the model time last shown.
    #[cfg(test)]
    pub(crate) fn clock(&self) -> (Option<Instant>, f64) {
        (self.origin, self.shown)
    }
}

/// The rate a wheel turns at, in detents per second: a count of detents
/// that leaks away over TAU. One per scroll area.
#[derive(Clone, Debug, Default)]
pub(crate) struct WheelRate {
    e: f64,
    last: Option<Instant>,
    sign: i8,
}

impl WheelRate {
    /// The factor a notch of `detents` (signed; a fraction on a wheel with
    /// finer steps) dispatched `at` multiplies its distance by: 1 up to R0
    /// detents per second, M_MAX from R1, smooth in between. The first notch
    /// and a notch the other way start counting again.
    pub(crate) fn multiplier(&mut self, at: Instant, detents: f64) -> f64 {
        let sign = if detents > 0. { 1 } else { -1 };
        let n = detents.abs();
        match self.last {
            Some(last) if self.sign == sign => self.e *= (-seconds(at, last) / TAU).exp(),
            _ => self.e = 0.,
        }
        // Read at the middle of the notch, so a steady spin reads its rate.
        let rate = (self.e + n / 2.) / TAU;
        self.e += n;
        self.last = Some(at);
        self.sign = sign;
        let u = ((rate - R0) / (R1 - R0)).clamp(0., 1.);
        1. + (M_MAX - 1.) * u * u * (3. - 2. * u)
    }
}

/// `multiplier` cut so that a notch of `distance` adds no extra distance
/// past LEAD viewports ahead of the content, when the target is `ahead` of
/// it already. The notch's own distance is never cut.
pub(crate) fn lead_bound(multiplier: f64, distance: f64, ahead: f64, viewport: f64) -> f64 {
    multiplier.min(((LEAD * viewport - ahead) / distance.abs()).max(1.))
}

/// Seconds from `earlier` to `later`, negative when `later` came first.
fn seconds(later: Instant, earlier: Instant) -> f64 {
    if later >= earlier {
        later.duration_since(earlier).as_secs_f64()
    } else {
        -earlier.duration_since(later).as_secs_f64()
    }
}

/// `base` moved by `seconds`, to the nearest nanosecond.
#[cfg(test)]
fn moved(base: Instant, seconds: f64) -> Instant {
    if !seconds.is_finite() {
        return base;
    }
    let by = Duration::from_nanos((seconds.abs() * 1e9).round() as u64);
    let moved = if seconds >= 0. {
        base.checked_add(by)
    } else {
        base.checked_sub(by)
    };
    moved.unwrap_or(base)
}
