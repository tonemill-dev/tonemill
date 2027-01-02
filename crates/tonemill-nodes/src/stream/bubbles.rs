//! Bubbles that ring, each a short tone that falls silent by itself.

use std::f64::consts::TAU;

use tonemill_core::{ControlStep, Sample, SampleRate, math};

use super::moment::Moment;
use crate::tools::{Point, number};

/// Bubbles that are computed side by side, and the groups of them.
const LANES: usize = 4;
const GROUPS: usize = 8;
/// So many places are kept free for bubbles that are still to come, by letting the softest ones go.
const SPARE: usize = 12;
/// Bubbles that can begin in one control step. That is several times as many as ever do.
const WAITING: usize = 16;

/// Below this level a bubble is let go, and none begins that is softer.
pub(super) const FAINT: f64 = 1e-3;
/// By how much the exponent of its level falls from there on, in the time of the control step that is usual at the
/// rate, and the level at which it is over.
const GOES: f64 = 3.5;
const OVER: f64 = 0.000_03;
/// Above so many hertz nothing rings, at any rate.
const HIGHEST: f64 = 16_000.0;
/// How soon a bubble rings in full, by the exponent for the time in which it rises.
const SWELLS: f64 = 2.46;
/// How much more of a bubble is heard on its own side, and by how many seconds it reaches that side sooner, if it
/// is as far there as can be.
const NEARER: f64 = 0.6;
const SOONER: f64 = 0.000_3;

/// A bubble that comes loose in the water.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bubble {
    /// When it begins to ring, in seconds on the clock.
    pub(super) time: f64,
    /// The pitch with which it begins.
    pub(super) hertz: f64,
    /// Its level if it did not fall.
    pub(super) level: f64,
    /// How fast it falls, by the exponent for a second.
    pub(super) falls: f64,
    /// In how many seconds it is there.
    pub(super) rises: f64,
    /// By how many octaves its pitch rises, and in how many seconds.
    pub(super) bends: f64,
    pub(super) bent: f64,
    /// Where it is, from -1 on the left to 1 on the right.
    pub(super) side: f64,
}

/// All bubbles that ring. There is a fixed number of places for them.
#[derive(Debug, Clone)]
pub(super) struct Bubbles {
    hz: f64,
    /// What each sample leaves of the level of a bubble that is let go.
    goes: f64,
    groups: [Group; GROUPS],
    samples: f64,
    /// Those that begin in this control step, in their order, each with its sample there.
    waiting: [(usize, Ring); WAITING],
    /// How many of these there are, and how many have begun.
    count: usize,
    begun: usize,
}

/// A bubble at one sample.
#[derive(Debug, Default, Clone, Copy)]
struct Ring {
    /// Where its tone is on its circle, how it turns with each sample, and how that turns itself.
    state: Point,
    turn: Point,
    bend: Point,
    course: Course,
    /// What is missing until it rings in full, and what each sample leaves of that.
    missing: f64,
    swells: f64,
    /// How the tone is heard on the left and on the right.
    sides: [Point; 2],
}

/// How the pitch of a bubble bends. Within a control step it goes in a line, as that of
/// [`Carriers`](crate::tools::Carriers) does.
#[derive(Debug, Default, Clone, Copy)]
struct Course {
    /// The angle of a sample at the first pitch and at the present one, and by how much it grows with each sample.
    first: f64,
    angle: f64,
    grows: f64,
    octaves: f64,
    /// How much of its way is behind it, and how much a sample adds.
    way: f64,
    faster: f64,
}

impl Course {
    /// Goes on for so many samples. Gives how the turn has to turn at once and how it does with each of them.
    fn go(&mut self, samples: f64) -> [Point; 2] {
        let (from, before) = (self.angle, self.grows);
        if self.way < 1.0 {
            self.way += samples * self.faster;
            self.angle = self.at(self.way);
        }
        self.grows = (self.angle - from) / samples;
        // Each turn is that of the pitch in the middle of its sample. So small an angle needs neither a sine nor a
        // cosine.
        [0.5 * (self.grows - before), self.grows].map(|up| Point {
            across: 1.0 - 0.5 * up * up,
            up,
        })
    }

    /// The angle of a sample, when so much of the way is behind it.
    fn at(&self, way: f64) -> f64 {
        let way = math::min(way, 1.0);
        self.first * math::exp2(self.octaves * way * way.sqrt())
    }
}

