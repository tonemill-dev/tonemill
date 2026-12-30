//! Buffers for audio and CV, and how a node reads and fills them.

use std::ops::Range;

use crate::{ControlStep, Sample, math};

/// Memory for the sound of one output: the samples of each channel next to each other.
///
/// Nodes see it through [`Audio`] and [`AudioMut`].
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer<S> {
    /// One channel after the other.
    samples: Vec<S>,
    /// Samples of each channel, at least one.
    frames: usize,
}

impl<S: Sample> AudioBuffer<S> {
    /// Silence in so many channels of so many samples each. One without samples gets one.
    #[must_use]
    pub fn new(channels: usize, frames: usize) -> Self {
        let frames = frames.max(1);
        Self {
            samples: vec![S::ZERO; channels * frames],
            frames,
        }
    }

    /// Reads these samples of every channel. What lies beyond the end is left out.
    #[must_use]
    pub fn read(&self, frames: Range<usize>) -> Audio<'_, S> {
        Audio {
            samples: &self.samples,
            stride: self.frames,
            stretch: self.all().narrowed(frames),
        }
    }

    /// Fills these samples of every channel. What lies beyond the end is left out.
    #[must_use]
    pub fn write(&mut self, frames: Range<usize>) -> AudioMut<'_, S> {
        AudioMut {
            stretch: self.all().narrowed(frames),
            samples: &mut self.samples,
            stride: self.frames,
        }
    }

    /// How many bytes the samples take.
    pub(crate) fn bytes(&self) -> usize {
        size_of_val(&self.samples[..])
    }

    /// The samples of all channels, one channel after the other, if these are all samples of each.
    pub(crate) fn whole_mut(&mut self, frames: &Range<usize>) -> Option<&mut [S]> {
        let is_whole = frames.start == 0 && frames.end >= self.frames;
        is_whole.then_some(&mut self.samples)
    }

    fn all(&self) -> Stretch {
        Stretch {
            start: 0,
            frames: self.frames,
        }
    }
}

/// Which samples of each channel belong to a stretch. A `Range` would do, but is not `Copy`.
#[derive(Debug, Clone, Copy)]
struct Stretch {
    start: usize,
    frames: usize,
}

impl Stretch {
    /// These samples of it, without those beyond its end.
    fn narrowed(self, frames: Range<usize>) -> Self {
        let end = frames.end.min(self.frames);
        let start = frames.start.min(end);
        Self {
            start: self.start + start,
            frames: end - start,
        }
    }

    fn range(self) -> Range<usize> {
        self.start..self.start + self.frames
    }
}

/// The sound of an input for one stretch.
///
/// Every channel is a slice of the same length. Loops over them with `zip` need no checks of bounds
/// and are computed with vectors:
///
/// ```
/// # use tonemill_core::{Audio, AudioBuffer, AudioMut, Sample};
/// fn amplify<S: Sample>(gain: S, input: Audio<'_, S>, output: &mut AudioMut<'_, S>) {
///     for (output, input) in output.channels_mut().zip(input.channels()) {
///         for (output, input) in output.iter_mut().zip(input) {
///             *output = *input * gain;
///         }
///     }
/// }
/// # let input = AudioBuffer::<f32>::new(2, 32);
/// # amplify(0.5, input.read(0..32), &mut AudioBuffer::new(2, 32).write(0..32));
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Audio<'a, S> {
    samples: &'a [S],
    stride: usize,
    /// Within the stride.
    stretch: Stretch,
}

impl<'a, S: Sample> Audio<'a, S> {
    /// Samples in each channel.
    #[must_use]
    pub const fn frames(self) -> usize {
        self.stretch.frames
    }

    /// The channels, in the order of the layout.
    pub fn channels(self) -> impl ExactSizeIterator<Item = &'a [S]> {
        self.samples
            .chunks_exact(self.stride)
            .map(move |channel| &channel[self.stretch.range()])
    }

    /// All channels at once, if there are exactly `N`:
    ///
    /// ```
    /// # let input = tonemill_core::AudioBuffer::<f32>::new(2, 32);
    /// # let input = input.read(0..32);
    /// if let Some([left, right]) = input.channel_array() {
    ///     assert_eq!(left.len(), right.len());
    /// }
    /// ```
    #[must_use]
    pub fn channel_array<const N: usize>(self) -> Option<[&'a [S]; N]> {
        let mut channels = self.channels();
        (channels.len() == N).then(|| [(); N].map(|()| channels.next().unwrap_or_default()))
    }

    /// One channel, counted from 0.
    #[must_use]
    pub fn channel(self, index: usize) -> Option<&'a [S]> {
        self.channels().nth(index)
    }

    /// These samples of every channel, counted from the start of the stretch. What lies beyond its
    /// end is left out.
    #[must_use]
    pub fn slice(self, frames: Range<usize>) -> Self {
        Self {
            stretch: self.stretch.narrowed(frames),
            ..self
        }
    }
}

/// Whether both sound the same, wherever they are stored.
impl<S: Sample> PartialEq for Audio<'_, S> {
    fn eq(&self, other: &Self) -> bool {
        self.channels().eq(other.channels())
    }
}

