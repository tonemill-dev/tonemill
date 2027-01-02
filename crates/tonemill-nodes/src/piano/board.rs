//! The soundboard, through which every note is heard, and banks of tones as it is one.

use std::f64::consts::{PI, TAU};
use std::ops::Add;
use std::sync::Arc;

use tonemill_core::{ControlStep, Sample, SampleRate, math};

use super::four::{BLOCK, FOURS, Four, LANES, Lanes, Points};
use super::microphones::{LOUD, Microphones, Placed};
use super::numbers::Body;
use super::{Microphone, numbers, uneven};
use crate::tools::{Memory, Point, QUIETEST, number, settle};

/// The level at which nobody hears tones any more: -120 dB.
const OVER: f64 = 1e-6;

/// The highest pitch in hertz that the piano has. Above it, neither strings nor hammers have anything to
/// give.
pub(super) fn highest(rate: SampleRate) -> f64 {
    math::min(9_500.0, 0.45 * f64::from(rate.hz()))
}

/// How often in a second a tone falls to 37% that is tuned or bent beyond that.
pub(super) const GONE: f64 = 2_000.0;

/// Many tones that sounds set in motion, and that fade by themselves.
///
/// They are heard at two microphones. If there is a second sound, each microphone hears what one of them gives.
#[derive(Debug, Clone)]
pub(super) struct Bank<S, const INPUTS: usize> {
    groups: Box<[Group<S, INPUTS>]>,
    /// What is left of all tones with each sample beside their own loss, and what is different from 1.
    kept: [S; 2],
    is_silent: bool,
}

#[derive(Debug, Clone, Copy)]
struct Group<S, const INPUTS: usize> {
    fours: [Tones<S, INPUTS>; FOURS],
    /// The square of the highest gain of them.
    loudest: f64,
}

/// Four tones, with all that a sample needs of them.
#[derive(Debug, Clone, Copy)]
struct Tones<S, const INPUTS: usize> {
    /// Where each one is on its circle, for each sound.
    places: [Points<S>; INPUTS],
    /// How each sample moves it by itself.
    alone: Points<S>,
    /// The same with what all of them lose beside that, as of the last stretch.
    moves: Points<S>,
    /// How it is heard at each microphone.
    gains: [Four<S>; 2],
}

/// One tone of a [`Bank`].
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Tone {
    /// Its turn with each sample.
    pub(super) turn: Point,
    /// How it is heard at each microphone.
    pub(super) gains: [f64; 2],
}

/// How something turns with each sample that has a pitch in hertz and a loss.
pub(super) fn turn(hertz: f64, loss: f64, rate: SampleRate) -> Point {
    let rate = f64::from(rate.hz());
    Point::at(math::exp(-loss / rate), TAU * (hertz / rate))
}

impl<S: Sample, const INPUTS: usize> Bank<S, INPUTS> {
    pub(super) fn new(tones: &[Tone]) -> Self {
        const { assert!(INPUTS == 1 || INPUTS == 2) };
        let empty = Group {
            fours: [Tones {
                places: [Points::ZERO; INPUTS],
                alone: Points::ZERO,
                moves: Points::ZERO,
                gains: [Four::ZERO; 2],
            }; FOURS],
            loudest: 0.0,
        };
        let mut bank = Self {
            groups: vec![empty; tones.len().div_ceil(LANES)].into(),
            kept: [S::ONE, S::ZERO],
            is_silent: true,
        };
        for (group, tones) in bank.groups.iter_mut().zip(tones.chunks(LANES)) {
            for (lane, tone) in tones.iter().enumerate() {
                let gains = &mut group.fours[lane / 4].gains;
                for (gains, gain) in gains.iter_mut().zip(tone.gains) {
                    gains.0[lane % 4] = S::from_f64(gain);
                    group.loudest = math::max(group.loudest, gain * gain);
                }
            }
        }
        // Where there is no tone, nothing is left of what comes in.
        let none = std::iter::repeat(Point::ZERO);
        bank.turn_by(tones.iter().map(|tone| tone.turn).chain(none));
        bank
    }

    /// Gives the tones other turns, in their order.
    pub(super) fn turn_by(&mut self, turns: impl IntoIterator<Item = Point>) {
        let mut turns = turns.into_iter();
        for group in &mut self.groups {
            for (lane, turn) in (0..LANES).zip(turns.by_ref()) {
                group.fours[lane / 4].alone.set(lane % 4, turn - Point::ONE);
            }
        }
    }