/// Some of them side by side, each number in a row of its own.
#[derive(Debug, Default, Clone, Copy)]
struct Group {
    across: [f64; LANES],
    up: [f64; LANES],
    turn_across: [f64; LANES],
    turn_up: [f64; LANES],
    bend_across: [f64; LANES],
    bend_up: [f64; LANES],
    courses: [Course; LANES],
    missing: [f64; LANES],
    swells: [f64; LANES],
    /// On the left and on the right.
    sides_across: [[f64; LANES]; 2],
    sides_up: [[f64; LANES]; 2],
    is_used: [bool; LANES],
    /// Whether it was let go.
    goes: [bool; LANES],
}

impl Ring {
    /// The bubble at the first sample that it has, which is so many seconds after its beginning, and so many samples
    /// before the end of the control step.
    fn new(bubble: &Bubble, since: f64, left: f64, hz: f64) -> Self {
        let Bubble {
            hertz,
            level,
            falls,
            rises,
            bends,
            bent,
            side,
            ..
        } = *bubble;
        let angle = TAU * hertz;
        let mut course = Course {
            first: angle / hz,
            octaves: bends,
            way: since / bent,
            faster: 1.0 / (bent * hz),
            angle: 0.0,
            grows: 0.0,
        };
        course.angle = course.at(course.way);
        let turn = Point::at(math::exp(-falls / hz), course.angle);
        let [at_once, bend] = course.go(left);
        let late = SOONER * side.abs();
        let hears = |away: f64| {
            let turns = if away > 0.0 { angle * late } else { 0.0 };
            Point::at((0.5 * (1.0 - NEARER * away)).sqrt(), turns)
        };
        let swells = SWELLS / rises;
        Self {
            state: Point::at(level * math::exp(-falls * since), angle * since),
            turn: turn.by(at_once),
            bend,
            course,
            missing: math::exp(-swells * since),
            swells: math::exp(-swells / hz),
            sides: [hears(side), hears(-side)],
        }
    }
}

impl Group {
    fn set(&mut self, lane: usize, ring: &Ring) {
        let Ring {
            state, turn, bend, ..
        } = ring;
        (self.across[lane], self.up[lane]) = (state.across, state.up);
        (self.turn_across[lane], self.turn_up[lane]) = (turn.across, turn.up);
        (self.bend_across[lane], self.bend_up[lane]) = (bend.across, bend.up);
        self.courses[lane] = ring.course;
        (self.missing[lane], self.swells[lane]) = (ring.missing, ring.swells);
        for (side, hears) in ring.sides.iter().enumerate() {
            self.sides_across[side][lane] = hears.across;
            self.sides_up[side][lane] = hears.up;
        }
        self.is_used[lane] = true;
        self.goes[lane] = false;
    }

    /// The square of the level.
    fn power(&self, lane: usize) -> f64 {
        self.across[lane] * self.across[lane] + self.up[lane] * self.up[lane]
    }

    fn let_go(&mut self, lane: usize, goes: f64) {
        self.turn_across[lane] *= goes;
        self.turn_up[lane] *= goes;
        self.goes[lane] = true;
    }

    /// Bends the pitches through the next control step.
    fn bend(&mut self, samples: f64) {
        for lane in 0..LANES {
            if !self.is_used[lane] {
                continue;
            }
            let [at_once, bend] = self.courses[lane].go(samples);
            let turn = Point {
                across: self.turn_across[lane],
                up: self.turn_up[lane],
            };
            let turn = turn.by(at_once);
            (self.turn_across[lane], self.turn_up[lane]) = (turn.across, turn.up);
            (self.bend_across[lane], self.bend_up[lane]) = (bend.across, bend.up);
        }
    }

    /// Lets go what is faint, and gives the places back of what is over.
    fn end_step(&mut self, goes: f64) {
        for lane in 0..LANES {
            if !self.is_used[lane] {
                continue;
            }
            let power = self.power(lane);
            if self.goes[lane] {
                if power < OVER * OVER {
                    (self.across[lane], self.up[lane]) = (0.0, 0.0);
                    self.is_used[lane] = false;
                }
            } else if power < FAINT * FAINT {
                self.let_go(lane, goes);
            }
        }
    }

