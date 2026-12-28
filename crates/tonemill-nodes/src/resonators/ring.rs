//! What rings for one note: its resonances, how they move, and how loud they get.

use std::f64::consts::{FRAC_PI_4, SQRT_2, TAU};

use tonemill_core::{Sample, SampleRate, Side, math};

use crate::strike::audible;
use crate::tools::{QUIETEST, TIMES, Voices, number, settle};

/// Resonances of a note.
const COUNT: usize = 6;

/// A number for each of them.
type Lanes = [f64; COUNT];

/// How many octaves they lie above the note: itself, its octaves and its fifths.
///
/// The fifths are those of a keyboard, 2 cents narrower than pure ones. So the fifth of a C is exactly
/// the octave of a G in the same chord. A pure one would beat with it, about once in a second.
const ABOVE: Lanes = [0.0, 1.0, 2.0, 3.0, 19.0 / 12.0, 31.0 / 12.0];

/// What holds for all notes at the end of a control step.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Shared {
    /// The seconds in which a note falls by 60 dB, while it is held and after its end.
    pub(super) decay: f64,
    pub(super) release: f64,
    pub(super) width: f64,
    /// Those of the resonances, from [`levels`].
    pub(super) levels: Lanes,
    /// A gain, which is lower the more notes ring.
    pub(super) crowd: f64,
}

/// The levels of the resonances. The sum of their powers is 1.
pub(super) fn levels(octaves: f64, fifth: f64, brightness: f64) -> Lanes {
    let own = [1.0, octaves, octaves, octaves, fifth, fifth];
    // From 12 dB less for each octave to 6 dB more.
    let tilt = 3.0 * brightness - 2.0;
    let levels: Lanes = std::array::from_fn(|lane| own[lane] * math::exp2(tilt * ABOVE[lane]));
    let power: f64 = levels.iter().map(|level| level * level).sum();
    levels.map(|level| level / power.sqrt())
}

/// How far things get in a control step.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pace {
    pub(super) rate: f64,
    /// Its samples.
    step: usize,
    /// The part of its way that a level still has before it.
    late: f64,
}

impl Pace {
    pub(super) fn new(rate: SampleRate, step: usize) -> Self {
        /// The seconds after which 37% of the way are left. A leap would tick.
        const GLIDE: f64 = 0.01;

        let rate = f64::from(rate.hz());
        let late = math::exp(-number(step) / (GLIDE * rate));
        Self { rate, step, late }
    }

    /// Lets a level go towards another one. If nothing can tick it is there at once.
    pub(super) fn glide(&self, level: f64, wanted: f64, at_once: bool) -> f64 {
        let late = if at_once { 0.0 } else { self.late };
        wanted + (level - wanted) * late
    }
}

/// Numbers that go to others in straight lines.
#[derive(Debug, Clone, Copy)]
struct Way {
    start: Lanes,
    slope: Lanes,
}

impl Way {
    const NONE: Self = Self {
        start: [0.0; COUNT],
        slope: [0.0; COUNT],
    };

    /// They arrive with the last one of so many samples.
    fn new(start: Lanes, to: Lanes, samples: usize) -> Self {
        let slope = std::array::from_fn(|lane| (to[lane] - start[lane]) / number(samples));
        Self { start, slope }
    }

    /// Where they stand after so many samples.
    #[inline]
    fn at(&self, passed: usize) -> Lanes {
        let passed = number(passed);
        std::array::from_fn(|lane| self.start[lane] + self.slope[lane] * passed)
    }
}

/// The resonances in one channel.
///
/// Each one is a point that circles at its pitch while it falls towards 0, and what comes in pushes it
/// along. A first point, which falls soon, pushes the one that rings. So a drum strikes softly, and
/// what lies beside the pitch gets weaker by 12 dB with each octave. With one point it would be 6 dB,
/// and the original would shine through.
#[derive(Debug, Clone, Copy)]
struct Channel {
    side: Side,
    /// The first and the second point, each across and up. What the second one is up is heard.
    points: [[Lanes; 2]; 2],
    /// The levels of the resonances here, before the gain of the note.
    levels: Lanes,
    gains: Way,
}