    /// Lets each microphone hear the tones as loud as is said, in their order.
    pub(super) fn hear_by(&mut self, gains: impl IntoIterator<Item = [f64; 2]>) {
        let mut gains = gains.into_iter();
        for group in &mut self.groups {
            group.loudest = 0.0;
            for (lane, both) in (0..LANES).zip(gains.by_ref()) {
                for (gains, gain) in group.fours[lane / 4].gains.iter_mut().zip(both) {
                    gains.0[lane % 4] = S::from_f64(gain);
                    group.loudest = math::max(group.loudest, gain * gain);
                }
            }
        }
    }

    /// All numbers that it holds.
    #[cfg(test)]
    pub(super) fn held(&self) -> impl Iterator<Item = f64> {
        let fours = self.groups.iter().flat_map(|group| &group.fours);
        let places = fours.flat_map(|tones| tones.places);
        places.flat_map(|places| places.each().map(|place| [place.across, place.up]).concat())
    }

    /// Adds something to the loss of all of them from now on.
    pub(super) fn damp(&mut self, loss: f64, rate: SampleRate) {
        let kept = math::exp(-loss / f64::from(rate.hz()));
        self.kept = [kept, kept - 1.0].map(S::from_f64);
    }

    /// Takes over all that rings in a bank of the same tones, which is silent then.
    pub(super) fn take(&mut self, from: &mut Self) {
        if from.is_silent {
            return;
        }
        for (group, from) in self.groups.iter_mut().zip(&from.groups) {
            for (tones, from) in group.fours.iter_mut().zip(&from.fours) {
                for (place, from) in tones.places.iter_mut().zip(&from.places) {
                    place.across += from.across;
                    place.up += from.up;
                }
            }
        }
        self.is_silent = false;
        from.reset();
    }

    /// Lets sounds move the tones, and adds what they give to two channels, with a gain for each
    /// sample.
    pub(super) fn add(
        &mut self,
        inputs: [&[S]; INPUTS],
        gain: impl Fn(usize) -> S,
        mut output: [&mut [S]; 2],
    ) {
        let mut samples = inputs.iter().copied().flatten();
        if self.is_silent && samples.all(|sample| *sample == S::ZERO) {
            return;
        }
        self.is_silent = false;
        let [kept, lost] = self.kept.map(Four::all);
        for tones in self.groups.iter_mut().flat_map(|group| &mut group.fours) {
            tones.moves = Points {
                across: tones.alone.across * kept + lost,
                up: tones.alone.up * kept,
            };
        }
        let frames = output[0].len();
        for from in (0..frames).step_by(BLOCK) {
            let block = from..frames.min(from + BLOCK);
            let mut sums = [[Four::ZERO; 2]; BLOCK];
            for (sums, at) in sums.iter_mut().zip(block.clone()) {
                *sums = self.next(inputs.map(|input| input[at]));
            }
            // In a loop of its own. In the one above, the compiler would also compute all that leads to a
            // sum in the halves that it begins with.
            for (sums, at) in sums.iter().zip(block) {
                for (output, sum) in output.iter_mut().zip(sums) {
                    output[at] += gain(at) * sum.sum();
                }
            }
        }
    }

    /// The next sample in the middle and at the sides, each in four parts.
    ///
    /// To compute many samples of some tones and then those of others would be slower. Each sample needs
    /// the one before, so a processor that computes much at once would wait for that, and others have too
    /// few registers for the tones.
    #[expect(
        clippy::inline_always,
        reason = "a call for each sample hands the sums over in memory"
    )]
    #[inline(always)]
    fn next(&mut self, inputs: [S; INPUTS]) -> [Four<S>; 2] {
        let inputs = inputs.map(Four::all);
        let mut heard = [Four::ZERO; 2];
        for tones in self.groups.iter_mut().flat_map(|group| &mut group.fours) {
            let mut ups = [Four::ZERO; INPUTS];
            for ((up, place), input) in ups.iter_mut().zip(&mut tones.places).zip(inputs) {
                *place = place.moved(tones.moves);
                place.across += input;
                *up = place.up;
            }
            for (side, heard) in heard.iter_mut().enumerate() {
                *heard += ups[side % INPUTS] * tones.gains[side];
            }
        }
        heard
    }
}