    /// Adds the next samples of all of them. It is no part of its caller, as the compiler does not compute several
    /// side by side there.
    #[inline(never)]
    fn add_to<S: Sample>(&mut self, [left, right]: [&mut [S]; 2]) {
        let mut now = *self;
        for (left, right) in left.iter_mut().zip(right) {
            let mut heard = [[0.0; LANES]; 2];
            for lane in 0..LANES {
                let there = 1.0 - now.missing[lane];
                let there = there * there;
                let (across, up) = (now.across[lane], now.up[lane]);
                for (side, heard) in heard.iter_mut().enumerate() {
                    let turned =
                        up * now.sides_across[side][lane] - across * now.sides_up[side][lane];
                    heard[lane] = there * turned;
                }
                let (turn_across, turn_up) = (now.turn_across[lane], now.turn_up[lane]);
                now.across[lane] = across * turn_across - up * turn_up;
                now.up[lane] = across * turn_up + up * turn_across;
                let (bend_across, bend_up) = (now.bend_across[lane], now.bend_up[lane]);
                now.turn_across[lane] = turn_across * bend_across - turn_up * bend_up;
                now.turn_up[lane] = turn_across * bend_up + turn_up * bend_across;
                now.missing[lane] *= now.swells[lane];
            }
            let [on_left, on_right] =
                heard.map(|lanes| (lanes[0] + lanes[1]) + (lanes[2] + lanes[3]));
            *left += S::from_f64(on_left);
            *right += S::from_f64(on_right);
        }
        *self = now;
    }
}

impl Bubbles {
    /// None yet, for control steps of this length or parts of them. There is room for what begins in one that is
    /// not longer than usual at the rate.
    pub(super) fn new(rate: SampleRate, step: ControlStep) -> Self {
        Self {
            hz: f64::from(rate.hz()),
            goes: math::exp(-GOES / number(ControlStep::for_rate(rate).samples())),
            samples: number(step.samples()),
            groups: [Group::default(); GROUPS],
            waiting: [(0, Ring::default()); WAITING],
            count: 0,
            begun: 0,
        }
    }

    /// Forgets all of them, as nobody listens.
    pub(super) fn rest(&mut self) {
        self.groups = [Group::default(); GROUPS];
        (self.count, self.begun) = (0, 0);
    }

    /// Begins a control step. What is faint goes, and where little room is left, the softest ones do as well.
    pub(super) fn begin_step(&mut self) {
        (self.count, self.begun) = (0, 0);
        for group in &mut self.groups {
            group.end_step(self.goes);
            group.bend(self.samples);
        }
        for _ in (LANES * GROUPS - SPARE)..self.ringing().count() {
            let power = |(group, lane): &(usize, usize)| self.groups[*group].power(*lane);
            let softest = |one: &_, other: &_| power(one).total_cmp(&power(other));
            if let Some((group, lane)) = self.ringing().min_by(softest) {
                self.groups[group].let_go(lane, self.goes);
            }
        }
    }

    /// The groups and lanes of all that ring and are not let go.
    fn ringing(&self) -> impl Iterator<Item = (usize, usize)> {
        let all = (0..GROUPS).flat_map(|group| (0..LANES).map(move |lane| (group, lane)));
        all.filter(|(group, lane)| {
            let group = &self.groups[*group];
            group.is_used[*lane] && !group.goes[*lane]
        })
    }

    /// Lets a bubble ring from its sample in this control step on, if it is loud enough and there is room for its
    /// pitch.
    pub(super) fn add(&mut self, bubble: &Bubble, moment: &Moment) {
        if bubble.level < FAINT || self.count == WAITING {
            return;
        }
        let highest = bubble.hertz * math::exp2(math::max(bubble.bends, 0.0));
        if highest >= math::min(HIGHEST, 0.5 * self.hz) {
            return;
        }
        let Some((place, since)) = moment.place(bubble.time) else {
            return;
        };
        let after = self.waiting[..self.count].partition_point(|(other, _)| *other <= place);
        self.waiting.copy_within(after..self.count, after + 1);
        self.waiting[after] = (
            place,
            Ring::new(bubble, since, self.samples - number(place), self.hz),
        );
        self.count += 1;
    }