/// The sound of an output for one stretch, which a node fills completely.
///
/// What it holds before that is left over from something else.
#[derive(Debug)]
pub struct AudioMut<'a, S> {
    samples: &'a mut [S],
    stride: usize,
    /// Within the stride.
    stretch: Stretch,
}

impl<S: Sample> AudioMut<'_, S> {
    /// Samples in each channel.
    #[must_use]
    pub const fn frames(&self) -> usize {
        self.stretch.frames
    }

    /// The channels, in the order of the layout.
    pub fn channels_mut(&mut self) -> impl ExactSizeIterator<Item = &mut [S]> {
        let stretch = self.stretch;
        self.samples
            .chunks_exact_mut(self.stride)
            .map(move |channel| &mut channel[stretch.range()])
    }

    /// All channels at once, if there are exactly `N`:
    ///
    /// ```
    /// # let mut buffer = tonemill_core::AudioBuffer::<f32>::new(2, 32);
    /// # let mut output = buffer.write(0..32);
    /// if let Some([left, right]) = output.channel_array_mut() {
    ///     left.fill(0.5);
    ///     right.copy_from_slice(left);
    /// }
    /// ```
    #[must_use]
    pub fn channel_array_mut<const N: usize>(&mut self) -> Option<[&mut [S]; N]> {
        let mut channels = self.channels_mut();
        (channels.len() == N).then(|| [(); N].map(|()| channels.next().unwrap_or_default()))
    }

    /// One channel, counted from 0.
    #[must_use]
    pub fn channel_mut(&mut self, index: usize) -> Option<&mut [S]> {
        self.channels_mut().nth(index)
    }

    /// These samples of every channel, counted from the start of the stretch. What lies beyond its
    /// end is left out.
    #[must_use]
    pub fn slice_mut(&mut self, frames: Range<usize>) -> AudioMut<'_, S> {
        AudioMut {
            stretch: self.stretch.narrowed(frames),
            samples: self.samples,
            stride: self.stride,
        }
    }

    /// Fills all channels with silence.
    pub fn silence(&mut self) {
        for channel in self.channels_mut() {
            channel.fill(S::ZERO);
        }
    }
}

/// The straight line on which a CV signal or a parameter goes through one control step.
///
/// The value of a step holds at its last sample, and the first sample is already on the way there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line<S> {
    from: S,
    to: S,
    step: ControlStep,
}

impl<S: Sample> Line<S> {
    /// The line from the value of the step before to that of this step.
    #[must_use]
    pub const fn new(from: S, to: S, step: ControlStep) -> Self {
        Self { from, to, step }
    }

    /// The value of the step before.
    #[must_use]
    pub const fn start(self) -> S {
        self.from
    }

    /// The value of this step, at its end.
    #[must_use]
    pub const fn end(self) -> S {
        self.to
    }

    /// The line that stands where this one ends.
    pub(crate) const fn still(self) -> Self {
        Self::new(self.to, self.to, self.step)
    }

    /// The value at a sample of the control step.
    pub(crate) fn at(self, sample: usize) -> S {
        let mut value = [self.to];
        self.write(sample, &mut value);
        value[0]
    }

    /// Whether the value stands still, so that a node can leave out the work of following it.
    #[must_use]
    pub fn is_still(self) -> bool {
        self.from == self.to
    }

    /// Writes the value at each sample of a stretch, which begins at sample `first` of the control
    /// step. From the end of the step on, that is its value.
    ///
    /// Each value follows from its place in the step alone, so it makes no difference how the step
    /// is cut.
    ///
    /// Decibels are silent at minus infinity, from where no straight line leads anywhere. If one end
    /// is there, the ratio goes in a straight line instead, which is a fade without a click. If both
    /// are, all values are.
    pub fn write(self, first: usize, values: &mut [S]) {
        let on_way = if self.is_still() {
            0
        } else {
            let before_end = (self.step.samples() - 1).saturating_sub(first);
            values.len().min(before_end)
        };
        let (on_way, arrived) = values.split_at_mut(on_way);
        let length = S::from_u32(self.step.get());
        // A place that is too large for a `u32` lies beyond every step, where nothing is on the way.
        let first = u32::try_from(first).unwrap_or(u32::MAX);
        let samples = (first.saturating_add(1)..).map(S::from_u32);
        let on_way = on_way.iter_mut().zip(samples);
        let silence = S::from_f64(f64::NEG_INFINITY);
        // The divisions by the length are exact, as the step is a power of two.
        if self.from == silence {
            on_way.for_each(|(value, sample)| {
                *value = self.to + math::gain_to_db(sample / length);
            });
        } else if self.to == silence {
            on_way.for_each(|(value, sample)| {
                *value = self.from + math::gain_to_db(S::ONE - sample / length);
            });
        } else {
            let slope = (self.to - self.from) / length;
            on_way.for_each(|(value, sample)| *value = self.from + slope * sample);
        }
        // Not left to rounding, which could miss it by a little.
        arrived.fill(self.to);
    }
}
