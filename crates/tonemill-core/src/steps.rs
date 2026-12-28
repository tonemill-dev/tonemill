//! Control steps, blocks, and calls for any number of samples.

use std::ops::Range;

use crate::{Flicks, NoteEvent, Sample, SampleRate, Transport, Transports};

/// The time between two values of a CV signal, a power of two in samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ControlStep(u32);

impl ControlStep {
    /// Values in a second that the step [`for_rate`](Self::for_rate) gives at least.
    const VALUES_PER_SECOND: u32 = 1000;

    /// A step of so many samples. `None` if that is not a power of two, or 2^32 and more.
    #[must_use]
    pub const fn new(samples: usize) -> Option<Self> {
        match samples.checked_ilog2() {
            Some(power) if power < u32::BITS && samples.is_power_of_two() => Some(Self(1 << power)),
            _ => None,
        }
    }

    /// The longest step that still gives 1,000 values a second, such as 32 samples at 48 kHz.
    ///
    /// Below 1,000 Hz it is one sample.
    #[must_use]
    pub const fn for_rate(rate: SampleRate) -> Self {
        match (rate.hz() / Self::VALUES_PER_SECOND).checked_ilog2() {
            Some(power) => Self(1 << power),
            None => Self(1),
        }
    }

    /// The length in samples.
    #[must_use]
    pub const fn samples(self) -> usize {
        self.0 as usize
    }

    pub(crate) const fn get(self) -> u32 {
        self.0
    }
}

/// Divides what an application asks for into blocks of whole control steps.
///
/// A device may ask for any number of samples, and for another one each time. The core computes
/// whole steps and keeps what is left over, always less than one step, for the next call. So the
/// lengths of the calls make no difference to the sound.
///
/// ```
/// # use tonemill_core::{Blocks, ControlStep};
/// let step = ControlStep::new(32).expect("a power of two");
/// let mut blocks = Blocks::new(step, 128).expect("four steps");
/// let mut block = [0.0_f32; 128];
/// let mut device = [0.0; 441];
///
/// let mut rest = &mut device[..];
/// while !rest.is_empty() {
///     let part = blocks.next_part(rest.len());
///     if part.compute > 0 {
///         block[..part.compute].fill(0.5); // Here the graph computes.
///     }
///     let (now, later) = rest.split_at_mut(part.give.len());
///     now.copy_from_slice(&block[part.give]);
///     rest = later;
/// }
/// assert!(device.iter().all(|sample| *sample == 0.5));
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocks {
    step: ControlStep,
    longest: usize,
    /// Samples in the block that was computed last.
    computed: usize,
    /// Those of them that the application has.
    given: usize,
}

/// What to do next to answer a call, from [`Blocks::next_part`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Part {
    /// Compute a block of so many samples first, which takes the place of the last one. 0 if there
    /// are samples left over.
    pub compute: usize,
    /// Then give these samples of the block to the application.
    pub give: Range<usize>,
}

impl Blocks {
    /// Blocks of at most `longest` samples. `None` if that is 0 or not a whole number of steps.
    #[must_use]
    pub fn new(step: ControlStep, longest: usize) -> Option<Self> {
        (longest > 0 && longest % step.samples() == 0).then_some(Self {
            step,
            longest,
            computed: 0,
            given: 0,
        })
    }

    /// The next part of an answer in which so many samples are missing. If some are missing, it
    /// gives at least one.
    pub fn next_part(&mut self, missing: usize) -> Part {
        let mut compute = 0;
        if self.given == self.computed {
            let steps = missing.min(self.longest).div_ceil(self.step.samples());
            compute = steps * self.step.samples();
            self.computed = compute;
            self.given = 0;
        }
        let give = self.given..self.computed.min(self.given.saturating_add(missing));
        self.given = give.end;
        Part { compute, give }
    }
}

/// Delays one channel of sound that comes in from the application by one control step.
///
/// To answer a call, the core may have to compute up to a step more than was asked for, and needs
/// input for all of it. With this delay it is always there, and as it is always the same, the sound
/// does not depend on the lengths of the calls.
///
/// In each call, [`read`](Self::read) fills the input of each block, and [`keep`](Self::keep) takes
/// what is left at the end.
#[derive(Debug, PartialEq)]
pub struct InputDelay<S> {
    /// Never longer than its capacity, which is one step.
    kept: Vec<S>,
    step: ControlStep,
}

