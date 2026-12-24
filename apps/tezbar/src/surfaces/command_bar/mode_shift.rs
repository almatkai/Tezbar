//! The way from one launcher mode to another: what goes, what comes and how far along it is.
use super::*;
use std::time::{Duration, Instant};
const TIME: Duration = Duration::from_millis(320);
/// Everything in the search bar that a change of mode moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    /// The mode by its badge; a path is typed into the ordinary search.
    pub mode: Mode,
    /// The chips that offer the other modes.
    pub chips: bool,
    /// The list of models in place of the results.
    pub picking: bool,
}
#[derive(Default)]
pub(super) struct ModeShift {
    looks: Option<(Look, Look)>,
    began: Option<Instant>,
}
impl ModeShift {
    /// The next look is simply there: the window has just been opened.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn go(&mut self, to: Look, still: bool, now: Instant) -> Shift {
        let past = |began: Instant| now.saturating_duration_since(began).min(TIME);
        let (from, to) = match self.looks {
            Some((from, last)) if last == to => (from, to),
            Some((from, last)) => {
                // Back to where it came from: from the same point, not from the start.
                let left = self.began.filter(|_| from == to).map(past);
                self.began =
                    Some(left.map_or(now, |past| now.checked_sub(TIME - past).unwrap_or(now)));
                (last, to)
            }
            None => (to, to),
        };
        self.looks = Some((from, to));
        if still || self.began.is_some_and(|began| past(began) == TIME) {
            self.began = None;
        }
        Shift {
            from,
            to,
            x: self
                .began
                .map_or(1., |began| past(began).as_secs_f32() / TIME.as_secs_f32()),
        }
    }
}
fn ease(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Shift {
    pub from: Look,
    pub to: Look,
    /// How far along, 0 to 1; 1 is at rest.
    pub x: f32,
}
impl Shift {
    pub(super) fn moving(&self) -> bool {
        self.x < 1.
    }
    /// How much there is, right now, of a thing that `has` tells the looks with it.
    pub(super) fn presence(&self, has: impl Fn(&Look) -> bool) -> f32 {
        // What goes is gone a little before the end, what comes starts a little later; played
        // backwards it is the same.
        match (has(&self.from), has(&self.to)) {
            _ if !self.moving() => f32::from(u8::from(has(&self.to))),
            (true, true) => 1.,
            (false, false) => 0.,
            (false, true) => ease((self.x - 0.15) / 0.85),
            (true, false) => ease((0.85 - self.x) / 0.85),
        }
    }
    /// The badge or what fills the window is another one.
    pub(super) fn turns(&self) -> bool {
        self.moving() && (self.from.mode != self.to.mode || self.from.picking != self.to.picking)
    }
    /// 0 at both ends and 1 halfway, for as long as the badge changes.
    pub(super) fn pulse(&self) -> f32 {
        if self.moving() && self.from.mode != self.to.mode {
            (self.x * std::f32::consts::PI).sin()
        } else {
            0.
        }
    }
    pub(super) fn mix(&self, from: Hsla, to: Hsla) -> Hsla {
        let (a, b, x) = (Rgba::from(from), Rgba::from(to), ease(self.x));
        let part = |a: f32, b: f32| a + (b - a) * x;
        Rgba {
            r: part(a.r, b.r),
            g: part(a.g, b.g),
            b: part(a.b, b.b),
            a: part(a.a, b.a),
        }
        .into()
    }
}
#[cfg(test)]
mod shift_tests {
    use super::*;
    use ::core::prelude::v1::test;
    const BASIC: Look = Look {
        mode: Mode::Basic,
        chips: true,
        picking: false,
    };
    const AI: Look = Look {
        mode: Mode::Ai,
        chips: false,
        picking: false,
    };
    #[test]
    fn a_shift_runs_once_and_comes_to_rest() {
        let (mut shift, start) = (ModeShift::default(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        assert!(
            !shift.go(BASIC, false, at(0)).moving(),
            "nothing to come from"
        );
        let first = shift.go(AI, false, at(10));
        assert_eq!((first.x, first.presence(|l| l.chips)), (0., 1.));
        let half = shift.go(AI, false, at(170));
        assert!((half.x - 0.5).abs() < 0.01 && half.turns() && half.pulse() > 0.99);
        let end = shift.go(AI, false, at(400));
        assert_eq!((end.x, end.presence(|l| l.chips)), (1., 0.));
        assert_eq!(end.presence(|l| l.mode == Mode::Ai), 1.);
        assert!(!shift.go(AI, false, at(900)).moving());
    }
    #[test]
    fn turning_back_starts_from_where_it_is() {
        let (mut shift, start) = (ModeShift::default(), Instant::now());
        let at = |ms: u64| start + Duration::from_millis(ms);
        shift.go(BASIC, false, at(0));
        shift.go(AI, false, at(0));
        let there = shift.go(AI, false, at(100)).presence(|l| l.chips);
        let back = shift.go(BASIC, false, at(100)).presence(|l| l.chips);
        assert!((there - back).abs() < 0.001 && there < 1., "{there} {back}");
        assert!(!shift.go(BASIC, false, at(201)).moving());
    }
    #[test]
    fn reduced_motion_and_a_fresh_window_show_the_end_at_once() {
        let (mut shift, now) = (ModeShift::default(), Instant::now());
        shift.go(BASIC, false, now);
        assert!(!shift.go(AI, true, now).moving());
        assert!(!shift.go(AI, false, now).moving());
        shift.reset();
        assert!(!shift.go(BASIC, false, now).moving());
    }
}