impl<S: Sample, const INPUTS: usize> Memory for Bank<S, INPUTS> {
    fn reset(&mut self) {
        for tones in self.groups.iter_mut().flat_map(|group| &mut group.fours) {
            tones.places = [Points::ZERO; INPUTS];
        }
        self.is_silent = true;
    }

    fn end_step(&mut self) -> bool {
        let is_over = |group: &Group<S, INPUTS>| {
            let of = |which: usize| Lanes(group.fours.map(|tones| tones.places[which])).power();
            let power: f64 = (0..INPUTS).map(of).sum();
            group.loudest * power < OVER * OVER
        };
        if !self.is_silent && self.groups.iter().all(is_over) {
            self.reset();
        }
        if !self.is_silent {
            // High tones are gone long before the low ones, and would stay next to nothing.
            let fours = self.groups.iter_mut().flat_map(|group| &mut group.fours);
            fours
                .flat_map(|tones| &mut tones.places)
                .for_each(Points::settle);
        }
        self.is_silent
    }
}

/// The way of the waves across the soundboard. High ones run faster than low ones, so a note builds up
/// within some thousandths of a second and nothing cracks. Steady tones pass as they are.
#[derive(Debug)]
pub(super) struct Crossing {
    /// How far each turn holds back.
    holds: f64,
    parts: [[Part; AT_ONCE]; PASSES],
}

/// The parts of the way that waves take across the soundboard. Each one turns a sound twice.
const CROSSINGS: usize = PASSES * AT_ONCE;
/// How many of them are computed in one pass over the sound. Each one has to wait for its last sample, and
/// the processor computes the others meanwhile. It does not look far enough ahead for all of them.
const AT_ONCE: usize = 3;
const PASSES: usize = 2;

/// What came last before the first turn of a part, after it, and after the second one, on each of two
/// channels. They are in `f64` for every type of sample: at so low a pitch `f32` would add noise.
type Part = [[f64; 2]; 3];

impl Crossing {
    /// How far a tone at a pitch in hertz is behind when it has crossed. Its level stays.
    pub(super) fn gives(hertz: f64, rate: SampleRate) -> Point {
        let holds = Self::holds(rate);
        let back = Point::at(1.0, -TAU * hertz / f64::from(rate.hz()));
        let turn = (Point::ONE * holds + back).over(Point::ONE + back * holds);
        (0..2 * CROSSINGS).fold(Point::ONE, |way, _| way.by(turn))
    }

    fn holds(rate: SampleRate) -> f64 {
        /// At a sample rate without this pitch, what crosses would grow without end.
        const HIGHEST: f64 = 0.45;

        let crosses = math::min(numbers::CROSSES / f64::from(rate.hz()), HIGHEST);
        let slope = math::tan(PI * crosses);
        (slope - 1.0) / (slope + 1.0)
    }

    pub(super) fn new(rate: SampleRate) -> Self {
        Self {
            holds: Self::holds(rate),
            parts: Default::default(),
        }
    }

    /// All numbers that it holds.
    #[cfg(test)]
    pub(super) fn held(&self) -> impl Iterator<Item = f64> {
        let parts = self.parts.as_flattened().as_flattened();
        parts.as_flattened().iter().copied()
    }

    pub(super) fn process<S: Sample>(&mut self, [one, other]: [&mut [S]; 2]) {
        let holds = self.holds;
        for parts in &mut self.parts {
            let mut now = *parts;
            for (one, other) in one.iter_mut().zip(&mut *other) {
                let mut sound = [*one, *other];
                for [came, between, went] in &mut now {
                    let comes: [f64; 2] = sound.map(S::into);
                    let turned = [0, 1].map(|of| holds * (comes[of] - between[of]) + came[of]);
                    *went = [0, 1].map(|of| holds * (turned[of] - went[of]) + between[of]);
                    (*came, *between) = (comes, turned);
                    sound = went.map(S::from_f64);
                }
                [*one, *other] = sound;
            }
            *parts = now;
        }
    }

