//! What the struck instrument, the piano, the drum kit, tuned noise and the additive instrument share: what
//! is heard of a partial, and the sounds of all strikes.

use tonemill_core::node::Activity;
use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use crate::common::activity;
use crate::tools::{Envelope, EnvelopeRates, EnvelopeTimes, Memory, Tail, Voice, Voices};

/// About how loud a frequency seems against others of the same level, for an ear at a usual level.
pub(crate) fn heard(hertz: f64) -> f64 {
    /// Where half of it is lost on the way down and on the way up. All sounds are made equally loud
    /// with this, so a higher first number lets low notes play louder.
    const ENDS: [f64; 2] = [80.0, 14_000.0];

    let [low, high] = ENDS;
    let highs = hertz / high;
    hertz / (hertz + low) / (1.0 + highs * highs)
}

/// How much a tone counts for the loudness of a note that is always about as loud: as much as is [`heard`] of
/// it, but not so little that the whole would have to be raised beyond measure.
pub(crate) fn counted(hertz: f64) -> f64 {
    math::max(heard(hertz), 0.25)
}

/// The velocity at which a strike has the usual tone. Harder ones are brighter, softer ones darker.
pub(crate) const USUAL: f64 = 0.7;

/// The level of a strike against that of the hardest one, as far as `depth` lets the velocity count.
pub(crate) fn strength(velocity: f64, depth: f64) -> f64 {
    /// More makes soft strikes quieter, and the instrument harder to play evenly.
    const RANGE: f64 = 1.6;

    math::powf(velocity, RANGE * depth)
}

/// The share of a partial that is played: from 18 kHz on less and less, and nothing above 20. What
/// nobody hears is left out, so that a note is the same at every rate.
pub(crate) fn audible(hertz: f64) -> f64 {
    math::clamp((20_000.0 - hertz) / 2_000.0, 0.0, 1.0)
}

/// The share of a tone that is played if its pitch can move: what is [`audible`] of it, and nothing at the
/// end of what the sample rate can hold.
pub(crate) fn carried(hertz: f64, rate: f64) -> f64 {
    /// The part of the sample rate below Nyquist in which tones fade out.
    const LAST: f64 = 0.025;

    audible(hertz) * math::clamp((0.5 - hertz / rate) / LAST, 0.0, 1.0)
}

/// Where the sine of a partial begins, by its place among the others: at 0, but up or down by turns
/// that keep them from adding up to a click.
pub(crate) const fn phase(place: usize) -> f64 {
    if (place & (place >> 1)).count_ones() % 2 == 0 {
        0.0
    } else {
        0.5
    }
}

/// The gain of a partial so many octaves above some pitch, in a sound that is raised by `tilt` times
/// 6 dB for each of them.
pub(crate) fn tilted(octaves: f64, tilt: f64) -> f64 {
    /// No partial gets quieter or louder than this, so that a high one does not drown the others.
    const WITHIN: [f64; 2] = [0.03, 4.0];

    if tilt == 0.0 {
        1.0
    } else {
        math::clamp(math::exp2(octaves * tilt), WITHIN[0], WITHIN[1])
    }
}

/// How loud a note is against how it was struck.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Loudness {
    tilt: f64,
    gain: f64,
}

impl Loudness {
    /// That of a note which is raised by `tilt` times 6 dB for each octave above its lowest partial. The ear
    /// hears so much of it where it was struck and where it is, by what its level at the strike followed from.
    pub(crate) fn new([struck, now]: [f64; 2], tilt: f64) -> Self {
        // A bend to where the ear hears more makes it no louder.
        let gain = math::min(struck / now, 1.0);
        Self { tilt, gain }
    }

    /// The gain of a partial so many octaves above the lowest one.
    pub(crate) fn of(self, octaves: f64) -> f64 {
        self.gain * tilted(octaves, self.tilt)
    }
}

/// How often 60 dB are taken away in a second when a key is pressed further down.
pub(crate) fn pressed(pressure: f64) -> f64 {
    /// For a key that is pressed fully. More chokes faster, down to a click.
    const GRIP: f64 = 12.0;

    GRIP * pressure * pressure
}

/// The time in seconds in which something falls by 60 dB that would take `natural` seconds, while
/// something else takes them away `damped` times in a second.
pub(crate) fn seconds(natural: f64, damped: f64) -> f64 {
    1.0 / (1.0 / natural + damped)
}