impl<S: Sample> InputDelay<S> {
    /// A delay that holds silence.
    #[must_use]
    pub fn new(step: ControlStep) -> Self {
        Self {
            kept: vec![S::ZERO; step.samples()],
            step,
        }
    }

    /// Fills the input of a block, of one step at least, and moves `input` on by what it took from
    /// there. If there is too little, silence follows.
    pub fn read(&mut self, input: &mut &[S], block: &mut [S]) {
        let (first, rest) = block.split_at_mut(self.kept.len());
        first.copy_from_slice(&self.kept);
        self.kept.clear();

        let (now, later) = input.split_at(rest.len().min(input.len()));
        let (first, missing) = rest.split_at_mut(now.len());
        first.copy_from_slice(now);
        missing.fill(S::ZERO);
        *input = later;
    }

    /// Keeps the input that is left at the end of a call. More than one step is never left if the
    /// application hands over as many samples as it asks for, and is dropped otherwise.
    pub fn keep(&mut self, input: &[S]) {
        let room = self.step.samples() - self.kept.len();
        self.kept.extend_from_slice(&input[..input.len().min(room)]);
    }
}

/// A part of a stretch in which neither notes nor the transport change, from [`pieces`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Piece<'a> {
    /// The samples of the piece, counted from the start of the stretch.
    pub frames: Range<usize>,
    /// The sample of the clock at which the piece begins.
    pub sample: u64,
    /// The time of that sample.
    pub time: Flicks,
    /// The transport from the first sample to the last.
    pub transport: Transport,
    /// Whether the music jumps at the first sample.
    pub is_jump: bool,
    /// What happens to notes at the first sample, before it sounds.
    pub notes: &'a [NoteEvent],
}

/// Cuts a stretch wherever notes or the transport change, for nodes that make sound.
///
/// A stretch without changes is one piece, and a node needs only one loop, for sound that nothing
/// interrupts:
///
/// ```
/// # use tonemill_core::{AudioMut, Note, NoteEvent, Transports, pieces};
/// # struct Voices;
/// # impl Voices {
/// #     fn hear(&mut self, _: &NoteEvent) {}
/// #     fn compute(&mut self, _: &mut [f32]) {}
/// # }
/// # fn process(
/// #     voices: &mut Voices,
/// #     first_sample: u64,
/// #     transports: Transports<'_>,
/// #     notes: &[NoteEvent],
/// #     output: &mut [f32],
/// # ) {
/// for piece in pieces(first_sample, output.len(), transports, notes) {
///     for event in piece.notes {
///         voices.hear(event);
///     }
///     voices.compute(&mut output[piece.frames]);
/// }
/// # }
/// ```
///
/// A piece is a stretch itself: [`Audio::slice`](crate::Audio::slice) and
/// [`AudioMut::slice_mut`](crate::AudioMut::slice_mut) narrow the sound to it.
///
/// `first` is the sample of the clock at which the stretch begins. Notes are in the order of time.
/// Those from before the stretch belong to its first piece, and those from after it to none.
pub fn pieces<'a>(
    first: u64,
    frames: usize,
    transports: Transports<'a>,
    notes: &'a [NoteEvent],
) -> impl Iterator<Item = Piece<'a>> {
    let Transports { at_start, changes } = transports;
    let (mut transport, mut changes, mut notes) = (at_start, changes, notes);
    let mut start = 0;
    std::iter::from_fn(move || {
        if start == frames {
            return None;
        }
        let sample = first.saturating_add(start as u64);
        let due = changes.partition_point(|change| change.sample <= sample);
        let (changes_now, changes_later) = changes.split_at(due);
        let due = notes.partition_point(|event| event.sample <= sample);
        let (notes_now, notes_later) = notes.split_at(due);
        (changes, notes) = (changes_later, notes_later);
        if let Some(change) = changes_now.last() {
            transport = change.transport;
        }

        let next = [
            changes.first().map(|change| change.sample),
            notes.first().map(|event| event.sample),
        ];
        let end = next.into_iter().flatten().fold(frames, |end, sample| {
            usize::try_from(sample - first).map_or(end, |frame| end.min(frame))
        });
        let piece = Piece {
            frames: start..end,
            sample,
            time: Flicks::from_sample(sample, transport.rate()),
            transport,
            is_jump: changes_now.iter().any(|change| change.is_jump),
            notes: notes_now,
        };
        start = end;
        Some(piece)
    })
}
