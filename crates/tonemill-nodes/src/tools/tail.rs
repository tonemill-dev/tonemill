//! Sound that is computed ahead of its time.

use tonemill_core::{Sample, SampleRate};

use super::memory::{Memory, QUIETEST, settle};
use super::voices::Voices;
use super::whole;

/// The ends of voices that lost their place, for one channel.
///
/// In a flood of notes, an instrument has to finish a voice at once: see
/// [`VoiceAction::Finish`](super::VoiceAction::Finish). It computes the rest of the fade into this
/// tail, which then plays along with the voices. Any number of ends add up in it.
///
/// ```
/// # use tonemill_core::SampleRate;
/// # use tonemill_nodes::tools::{Memory, Tail};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let mut tail = Tail::<f32>::new(rate);
///
/// // A voice that falls from 0.24 to 0 in 240 samples, computed 32 at a time.
/// let mut place = 0;
/// for part in (0..240_u8).collect::<Vec<_>>().chunks(32) {
///     let sound: Vec<_> = part.iter().map(|passed| 0.001 * f32::from(240 - passed)).collect();
///     tail.add(place, &sound);
///     place += sound.len();
/// }
///
/// // It follows from the next sample on.
/// let mut sound = [0.5; 32];
/// tail.add_to(&mut sound);
/// assert_eq!(sound[0], 0.5 + 0.24);
/// assert!(!tail.end_step());
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Tail<S> {
    /// A ring.
    sound: Box<[S]>,
    next: usize,
    /// How many samples from the next one on may hold sound.
    left: usize,
}

impl<S: Sample> Tail<S> {
    /// Room for the fade of a voice, at the rate at which the voices are computed.
    #[must_use]
    pub fn new(rate: SampleRate) -> Self {
        // The last sample may lie a little beyond the time, and one more is for rounding.
        let samples = whole(Voices::FADE_SECONDS * f64::from(rate.hz())) + 2;
        Self {
            sound: vec![S::ZERO; samples].into(),
            next: 0,
            left: 0,
        }
    }

    /// Adds sound that begins so many samples after the next one.
    ///
    /// What comes more than [`Voices::FADE_SECONDS`] after the next sample is left out, because a
    /// fade is over by then.
    pub fn add(&mut self, later: usize, sound: &[S]) {
        let samples = sound.len().min(self.sound.len().saturating_sub(later));
        if samples == 0 {
            return;
        }
        self.left = self.left.max(later + samples);
        let place = (self.next + later) % self.sound.len();
        let (start, rest) = self.sound.split_at_mut(place);
        for (tail, sample) in rest.iter_mut().chain(start).zip(&sound[..samples]) {
            *tail += *sample;
        }
    }

    /// Adds the rest of a fade to the tails of all its channels.
    ///
    /// `compute` writes the next samples of it into the given memory, as many as there is room for,
    /// and tells whether more follow. It is asked again until none do, or until any fade is over.
    pub fn add_rest<const CHANNELS: usize>(
        tails: &mut [Self; CHANNELS],
        mut memory: [&mut [S]; CHANNELS],
        mut compute: impl FnMut([&mut [S]; CHANNELS]) -> bool,
    ) {
        let most = tails.iter().map(|tail| tail.sound.len()).max();
        let samples = memory.iter().map(|sound| sound.len()).min();
        let (most, samples) = (most.unwrap_or(0), samples.unwrap_or(0));
        let mut later = 0;
        let mut goes_on = samples > 0;
        while goes_on && later < most {
            goes_on = compute(memory.each_mut().map(|sound| &mut sound[..samples]));
            for (tail, sound) in tails.iter_mut().zip(&memory) {
                tail.add(later, &sound[..samples]);
            }
            later += samples;
        }
    }

    /// Adds the next samples to what is there, and moves on.
    pub fn add_to(&mut self, sound: &mut [S]) {
        let samples = self.left.min(sound.len());
        let (start, rest) = self.sound.split_at_mut(self.next);
        for (sample, tail) in sound
            .iter_mut()
            .zip(rest.iter_mut().chain(start))
            .take(samples)
        {
            *sample += std::mem::take(tail);
        }
        self.next = (self.next + samples) % self.sound.len();
        self.left -= samples;
    }
}

impl<S: Sample> Memory for Tail<S> {
    fn reset(&mut self) {
        self.sound.fill(S::ZERO);
        self.next = 0;
        self.left = 0;
    }

    fn end_step(&mut self) -> bool {
        if self.left == 0 || settle(&mut self.sound, QUIETEST) {
            self.next = 0;
            self.left = 0;
        }
        self.left == 0
    }
}