/// Writes the middle and the side to the left and the right, for each sample as wide and as loud as it is
/// said to be.
pub(crate) fn spread<S: Sample>(
    [left, right]: [&mut [S]; 2],
    [middle, side]: [&[S]; 2],
    [widths, levels]: [&[S]; 2],
) {
    let sound = middle.iter().zip(side);
    let gains = widths.iter().zip(levels);
    let samples = left.iter_mut().zip(right).zip(sound.zip(gains));
    for ((left, right), ((middle, side), (width, level))) in samples {
        let middle = *middle * *level;
        let side = *side * (*width * *level);
        *left = middle - side;
        *right = middle + side;
    }
}

/// The sound of one strike, as [`Strikes`] sees it.
pub(crate) trait Strike<S, const CHANNELS: usize = 2> {
    /// Adds the next samples to its channels, up to a control step of them, while neither the note nor
    /// a parameter moves it any more. `memory` is memory for them.
    fn add_rest(&mut self, sum: [&mut [S]; CHANNELS], memory: [&mut [S]; 3]);

    /// How loud it is, to find out which one gives way.
    fn level(&self) -> f64;

    /// Ends a control step, and tells whether nothing is left of it.
    fn end_step(&mut self) -> bool;
}

/// Whether a sound still has its place.
#[derive(Debug)]
enum Stage {
    Ringing,
    /// It has given way.
    Fading(Envelope),
}

/// The sounds of all strikes, each in the place of its voice, and the sum of them in some channels.
#[derive(Debug)]
pub(crate) struct Strikes<T, S, const CHANNELS: usize = 2> {
    all: Box<[(T, Stage)]>,
    fades: Fades,
    /// The ends of sounds that lost their place in a flood.
    tails: [Tail<S>; CHANNELS],
    /// Memory for a control step: the sum, one sound that fades, and more for what computes them.
    sum: [Box<[S]>; CHANNELS],
    one: [Box<[S]>; CHANNELS],
    memory: [Box<[S]>; 3],
}

impl<S: Sample, T: Strike<S, CHANNELS>, const CHANNELS: usize> Strikes<T, S, CHANNELS> {
    pub(crate) fn new(
        voices: &Voices,
        rate: SampleRate,
        step: ControlStep,
        make: impl Fn() -> T,
    ) -> Self {
        let memory = |()| vec![S::ZERO; step.samples()].into_boxed_slice();
        let places = 0..voices.places();
        Self {
            all: places.map(|_| (make(), Stage::Ringing)).collect(),
            fades: Fades::new(rate, step),
            tails: [(); CHANNELS].map(|()| Tail::new(rate)),
            sum: [(); CHANNELS].map(memory),
            one: [(); CHANNELS].map(memory),
            memory: [(); 3].map(memory),
        }
    }

    /// The sound in a place.
    pub(crate) fn get(&mut self, place: usize) -> &mut T {
        &mut self.all[place].0
    }

    /// The same to look at it.
    pub(crate) fn peek(&self, place: usize) -> &T {
        &self.all[place].0
    }

    /// Whether the sound in a place has given way to another one, and is gone in a moment.
    pub(crate) fn is_fading(&self, place: usize) -> bool {
        matches!(self.all[place].1, Stage::Fading(_))
    }