impl Channel {
    const fn new(side: Side) -> Self {
        Self {
            side,
            points: [[[0.0; COUNT]; 2]; 2],
            levels: [0.0; COUNT],
            gains: Way::NONE,
        }
    }

    /// The mean powers of the first and of the second points.
    fn powers(&self) -> [Lanes; 2] {
        self.points.map(|[across, up]| {
            std::array::from_fn(|lane| {
                f64::midpoint(across[lane] * across[lane], up[lane] * up[lane])
            })
        })
    }
}

#[inline]
fn turned([across, up]: [Lanes; 2], [turn_across, turn_up]: [Lanes; 2]) -> [Lanes; 2] {
    [
        std::array::from_fn(|lane| across[lane] * turn_across[lane] - up[lane] * turn_up[lane]),
        std::array::from_fn(|lane| across[lane] * turn_up[lane] + up[lane] * turn_across[lane]),
    ]
}

/// All that rings for one note.
///
/// A resonance raises a tone at its pitch far more than noise, and the more the longer it rings. So each
/// one is held down to what comes in near its pitch, where near is what the first point lets through. That
/// is much wider than the resonance, so a tone may lie a little beside it, and what plays elsewhere counts
/// for little.
///
/// The memory of what came in fades exactly as the resonance does. So when a tone stops both fall alike,
/// the gain stands still, and the note rings out by its decay.
#[derive(Debug, Clone)]
pub(super) struct Ring {
    channels: Box<[Channel]>,
    /// How the points turn with each sample, across and up.
    turn: [Way; 2],
    /// What the first point keeps with each sample beside the second one, and how much sound pushes it.
    kept: f64,
    push: f64,
    /// Where each resonance lies, from -1 at the left to 1 at the right.
    places: Lanes,
    velocity: f64,
    /// Whether it still hears what comes in.
    pub(super) is_held: bool,
    /// Whether another note has taken its voice, and what is left of its level until it is gone.
    pub(super) gives_way: bool,
    fade: f64,
    /// The gains of the resonances at the end of the control step, before their levels.
    gains: Lanes,
    /// What the power of a first point has to be multiplied with to get the most that may ring.
    most: f64,
    /// The mean power that came in near each pitch, times `most`.
    came: Lanes,
    /// Next to that, the power of what rings, both evened out alike: over half the time of the memory, so
    /// that notes still swell and fade in noise, and then without the last ripple, which would be heard as
    /// another tone.
    means: [Lanes; 2],
    even: [Lanes; 2],
    /// The part of the mean power that a control step leaves.
    left: f64,
    /// Whether nothing rings, so that nothing can tick.
    is_silent: bool,
}

impl Ring {
    pub(super) fn new(sides: impl IntoIterator<Item = Side>) -> Self {
        Self {
            channels: sides.into_iter().map(Channel::new).collect(),
            turn: [Way::NONE; 2],
            kept: 0.0,
            push: 0.0,
            places: [0.0; COUNT],
            velocity: 0.0,
            is_held: false,
            gives_way: false,
            fade: 1.0,
            gains: [0.0; COUNT],
            most: 0.0,
            came: [0.0; COUNT],
            means: [[0.0; COUNT]; 2],
            even: [[0.0; COUNT]; 2],
            left: 0.0,
            is_silent: true,
        }
    }

    /// Begins anew with a pitch in semitones. It has to [go on](Self::go_on) before it rings.
    pub(super) fn start(&mut self, pitch: f64, velocity: f64) {
        /// Steps of this part of a circle never come close to an earlier place.
        const GOLDEN: f64 = 0.618_033_988_749_894_9;
        /// At the very side, a resonance would miss a sound that is on the other one.
        const FARTHEST: f64 = 0.9;

        let mut channels = std::mem::take(&mut self.channels);
        for channel in &mut channels {
            *channel = Channel::new(channel.side);
        }
        *self = Self {
            channels,
            ..Self::new([])
        };
        // They follow from the pitch, so that a repeated note stays where it was.
        self.places = std::array::from_fn(|lane| {
            let turns = GOLDEN * (pitch + number(lane));
            FARTHEST * (2.0 * (turns - turns.floor()) - 1.0)
        });
        self.velocity = velocity;
        self.is_held = true;
    }