    /// Adds a stretch that begins at sample `first` of the control step.
    pub(super) fn add_to<S: Sample>(&mut self, first: usize, [left, right]: [&mut [S]; 2]) {
        let mut done = 0;
        while done < left.len() {
            while self.begun < self.count && self.waiting[self.begun].0 <= first + done {
                self.start(self.begun);
                self.begun += 1;
            }
            let next = self.waiting[self.begun..self.count].first();
            let end = next.map_or(left.len(), |(place, _)| left.len().min(place - first));
            for group in &mut self.groups {
                if group.is_sounding() {
                    group.add_to([&mut left[done..end], &mut right[done..end]]);
                }
            }
            done = end;
        }
    }

    /// Gives one that has waited a free place. Without one it is not heard, which cannot click.
    fn start(&mut self, which: usize) {
        let ring = self.waiting[which].1;
        for group in &mut self.groups {
            if let Some(lane) = group.is_used.iter().position(|is_used| !is_used) {
                group.set(lane, &ring);
                return;
            }
        }
    }
}

impl Group {
    fn is_sounding(&self) -> bool {
        self.is_used.contains(&true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::whole;

    const HZ: u32 = 48_000;

    fn usual() -> Bubble {
        Bubble {
            time: 0.001,
            hertz: 1_000.0,
            level: 0.5,
            falls: 60.0,
            rises: 0.001_5,
            bends: 0.0,
            bent: 0.02,
            side: 0.0,
        }
    }

    /// Left and right for a fifth of a second, with these bubbles.
    fn heard(bubbles: &[Bubble], hz: u32) -> [Vec<f64>; 2] {
        let rate = SampleRate::new(hz).expect("a valid rate");
        let step = ControlStep::for_rate(rate);
        let mut ringing = Bubbles::new(rate, step);
        let samples = step.samples();
        let mut sides = [0, 1].map(|_| vec![0.0; whole(0.2 * f64::from(hz)) / samples * samples]);
        let [left, right] = &mut sides;
        let parts = left.chunks_mut(samples).zip(right.chunks_mut(samples));
        for (first, (left, right)) in (0..).step_by(samples).zip(parts) {
            let moment = Moment::new(first, samples, f64::from(hz));
            ringing.begin_step();
            for bubble in bubbles {
                ringing.add(bubble, &moment);
            }
            // In two parts, as a stretch can have any length.
            let (left, left_rest) = left.split_at_mut(5);
            let (right, right_rest) = right.split_at_mut(5);
            ringing.add_to(0, [left, right]);
            ringing.add_to(5, [left_rest, right_rest]);
        }
        sides
    }

    #[test]
    fn a_bubble_rings_as_it_is_described() {
        for hz in [8_000, HZ, 192_000] {
            for (bends, side) in [(0.0, 0.0), (1.0, 0.7), (-0.3, -1.0)] {
                let bubble = Bubble {
                    bends,
                    side,
                    ..usual()
                };
                let sides = heard(&[bubble], hz);
                // The cycles since the beginning, by many small steps.
                let cycles = |since: f64| {
                    let step = since / 400.0;
                    let hertz = (0..400).map(|which| {
                        let way = (number(which) + 0.5) * step / bubble.bent;
                        bubble.hertz * math::exp2(bends * math::powf(math::min(way, 1.0), 1.5))
                    });
                    hertz.sum::<f64>() * step
                };
                for (sound, away) in sides.iter().zip([side, -side]) {
                    let late = if away > 0.0 { SOONER * away } else { 0.0 };
                    let level = 0.5 * (0.5 * (1.0 - NEARER * away)).sqrt();
                    for (sample, sound) in sound.iter().enumerate() {
                        let since = number(sample) / f64::from(hz) - bubble.time;
                        if since < 0.0 {
                            assert_eq!(*sound, 0.0);
                            continue;
                        }
                        let there = 1.0 - math::exp(-SWELLS * since / bubble.rises);
                        let left = level * math::exp(-bubble.falls * since);
                        let wave = math::sin(TAU * (cycles(since) - bubble.hertz * late));
                        let expected = there * there * left * wave;
                        // What is faint is let go. The pitch bends in short lines.
                        let most = if left > 2.0 * FAINT {
                            0.01
                        } else {
                            2.0 * FAINT
                        };
                        let away = (sound - expected).abs();
                        assert!(away < most, "{hz}, {side}: {sample}, {away}");
                    }
                    assert_eq!(sound[sound.len() - 1], 0.0, "it is over");
                }
            }
        }
    }

    /// Both tell the ears where it is.
    #[test]
    fn the_near_side_hears_a_bubble_louder_and_its_wave_sooner() {
        for near in [0, 1] {
            let bubble = Bubble {
                side: if near == 0 { -1.0 } else { 1.0 },
                ..usual()
            };
            let sides = heard(&[bubble], HZ);
            let (near, far) = (&sides[near], &sides[1 - near]);
            let power = |sound: &[f64]| sound.iter().map(|one| one * one).sum::<f64>();
            assert!(power(near) > 2.0 * power(far), "{}", bubble.side);
            // By how many samples the far side is later: where both are most alike.
            let alike = |late: usize| -> f64 {
                let pairs = near[24..].iter().zip(&far[late..]);
                pairs.map(|(near, far)| near * far).sum()
            };
            let late = (0..=48).max_by(|one, other| alike(*one).total_cmp(&alike(*other)));
            let late = late.expect("a delay");
            assert!((24 + 7..24 + 20).contains(&late), "{late}");
        }
    }

    /// It would fold back as another tone.
    #[test]
    fn a_bubble_without_room_for_its_pitch_is_not_heard() {
        let at = |hertz, bends| Bubble {
            hertz,
            bends,
            falls: 500.0,
            ..usual()
        };
        for (hz, highest) in [(32_000, 16_000.0), (96_000, HIGHEST), (8_000, 4_000.0)] {
            let is_heard = |bubble| heard(&[bubble], hz)[0].iter().any(|one| *one != 0.0);
            assert!(is_heard(at(0.99 * highest, 0.0)), "{hz}");
            assert!(!is_heard(at(1.01 * highest, 0.0)), "{hz}");
            // This one would get there on its way.
            assert!(!is_heard(at(0.8 * highest, 0.5)), "{hz}");
        }
    }

    /// Whatever has to make room does it softly, and what finds none is left out.
    #[test]
    fn more_bubbles_than_there_is_room_for_do_not_click() {
        // Low ones, so that whatever is heard far above them is a click.
        let many = |count: usize| -> Vec<Bubble> {
            let bubble = |which: usize| Bubble {
                time: 0.000_7 * number(which),
                hertz: 200.0 + 3.0 * number(which),
                level: 0.02 + 0.003 * number(which % 7),
                falls: 15.0,
                ..usual()
            };
            (0..count).map(bubble).collect()
        };
        let edge = |bubbles: &[Bubble]| {
            let [sound, _] = heard(bubbles, HZ);
            let bends = sound.windows(4).map(|four| {
                let [a, b, c, d] = [four[0], four[1], four[2], four[3]];
                (d - 3.0 * c + 3.0 * b - a).abs()
            });
            bends.fold(0.0, math::max)
        };
        let [few, more] = [many(GROUPS * LANES - SPARE), many(200)].map(|many| edge(&many));
        // A tone of this level that broke off would bend by all of it.
        assert!(few < 0.000_5 && more < 0.005, "{few}, {more}");
    }

    /// The denser the water, the more of them begin at once, and the loud ones are those that one hears.
    #[test]
    fn loud_bubbles_find_places_where_many_soft_ones_ring() {
        let soft = |which: usize| Bubble {
            time: 0.000_4 * number(which),
            hertz: 300.0 + 7.0 * number(which),
            level: 0.005,
            falls: 5.0,
            ..usual()
        };
        let loud = |which: usize| Bubble {
            time: 0.05 + 0.000_1 * number(which),
            hertz: 1_000.0 + 100.0 * number(which),
            ..usual()
        };
        let loud: Vec<_> = (0..12).map(loud).collect();
        let all: Vec<_> = (0..100).map(soft).chain(loud.clone()).collect();
        let [alone, among] = [&loud, &all].map(|bubbles| heard(bubbles, HZ)[0].clone());
        let power = |sound: &[f64]| sound.iter().map(|one| one * one).sum::<f64>();
        let apart: Vec<_> = alone
            .iter()
            .zip(&among)
            .map(|(one, other)| one - other)
            .collect();
        let apart = power(&apart) / power(&alone);
        assert!(apart < 0.02, "{apart}");
    }
}
