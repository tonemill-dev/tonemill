//! A node that rises and falls with each note.

use tonemill_core::node::{
    Activity, Controls, CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place,
    Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Plain, QuarterNotes, Ratio, Seconds, Time};
use tonemill_core::{Note, NoteEvent, Sample, math};

pub use super::OUT;
pub use crate::common::NOTES;
use crate::common::{activity, ratio};
use crate::tools::{EnvelopeTimes, FALL, RISE, number};

/// The name of the type.
pub const NAME: &str = "envelope";
/// The parameter for the time from the start of a note to the attack. This and the other times go from 1
/// ms to 20 seconds, or from 1/256 to 64 quarter notes. A delay, an attack and a hold of 1 ms or less
/// take no time. It begins at 1 ms.
pub const DELAY: Key<Time> = Key::new("delay");
/// The parameter for the time from there up to 1. It begins at 0.01 seconds.
pub const ATTACK: Key<Time> = Key::new("attack");
/// The parameter for the time that it stays there. It begins at 1 ms.
pub const HOLD: Key<Time> = Key::new("hold");
/// The parameter for the time down to the level at which it is held. It begins at 0.3 seconds.
pub const DECAY: Key<Time> = Key::new("decay");
/// The parameter for the level that lasts until the note ends, from 0 to 1. It begins at 0.5.
pub const SUSTAIN: Key<Ratio> = Key::new("sustain");
/// The parameter for the time from the end of the note down to 0. It begins at 0.3 seconds.
pub const RELEASE: Key<Time> = Key::new("release");

/// Rises from 0 to 1 with a note, falls to a level where it stays, and back to 0 when the note ends.
///
/// The ways have the shape of the [`Envelope`](crate::tools::Envelope) with which instruments move. The
/// attack slows down before it arrives, and what is left of the others falls evenly by 60 dB in their
/// time. They follow the clock and not the control steps: a value is the one that belongs to the end of
/// its step, for a note that began at its own sample.
///
/// Each note starts it anew from where it stands, also while others are held, and it falls once all have
/// ended. Until the delay is over, it goes on with what it did before. Another note lets it wait anew,
/// and one that ends sooner than that starts nothing.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Envelope;

/// Notes that can be held at once: as many as MIDI has pitches. If there are more, the oldest is
/// forgotten.
const MOST_NOTES: usize = 128;

/// A delay, an attack and a hold that are no longer than this many seconds are left out.
const AT_ONCE: f64 = 0.001;

fn time(key: Key<Time>, text: &'static str, default: f64) -> Result<Description, NodeError> {
    let time = Description::time(
        key,
        text,
        Seconds(AT_ONCE)..=Seconds(20.0),
        QuarterNotes(0.003_906_25)..=QuarterNotes(64.0),
        Time::Seconds(default),
    )?;
    Ok(time.logarithmic()?.in_steps_of(Seconds(0.001))?)
}

impl NodeType for Envelope {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Rises and falls with each note, to move what a knob would turn."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let parameters = Descriptions::parameters([
            time(
                DELAY,
                "How long it waits after the start of a note, where 1 ms is not at all.",
                0.001,
            )?,
            time(
                ATTACK,
                "How long it then takes up to the top, where 1 ms lets it jump.",
                0.01,
            )?,
            time(
                HOLD,
                "How long it stays at the top, where 1 ms lets it fall at once.",
                0.001,
            )?,
            time(
                DECAY,
                "How long it then takes down to the level at which it is held.",
                0.3,
            )?,
            ratio(
                SUSTAIN,
                "Where it stays for as long as the note is held.",
                [0.0, 1.0],
                0.5,
            )?,
            time(
                RELEASE,
                "How long it takes back to the bottom after the end of the note.",
                0.3,
            )?,
        ])?;
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "The notes with which it rises and falls.")
            .with_cv_output(OUT, "Where it is, from 0 to 1.")
            .with_parameters(parameters))
    }
}

impl<S: Sample> MakeNode<S> for Envelope {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        Ok(Running {
            output: start.place(OUT)?,
            delay: start.place(DELAY)?,
            attack: start.place(ATTACK)?,
            hold: start.place(HOLD)?,
            decay: start.place(DECAY)?,
            sustain: start.place(SUSTAIN)?,
            release: start.place(RELEASE)?,
            held: Vec::with_capacity(MOST_NOTES),
            times: Times {
                rise: Bend::new(RISE),
                fall: Bend::new(FALL),
                ..Times::default()
            },
            course: Course::default(),
            since: 0,
        })
    }
}

/// An [`Envelope`] in a graph.
#[derive(Debug)]
struct Running {
    output: Place<CvOutput<Plain>>,
    delay: Place<Time>,
    attack: Place<Time>,
    hold: Place<Time>,
    decay: Place<Time>,
    sustain: Place<Ratio>,
    release: Place<Time>,
    /// The notes that are held, the oldest first.
    held: Vec<Note>,
    times: Times,
    /// Where it was at sample `since` of the control step. It only goes on from there where something
    /// happens, so it makes no difference how a step is cut.
    course: Course,
    since: usize,
}

/// How long the parts take, in samples, where the decay leads, and which shape the ways have.
#[derive(Debug, Default, Clone, Copy)]
struct Times {
    delay: f64,
    attack: f64,
    hold: f64,
    decay: f64,
    release: f64,
    sustain: f64,
    rise: Bend,
    fall: Bend,
}