    /// Goes on for a control step, at whose end the note has a pitch in hertz.
    pub(super) fn go_on(&mut self, hertz: f64, shared: &Shared, pace: &Pace) {
        /// How fast a note at 440 Hz begins to ring: in a second, what is missing falls so often to
        /// 37%. It goes with the root of the pitch, as low notes lie closer together.
        const ONSET: f64 = 60.0;
        /// The band in hertz of the noise that is as loud behind the resonances as in front of them.
        const BAND: f64 = 20_000.0;
        /// The part of the sample rate below Nyquist in which resonances fade out. Above it they would
        /// fold back.
        const LAST: f64 = 0.025;
        /// How much more power than it came in with a steady tone may get. White noise comes out weaker,
        /// as only a small part of it is near the pitch.
        const TONE: f64 = 10.0;

        let release = math::min(shared.decay, shared.release);
        let seconds = if self.is_held { shared.decay } else { release };
        let fall = TIMES / (seconds * pace.rate);
        self.left = math::exp(-2.0 * fall * number(pace.step));
        let onset = ONSET * (hertz / 440.0).sqrt() / pace.rate;
        self.kept = math::exp(-onset - 2.0 * fall);
        // How much power both points make of noise whose samples have a power of 1.
        let slow = math::exp(-fall);
        let fast = slow * self.kept;
        let both = slow * fast;
        let power = (1.0 + both) / ((1.0 - both) * (1.0 - slow * slow) * (1.0 - fast * fast));
        self.push = (4.0 * BAND / (pace.rate * power)).sqrt();
        if self.is_held {
            // The first point makes this much of a tone at its pitch, half of which turns the other way.
            let tone = 0.5 * self.push / (1.0 - fast);
            self.most = TONE / (tone * tone);
        }

        let pitches = ABOVE.map(|octaves| hertz * math::exp2(octaves));
        let angles = pitches.map(|hertz| TAU * hertz / pace.rate);
        let across = angles.map(|angle| slow * math::cos(angle));
        let up = angles.map(|angle| slow * math::sin(angle));
        // A straight way is a short cut through the circle, so a leap of octaves costs a high note some of
        // its ringing. Bends of a few semitones do not.
        for (way, to) in self.turn.iter_mut().zip([across, up]) {
            let from = way.at(pace.step);
            let from = if self.is_silent { to } else { from };
            *way = Way::new(from, to, pace.step);
        }

        if self.gives_way {
            let steps = Voices::FADE_SECONDS * pace.rate / number(pace.step);
            self.fade = math::max(self.fade - 1.0 / steps, 0.0);
        }
        // It leaves and arrives without a corner, which would tick.
        let fade = self.fade * self.fade * (3.0 - 2.0 * self.fade);
        let before = self.gains;
        self.gains = std::array::from_fn(|lane| {
            let [came, ringing] = self.even.map(|powers| powers[lane]);
            let held = math::max(came, QUIETEST * QUIETEST);
            self.velocity * fade * shared.crowd * (held / (held + ringing)).sqrt()
        });
        for channel in &mut self.channels {
            let from = std::array::from_fn(|lane| channel.levels[lane] * before[lane]);
            channel.levels = std::array::from_fn(|lane| {
                let angle = FRAC_PI_4 * (1.0 + shared.width * self.places[lane]);
                let pan = match channel.side {
                    Side::Left => SQRT_2 * math::cos(angle),
                    Side::Middle => 1.0,
                    Side::Right => SQRT_2 * math::sin(angle),
                };
                let below = math::clamp((0.5 - pitches[lane] / pace.rate) / LAST, 0.0, 1.0);
                let wanted = pan * shared.levels[lane] * audible(pitches[lane]) * below;
                pace.glide(channel.levels[lane], wanted, self.is_silent)
            });
            let to = std::array::from_fn(|lane| channel.levels[lane] * self.gains[lane]);
            let from = if self.is_silent { to } else { from };
            channel.gains = Way::new(from, to, pace.step);
        }
    }