    /// The sounds in all places, among them what is left in free ones. Those that have given way are gone
    /// with their fade.
    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let left = self
            .all
            .iter_mut()
            .filter(|(_, stage)| !matches!(stage, Stage::Fading(fade) if fade.is_over()));
        left.map(|(sound, _)| sound)
    }

    /// The sound in a free place, which is about to be struck.
    pub(crate) fn begin(&mut self, place: usize) -> &mut T {
        let (sound, stage) = &mut self.all[place];
        *stage = Stage::Ringing;
        sound
    }

    /// Lets the sound in a place fade in a spare one.
    pub(crate) fn give_way(&mut self, from: usize, to: usize) {
        self.all.swap(from, to);
        self.all[to].1 = Stage::Fading(Envelope::fading());
    }

    /// Computes the rest of a fade at once.
    pub(crate) fn finish(&mut self, place: usize) {
        let (sound, stage) = &mut self.all[place];
        let Stage::Fading(fade) = stage else { return };
        let samples = self.fades.step.samples();
        let mut later = 0;
        while !fade.is_over() {
            let mut one = parts(&mut self.one, samples);
            silence(&mut one);
            sound.add_rest(
                one.each_mut().map(|one| &mut **one),
                parts(&mut self.memory, samples),
            );
            let [levels, ..] = parts(&mut self.memory, samples);
            self.fades.process(fade, one, levels);
            for (one, tail) in self.one.iter().zip(&mut self.tails) {
                tail.add(later, one);
            }
            later += samples;
        }
    }

    /// Computes the sum of so many samples of all voices, for each channel, and gives it with memory
    /// for as many. `add` adds those of one sound to the channels, with the same memory.
    pub(crate) fn compute(
        &mut self,
        voices: &Voices,
        samples: usize,
        mut add: impl FnMut(&mut T, &Voice, [&mut [S]; CHANNELS], [&mut [S]; 3]),
    ) -> ([&mut [S]; CHANNELS], [&mut [S]; 3]) {
        let mut sum = parts(&mut self.sum, samples);
        silence(&mut sum);
        for (place, voice) in voices.sounding() {
            let (sound, stage) = &mut self.all[place];
            let memory = parts(&mut self.memory, samples);
            let Stage::Fading(fade) = stage else {
                add(sound, voice, sum.each_mut().map(|sum| &mut **sum), memory);
                continue;
            };
            let mut one = parts(&mut self.one, samples);
            silence(&mut one);
            add(sound, voice, one.each_mut().map(|one| &mut **one), memory);
            let [levels, ..] = parts(&mut self.memory, samples);
            self.fades
                .process(fade, one.each_mut().map(|one| &mut **one), levels);
            for (sum, one) in sum.iter_mut().zip(one) {
                for (sum, one) in sum.iter_mut().zip(one) {
                    *sum += *one;
                }
            }
        }
        for (sum, tail) in sum.iter_mut().zip(&mut self.tails) {
            tail.add_to(sum);
        }
        (sum, parts(&mut self.memory, samples))
    }

    /// How loud the sound in a place is, to find out which one gives way.
    pub(crate) fn level(&self, place: usize) -> f64 {
        let (sound, stage) = &self.all[place];
        match stage {
            Stage::Ringing => sound.level(),
            Stage::Fading(fade) => fade.level() * sound.level(),
        }
    }

    /// Ends a control step of all voices.
    pub(crate) fn end_step(&mut self, voices: &mut Voices) -> Activity {
        let is_silent = voices.end_step_with(|place| {
            let (sound, stage) = &mut self.all[place];
            let is_faded = matches!(stage, Stage::Fading(fade) if fade.is_over());
            sound.end_step() || is_faded
        });
        activity(self.tails.end_step() && is_silent)
    }
}

fn silence<S: Sample>(sound: &mut [&mut [S]]) {
    for channel in sound {
        channel.fill(S::ZERO);
    }
}

/// Memory for so many samples.
fn parts<S, const COUNT: usize>(
    memory: &mut [Box<[S]>; COUNT],
    samples: usize,
) -> [&mut [S]; COUNT] {
    memory.each_mut().map(|part| &mut part[..samples])
}

/// How sounds fade that have given way.
#[derive(Debug)]
struct Fades {
    step: ControlStep,
    rates: EnvelopeRates,
}

impl Fades {
    fn new(rate: SampleRate, step: ControlStep) -> Self {
        // The fade has a time of its own.
        let times = EnvelopeTimes {
            attack: 0.0,
            decay: 0.0,
            release: 0.0,
        };
        Self {
            step,
            rates: times.rates(rate),
        }
    }

    /// Fades the next samples of all channels. `levels` is memory for them.
    fn process<S: Sample, const CHANNELS: usize>(
        &self,
        fade: &mut Envelope,
        sound: [&mut [S]; CHANNELS],
        levels: &mut [S],
    ) {
        let levels = &mut levels[..sound[0].len()];
        fade.process(&self.rates, Line::new(0.0, 0.0, self.step), 0, levels);
        for channel in sound {
            for (sample, level) in channel.iter_mut().zip(&*levels) {
                *sample *= *level;
            }
        }
    }
}