/// The shape of a way from 1 to 0, along an exponential that would end below 0.
#[derive(Debug, Default, Clone, Copy)]
struct Bend {
    depth: f64,
    /// Where the exponential is when the way is over.
    end: f64,
}

impl Bend {
    fn new(depth: f64) -> Self {
        Self {
            depth,
            end: math::exp(-depth),
        }
    }

    /// What is left of the way after a share of its time.
    fn left(self, passed: f64) -> f64 {
        (math::exp(-self.depth * passed) - self.end) / (1.0 - self.end)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Part {
    #[default]
    Rest,
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
}

/// Where the envelope is.
#[derive(Debug, Default, Clone, Copy)]
struct Course {
    part: Part,
    /// The share of the time of this part that has passed.
    passed: f64,
    /// The level at which it began.
    from: f64,
    /// The share of the delay that has passed, while a note waits for its attack.
    waited: Option<f64>,
}

impl Course {
    fn begin(&mut self, part: Part, from: f64) {
        (self.part, self.passed, self.from) = (part, 0.0, from);
    }

    fn level(&self, times: &Times) -> f64 {
        let sustain = times.sustain;
        match self.part {
            Part::Rest => 0.0,
            Part::Attack => 1.0 + (self.from - 1.0) * times.rise.left(self.passed),
            Part::Hold => 1.0,
            Part::Decay => sustain + (self.from - sustain) * times.fall.left(self.passed),
            Part::Sustain => sustain,
            Part::Release => self.from * times.fall.left(self.passed),
        }
    }

    fn start(&mut self, times: &Times) {
        self.waited = Some(0.0);
        self.go_on(0.0, times);
    }

    fn release(&mut self, times: &Times) {
        if !matches!(self.part, Part::Rest | Part::Release) {
            self.begin(Part::Release, self.level(times));
        }
    }

    /// Goes on by so many samples.
    fn go_on(&mut self, mut samples: f64, times: &Times) {
        if let Some(waited) = self.waited {
            let left = (1.0 - waited) * times.delay;
            if samples < left {
                self.waited = Some(waited + samples / times.delay);
            } else {
                self.waited = None;
                self.run(left, times);
                self.begin(Part::Attack, self.level(times));
                samples -= left;
            }
        }
        self.run(samples, times);
    }

    fn run(&mut self, mut samples: f64, times: &Times) {
        loop {
            let (length, next, end) = match self.part {
                Part::Attack => (times.attack, Part::Hold, 1.0),
                Part::Hold => (times.hold, Part::Decay, 1.0),
                Part::Decay => (times.decay, Part::Sustain, times.sustain),
                Part::Release => (times.release, Part::Rest, 0.0),
                Part::Sustain | Part::Rest => return,
            };
            let left = (1.0 - self.passed) * length;
            if samples < left {
                self.passed += samples / length;
                return;
            }
            samples -= left;
            self.begin(next, end);
        }
    }
}

impl Running {
    /// Goes on to a sample of the control step, at which something happens.
    fn go_to(&mut self, sample: usize) {
        let samples = number(sample.saturating_sub(self.since));
        self.course.go_on(samples, &self.times);
        self.since = sample;
    }

    fn hear(&mut self, event: &NoteEvent, sample: usize, session: &Session) {
        let (rate, step) = (session.rate(), session.step());
        // Whether the latest note ends with this, which is the one that a delay belongs to.
        let mut has_ended = false;
        self.held.retain_mut(|note| {
            has_ended = note.hear(event, rate, step).is_some();
            !has_ended
        });
        if let Some(note) = Note::start(event) {
            if self.held.len() == MOST_NOTES {
                self.held.remove(0);
            }
            self.held.push(note);
            self.go_to(sample);
            self.course.start(&self.times);
        } else if has_ended {
            self.go_to(sample);
            self.course.waited = None;
            if self.held.is_empty() {
                self.course.release(&self.times);
            }
        }
    }
}

impl<S: Sample> Node<S> for Running {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let rate = f64::from(controls.session().rate().hz());
        let seconds = |place: Place<Time>| controls.parameter(place).now.0;
        let long = |place| rate * math::max(seconds(place), EnvelopeTimes::SHORTEST);
        let short = |place| {
            let seconds = seconds(place);
            if seconds > AT_ONCE {
                rate * seconds
            } else {
                0.0
            }
        };
        self.times = Times {
            delay: short(self.delay),
            attack: short(self.attack),
            hold: short(self.hold),
            decay: long(self.decay),
            release: long(self.release),
            sustain: controls.parameter(self.sustain).now.0,
            ..self.times
        };
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        let (session, offset) = (stretch.session(), stretch.offset());
        for event in stretch.notes() {
            let place = event.sample.saturating_sub(stretch.sample());
            let place = usize::try_from(place).unwrap_or(usize::MAX);
            self.hear(event, offset + place.min(stretch.frames()), session);
        }
        let end = offset + stretch.frames();
        let mut course = self.course;
        course.go_on(number(end - self.since), &self.times);
        stretch.set_cv(self.output, Plain(course.level(&self.times)));
        if end == session.step().samples() {
            (self.course, self.since) = (course, 0);
        }
    }

    fn end_step(&mut self) -> Activity {
        activity(self.course.part == Part::Rest && self.course.waited.is_none())
    }
}