    /// Lets it fade out in a straight line from a sample of the control step on. After that, only its
    /// sound may be computed.
    pub(super) fn finish(&mut self, first: usize, samples: usize) {
        self.is_held = false;
        for way in &mut self.turn {
            *way = Way {
                start: way.at(first),
                ..Way::NONE
            };
        }
        for channel in &mut self.channels {
            channel.gains = Way::new(channel.gains.at(first), [0.0; COUNT], samples);
        }
    }

    /// How loud it is in the loudest channel, as a power.
    pub(super) fn loudness(&self) -> f64 {
        let ringing = &self.even[1];
        let powers = self.channels.iter().map(|channel| {
            let gains = channel.levels.iter().zip(&self.gains);
            let powers = gains.zip(ringing).map(|((level, gain), power)| {
                let gain = level * gain;
                gain * gain * power
            });
            powers.sum()
        });
        powers.fold(0.0, math::max)
    }

    /// Adds what rings in a channel to a stretch, which begins at a sample of the control step.
    pub(super) fn add_to<S: Sample>(
        &mut self,
        channel: usize,
        input: &[S],
        first: usize,
        sound: &mut [S],
    ) {
        let push = if self.is_held { self.push } else { 0.0 };
        let (turn, kept) = (self.turn, self.kept);
        let channel = &mut self.channels[channel];
        let (gains, mut points) = (channel.gains, channel.points);
        for (place, sample) in sound.iter_mut().enumerate() {
            let passed = first + place + 1;
            let turn = [turn[0].at(passed), turn[1].at(passed)];
            let pushed = input.get(place).map_or(0.0, |input| (*input).into() * push);
            let [first, second] = &mut points;
            *first = turned(first.map(|part| part.map(|one| one * kept)), turn);
            first[0] = first[0].map(|across| across + pushed);
            *second = turned(*second, turn);
            for (second, first) in second.iter_mut().zip(first) {
                *second = std::array::from_fn(|lane| second[lane] + first[lane]);
            }
            let (up, gains) = (&second[1], gains.at(passed));
            *sample += S::from_f64((0..COUNT).map(|lane| up[lane] * gains[lane]).sum());
        }
        channel.points = points;
    }

    /// Ends a control step, and tells whether nothing rings.
    pub(super) fn end_step(&mut self, pace: &Pace) -> bool {
        let mut powers = [[0.0; COUNT]; 2];
        for channel in &self.channels {
            for (most, powers) in powers.iter_mut().zip(channel.powers()) {
                // A power that is too large for the numbers here counts as the largest one.
                let powers = powers.map(|power| math::min(power, f64::MAX));
                *most = std::array::from_fn(|lane| math::max(most[lane], powers[lane]));
            }
        }
        let [near, ringing] = powers;
        for lane in 0..COUNT {
            let near = math::min(near[lane] * self.most, f64::MAX);
            self.came[lane] = near + (self.came[lane] - near) * self.left;
            for (part, power) in [self.came[lane], ringing[lane]].into_iter().enumerate() {
                let mean = &mut self.means[part][lane];
                *mean = power + (*mean - power) * (self.left * self.left);
                self.even[part][lane] = pace.glide(self.even[part][lane], *mean, false);
            }
        }

        self.is_silent = settle(&mut self.came, QUIETEST * QUIETEST);
        self.is_silent &= settle(self.means.as_flattened_mut(), QUIETEST * QUIETEST);
        self.is_silent &= settle(self.even.as_flattened_mut(), QUIETEST * QUIETEST);
        for channel in &mut self.channels {
            let points = channel.points.as_flattened_mut().as_flattened_mut();
            self.is_silent &= settle(points, QUIETEST);
        }
        self.is_silent || self.fade <= 0.0
    }
}