    /// Ends a control step. What is next to nothing would go round in it forever, and keep the soundboard awake.
    pub(super) fn end_step(&mut self) {
        let parts = self.parts.as_flattened_mut().as_flattened_mut();
        settle(parts.as_flattened_mut(), QUIETEST);
    }

    /// Forgets what is left.
    pub(super) fn rest(&mut self) {
        self.parts = Default::default();
    }
}

/// How often in a second a tone of the soundboard falls to 37%, for its pitch in hertz.
pub(super) fn loss(hertz: f64) -> f64 {
    numbers::BOARD_LOSS + numbers::BOARD_LOSS_RISES * hertz
}

/// The tones of the soundboard.
///
/// There are so many that they overlap, more so towards the top. This one curve decides how loud a
/// partial is, how fast it fades, by how much it is out of tune and where it is heard, and it gives the
/// knock its body.
#[derive(Debug)]
pub(super) struct Board {
    pub(super) body: &'static Body,
    rate: SampleRate,
    tones: Box<[BoardTone]>,
    levels: Box<[[f64; 2]]>,
    microphones: Microphones,
}

#[derive(Debug, Clone, Copy)]
struct BoardTone {
    hertz: f64,
    loss: f64,
    /// How easily the bridge moves it, against the others.
    strength: f64,
    turn: Point,
    /// What is heard of it at both microphones in their usual place.
    gains: [f64; 2],
}

impl Board {
    /// As a pair of microphones hears it in its usual place, for which all keys are even.
    pub(super) fn new(body: &'static Body, rate: SampleRate) -> Self {
        let highest = highest(rate);
        let mut tones = Vec::new();
        let mut place = numbers::LOWEST;
        for index in 0_u32.. {
            let apart = math::max(numbers::SPACING, numbers::CLOSEST * place);
            if place > highest {
                break;
            }
            let of = |what| uneven::by_chance(body, u64::from(index), what);
            let hertz = place + 0.5 * numbers::SCATTER * apart * of(uneven::BOARD_PITCH);
            let loss = loss(hertz);
            // So that all pitches are as loud on the average. All swing the same way at first, as at the
            // bridge of a real board. If some went the other way, there would be pitches at which they
            // cancel, and a note there would fade and come back before it rings steadily.
            let level = (1.0 + 0.4 * of(uneven::BOARD_LEVEL)) * (loss * apart).sqrt();
            tones.push(BoardTone {
                hertz,
                loss,
                strength: 1.0 + 0.7 * of(uneven::BOARD_STRENGTH),
                turn: turn(hertz, loss, rate),
                gains: [level; 2],
            });
            place += apart;
        }
        let all: Vec<_> = tones
            .iter()
            .map(|tone| [tone.hertz, tone.gains[0]])
            .collect();
        let heard = |levels: &[[f64; 2]]| {
            let usual = Placed::at(Microphone::default());
            let step = ControlStep::for_rate(rate);
            Microphones::new(body.case, rate, step, levels, usual, Arc::default())
        };
        let microphones = heard(&all);
        for (tone, heard) in tones.iter_mut().zip(&microphones.tones) {
            tone.gains = heard.map(|level| level.now);
        }
        let mut board = Self {
            body,
            rate,
            tones: tones.into(),
            levels: all.into(),
            microphones,
        };
        // As loud as what moves it, in the middle of its range.
        let probes = 64;
        let power: f64 = (0..probes)
            .map(|probe| {
                let hertz = 200.0 * math::exp2(3.0 * number(probe) / number(probes));
                let [left, right] = board.gives(hertz);
                f64::midpoint(left.power(), right.power())
            })
            .sum();
        let usual = (power / number(probes)).sqrt();
        for tone in &mut board.tones {
            tone.gains = tone.gains.map(|gain| gain / usual);
        }
        for [_, level] in &mut board.levels {
            *level /= usual;
        }
        board.microphones = heard(&board.levels);
        board
    }

    /// The pitch of each tone in hertz, and how loud it is before a place makes it uneven.
    pub(super) fn levels(&self) -> &[[f64; 2]] {
        &self.levels
    }

    /// The microphones in their usual place.
    pub(super) fn microphones(&self) -> &Microphones {
        &self.microphones
    }

    pub(super) fn rate(&self) -> SampleRate {
        self.rate
    }

