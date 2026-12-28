//! A node that makes sound come later, and does nothing else to it.

use tonemill_core::Sample;
use tonemill_core::node::{
    Activity, AudioInput, AudioOutput, Channels, MakeNode, Node, NodeDescription, NodeError,
    NodeType, Place, Session, Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{QuarterNotes, Seconds, Time};

pub use crate::common::{IN, LAYOUT, OUT};
use crate::common::{count, describe_layout, ends_step, fade, hold, samples};
use crate::tools::{DelayLine, Memory, number};

/// The name of the type.
pub const NAME: &str = "pure delay";
/// The setting for the longest time, up to a minute: a second unless a graph says otherwise.
pub const LONGEST: Key<Seconds> = Key::new("longest time");
/// The parameter for the time by which the sound comes later: up to the [`LONGEST`], or up to 64
/// quarter notes, which are held there as well. It begins at 0 seconds, where it is neutral.
///
/// With a tempo that moves, one fade follows the other, as nothing here slides. A
/// [`delay`](crate::delay) follows it without fades.
pub const TIME: Key<Time> = Key::new("time");

/// The time that a fade to another place takes.
const FADE: Seconds = Seconds(0.05);

/// Makes sound come later, by a time that is meant. So the time is not reported as latency, and
/// nothing makes up for it.
///
/// The sound stays bit for bit, as it is read at whole samples. When the time changes, the sound
/// fades from the old place to the new one within 50 ms, and its pitch stays. One fade runs at a
/// time, and the next one goes to the latest time.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PureDelay;

/// The settings of a [`PureDelay`].
#[derive(Debug, Clone)]
pub struct Settings {
    channels: Channels,
    longest: Seconds,
}

impl NodeType for PureDelay {
    type Settings = Settings;

    fn name(&self) -> &'static str {
        NAME
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let range = Seconds(0.001)..=Seconds(60.0);
        let longest = Description::number(LONGEST, "Longest time", range, Seconds(1.0))?;
        Ok(Descriptions::settings([
            describe_layout()?,
            longest.logarithmic()?,
        ])?)
    }

    fn read(&self, settings: &Values) -> Result<Settings, NodeError> {
        Ok(Settings {
            channels: settings.get(LAYOUT)?,
            longest: settings.get(LONGEST)?,
        })
    }

    fn describe(&self, settings: &Settings, _: &Session) -> Result<NodeDescription, NodeError> {
        let seconds = Seconds(0.0)..=settings.longest;
        let quarter_notes = QuarterNotes(0.0)..=QuarterNotes(64.0);
        let time = Description::time(TIME, "Time", seconds, quarter_notes, Time::Seconds(0.0))?
            .in_steps_of(Seconds(0.001))?;
        Ok(NodeDescription::new()
            .with_audio_input(IN, settings.channels)
            .with_audio_output(OUT, settings.channels)
            .with_parameters(Descriptions::parameters([time])?))
    }
}

impl<S: Sample> MakeNode<S> for PureDelay {
    type Node = Running<S>;

    fn make(&self, settings: &Settings, start: &Start<'_>) -> Result<Running<S>, NodeError> {
        let session = start.session();
        let (rate, step) = (session.rate(), session.step().samples());
        let line = DelayLine::new(samples(settings.longest, rate), step);
        Ok(Running {
            input: start.place(IN)?,
            output: start.place(OUT)?,
            time: start.place(TIME)?,
            lines: vec![line; count(settings.channels, session)].into(),
            is_silent: true,
            place: 0,
            next: 0,
            faded: 0,
            fade: samples(FADE, rate).max(1),
            other: vec![S::ZERO; step].into(),
            shares: vec![S::ZERO; step].into(),
        })
    }
}

/// A [`PureDelay`] in a graph.
#[derive(Debug)]
pub struct Running<S> {
    input: Place<AudioInput>,
    output: Place<AudioOutput>,
    time: Place<Time>,
    lines: Box<[DelayLine<S>]>,
    is_silent: bool,
    /// The delay in samples, and the one to which it fades. They are the same without a fade.
    place: usize,
    next: usize,
    /// Samples of the fade that have passed, out of so many.
    faded: usize,
    fade: usize,
    /// The sound at the next place, for a stretch.
    other: Box<[S]>,
    /// How much of it is heard at each sample.
    shares: Box<[S]>,
}

impl<S: Sample> Running<S> {
    /// Chooses the place at the beginning of a control step.
    fn begin(&mut self, wanted: usize) {
        if self.is_silent {
            // There is nothing to fade from. It also makes no difference then whether the core left
            // the node out while it was silent and the time moved.
            self.place = wanted;
            self.next = wanted;
            self.faded = 0;
        } else if self.place == self.next {
            self.next = wanted;
            self.faded = 0;
        }
    }
}

impl<S: Sample> Node<S> for Running<S> {
    fn compute(&mut self, stretch: &mut Stretch<'_, S>) -> Activity {
        if self.is_silent && stretch.is_silent(self.input) {
            return Activity::Resting;
        }
        if stretch.offset() == 0 {
            let time = stretch.parameter(self.time).now;
            self.begin(samples(time, stretch.session().rate()));
        }
        let input = stretch.input(self.input);
        let frames = input.frames();
        let mut output = stretch.output(self.output);
        if self.next != self.place {
            for (share, faded) in self.shares[..frames].iter_mut().zip(self.faded + 1..) {
                *share = S::from_f64(number(faded.min(self.fade)) / number(self.fade));
            }
        }
        let outputs = output.channels_mut().zip(input.channels());
        for ((output, input), line) in outputs.zip(&mut self.lines) {
            line.write(input);
            line.read(self.place, output);
            if self.next != self.place {
                let other = &mut self.other[..frames];
                line.read(self.next, other);
                fade(output, other, &self.shares[..frames]);
            }
            line.advance(frames);
        }
        hold(&mut output);
        if self.next != self.place {
            self.faded += frames;
        }
        if ends_step(stretch) {
            if self.faded >= self.fade {
                self.place = self.next;
            }
            self.is_silent = self.lines.end_step();
        }
        if self.is_silent {
            Activity::Resting
        } else {
            Activity::Sounding
        }
    }
}
