//! What instruments share whose notes are made of [`Carriers`](crate::tools::Carriers) and last for as long
//! as they are held.

use tonemill_core::node::Session;
use tonemill_core::{Sample, math};

use crate::common::steps_per_second;
use crate::strike::{Strike, Strikes};
use crate::tools::{Block, Blocks, Envelope, Meetings, Memory, Voices, whole};

/// The tones of one note, without its envelope.
pub(crate) trait Tones<S> {
    /// Samples in a block.
    fn block(&self) -> usize;

    /// Computes the next block.
    fn next_block(&mut self, block: &mut Block<S>);

    /// The gain by what the player does.
    fn played(&self) -> f64;

    /// Tells the place, the pitch in hertz and the level of each tone that others may meet.
    fn tell(&self, meetings: &mut Meetings, note: usize, share: f64);

    /// Lets all of them come back that have given way.
    fn come_back(&mut self);

    /// Lets one of them give way.
    fn give_way(&mut self, place: usize);

    /// Adds the next samples of what sounds beside the envelope.
    fn add_beside(&mut self, _: [&mut [S]; 2]) {}

    /// Whether nothing of that is left at the end of a control step.
    fn end_step(&mut self) -> bool {
        true
    }
}

/// The sound of one note.
#[derive(Debug)]
pub(crate) struct Sound<T, S> {
    pub(crate) tones: T,
    pub(crate) envelope: Envelope,
    blocks: Blocks<S>,
    /// For a note that has just started, how many samples of the control step came before it.
    unheard: Option<usize>,
    /// Whether the envelope was over at the end of the last control step.
    has_ended: bool,
}

impl<S: Sample, T: Tones<S>> Sound<T, S> {
    pub(crate) fn new(tones: T) -> Self {
        Self {
            envelope: Envelope::default(),
            blocks: Blocks::new(tones.block()),
            tones,
            unheard: None,
            has_ended: false,
        }
    }

    /// Begins anew with a note that has so many samples before it in the control step. Its tones go on from
    /// the start of the step, unheard.
    pub(crate) fn start(&mut self, first: usize) {
        self.envelope = Envelope::default();
        self.envelope.start();
        self.unheard = Some(first);
        self.has_ended = false;
    }

    /// Whether nothing of the note has been computed yet.
    pub(crate) const fn is_unheard(&self) -> bool {
        self.unheard.is_some()
    }

    /// Adds the next samples, each with a level.
    pub(crate) fn add_to(&mut self, [left, right]: [&mut [S]; 2], levels: &[S]) {
        let tones = &mut self.tones;
        tones.add_beside([&mut *left, &mut *right]);
        if self.has_ended {
            return;
        }
        if let Some(first) = self.unheard.take() {
            self.blocks.skip(first, |block| tones.next_block(block));
        }
        self.blocks
            .add_to([left, right], levels, |block| tones.next_block(block));
    }
}

impl<S: Sample, T: Tones<S>> Strike<S> for Sound<T, S> {
    fn add_rest(&mut self, sum: [&mut [S]; 2], memory: [&mut [S]; 3]) {
        let [levels, ..] = memory;
        levels.fill(S::from_f64(self.envelope.level()));
        self.add_to(sum, levels);
    }

    fn level(&self) -> f64 {
        self.envelope.level() * self.tones.played()
    }

    fn end_step(&mut self) -> bool {
        let is_over = self.envelope.end_step() && self.envelope.is_over();
        self.has_ended = is_over;
        self.tones.end_step() && is_over
    }
}

/// How often in a second notes look again for tones that would tremble. It is often enough for what gives way
/// in one.
const LOOKS: f64 = 4.0;

/// When notes look for tones that would tremble: again and again, and when others start.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Looks {
    /// Control steps from one look to the next.
    every: u64,
    /// How many starts in one control step lead to a look. Each takes time, and a flood may bring one with
    /// every sample.
    most: usize,
    left: usize,
}

impl Looks {
    pub(crate) fn new(session: &Session) -> Self {
        let steps = steps_per_second(session);
        Self {
            every: whole(math::max(steps / LOOKS, 1.0)) as u64,
            most: (session.step().samples() / 8).max(1),
            left: 0,
        }
    }

    /// Whether to look at the start of the control step with this number.
    pub(crate) fn begin_step(&mut self, step: u64) -> bool {
        self.left = self.most;
        step % self.every == 0
    }

    /// Whether to look when notes have started within a control step. If not, the next look finds them.
    pub(crate) fn start(&mut self) -> bool {
        let looks = self.left > 0;
        self.left = self.left.saturating_sub(1);
        looks
    }
}

/// Finds out which tones give way to those of other notes. `attack` is the time in seconds in which a note
/// comes.
pub(crate) fn find_beats<S: Sample, T: Tones<S>>(
    meetings: &mut Meetings,
    voices: &Voices,
    sounds: &mut Strikes<Sound<T, S>, S>,
    attack: f64,
) {
    /// What a note that has ended counts for. It makes room for all that are held, unless they are much
    /// softer, as it goes anyway.
    const ENDED: f64 = 0.05;

    meetings.clear();
    for (place, voice) in voices.sounding() {
        // Before anybody would miss a tone beside one that has lost its place, that one is gone.
        if sounds.is_fading(place) {
            continue;
        }
        let sound = sounds.get(place);
        sound.tones.come_back();
        let level = sound.envelope.level();
        // One that comes slowly makes no room for itself before it is heard, and one that comes fast at once.
        let share = if !voice.is_held() {
            ENDED * level
        } else if sound.envelope.is_rising() {
            math::min(level + 1.0 / (LOOKS * attack), 1.0)
        } else {
            level
        };
        sound.tones.tell(meetings, place, share);
    }
    meetings.find(|[place, tone]| sounds.get(place).tones.give_way(tone));
}