    /// What it gives at both microphones in their usual place for a tone at a pitch in hertz.
    pub(super) fn gives(&self, hertz: f64) -> [Point; 2] {
        let mut sum = [Point::default(); 2];
        for (index, tone) in self.tones.iter().enumerate() {
            let gives = self.gives_one(index, hertz);
            for (sum, gain) in sum.iter_mut().zip(tone.gains) {
                *sum = *sum + gives * gain;
            }
        }
        sum
    }

    /// The power that it gives of a pitch in hertz without the pattern of a place.
    pub(super) fn gives_even(&self, hertz: f64) -> f64 {
        let levels = self.levels.iter().enumerate();
        let gives = levels.map(|(tone, [_, level])| self.gives_one(tone, hertz) * (LOUD * level));
        gives.fold(Point::ZERO, Point::add).power()
    }

    /// What one of its tones gives of a pitch in hertz, at a level of 1.
    pub(super) fn gives_one(&self, tone: usize, hertz: f64) -> Point {
        let turn = self.tones[tone].turn;
        let back = Point::at(1.0, -TAU * hertz / f64::from(self.rate.hz()));
        // A tone that turns either way, as the part that is up is heard.
        let one = Point::ONE.over(Point::ONE - turn.by(back));
        let other = Point::ONE.over(Point::ONE - turn.mirrored().by(back));
        (one - other).by(Point {
            across: 0.0,
            up: -0.5,
        })
    }

    /// What the board as a whole gives of a pitch in hertz, beside all that is uneven about it.
    pub(super) fn colors(&self, hertz: f64) -> f64 {
        let around = |[decibels, at]: [f64; 2]| {
            let away = math::log2(hertz / at) / numbers::BOARD_WIDE;
            decibels * math::exp(-away * away)
        };
        let below = self.body.board_from / hertz;
        let below = below * below * below * below;
        math::db_to_gain(around(self.body.board_bass) + around(self.body.board_dip)) / (1.0 + below)
    }

    /// How much more than usual it takes from a tone that lasts, at a pitch in hertz.
    pub(super) fn ends(&self, hertz: f64) -> f64 {
        let away = math::log2(hertz / self.body.board_bass[1]) / numbers::BOARD_WIDE;
        1.0 + self.body.lasting_bell * math::exp(-away * away)
    }

    /// How easily the bridge moves at a pitch in hertz, against its average, and how far that is behind.
    /// The one lets strings fade, and the other puts them out of tune.
    pub(super) fn yields(&self, hertz: f64) -> Point {
        let mut sum = Point::default();
        for (index, tone) in self.tones.iter().enumerate() {
            let wide = tone.loss / TAU;
            let next = self.tones.get(index + 1).unwrap_or(tone).hertz;
            let last = self.tones[index.saturating_sub(1)].hertz;
            let apart = (next - last) / 2.0;
            let away = Point {
                across: 1.0,
                up: (hertz - tone.hertz) / wide,
            };
            sum = sum + Point::ONE.over(away) * (tone.strength * apart / (PI * wide));
        }
        sum
    }

    /// It as a bank.
    pub(super) fn bank<S: Sample, const INPUTS: usize>(&self) -> Bank<S, INPUTS> {
        let tones = self.tones.iter().map(|tone| Tone {
            turn: tone.turn,
            gains: tone.gains,
        });
        Bank::new(&tones.collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// High tones of the soundboard are gone long before the lowest ones.
    #[test]
    fn a_quick_tone_beside_a_slow_one_fades_to_nothing() {
        let rate = SampleRate::new(48_000).expect("a valid rate");
        let tones = [[50.0, 1.0], [5_000.0, 500.0]].map(|[hertz, loss]| Tone {
            turn: turn(hertz, loss, rate),
            gains: [1.0; 2],
        });
        let mut bank = Bank::<f32, 1>::new(&tones);
        let mut sound = [1.0; 32];
        for step in 0..1_500 {
            let mut heard = [[0.0; 32]; 2];
            bank.add(
                [&sound],
                |_| 1.0,
                heard.each_mut().map(|side| &mut side[..]),
            );
            sound = [0.0; 32];
            assert!(!bank.end_step(), "the slow one rings");
            let least = f64::from(f32::MIN_POSITIVE);
            let mut held = bank.held();
            assert!(
                held.all(|held| held == 0.0 || held.abs() >= least),
                "{step}"
            );
        }
    }
}
