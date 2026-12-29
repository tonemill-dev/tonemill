//! A node that swings slowly, to move something else.

use tonemill_core::chance::Chance;
use tonemill_core::node::{
    Controls, CvOutput, MakeNode, Node, NodeDescription, NodeError, NodeType, Place, Session,
    Start, Stretch,
};
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::unit::{Hertz, Plain, QuarterNotes, Rate};
use tonemill_core::{Note, Sample};

pub use super::OUT;
pub use crate::common::NOTES;
use crate::common::cycles_by_bars;
pub use crate::tools::SlowWave;
use crate::tools::{LEAP, SlowPhase, number};

/// The name of the type.
pub const NAME: &str = "slow oscillator";
/// The parameter for how fast it swings, from 0.01 to 20 Hz or from 1/16 to 64 quarter notes. It
/// begins at 0.2 Hz.
pub const RATE: Key<Rate> = Key::new("rate");
/// The parameter for its wave, which begins as [`SlowWave::Sine`].
pub const WAVE: Key<SlowWave> = Key::new("wave");
/// The parameter that lets it start anew with each note, and not follow the bars. It begins switched
/// off, when notes mean nothing to it.
pub const RESTART: Key<bool> = Key::new("restart");

/// Swings between -1 and 1, or goes there by chance.
///
/// The gain of the edge that leads from it to a parameter says how far it moves that, in the unit by
/// which the parameter is moved: 12 for a cutoff is an octave up and down.
///
/// While the transport runs, a rate in quarter notes follows the bars. The phase is the position in the
/// music divided by the length of a cycle, so it is the same whether the music has played up to there or
/// jumped. While the length itself moves, the phase goes on by the rate, and it finds its way back to the
/// bars within some cycles after the length has come to rest. The levels of [`SlowWave::Random`] and
/// [`SlowWave::Wander`] belong to the cycles of the bars as well, and it glides to them within one more
/// cycle.
///
/// Where it has to leap, because the music jumps or starts, a note restarts it or another wave is
/// chosen, it goes over within 2 ms, as fast as the steps of its waves.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SlowOscillator;

impl NodeType for SlowOscillator {
    type Settings = ();

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Swings slowly (LFO), to move what a knob would turn, such as a pan or a filter."
    }

    fn read(&self, _: &Values) -> Result<(), NodeError> {
        Ok(())
    }

    fn describe(&self, (): &(), _: &Session) -> Result<NodeDescription, NodeError> {
        let rate = Description::rate(
            RATE,
            "How fast it swings, or how long a swing takes in time with the bars of the music.",
            Hertz(0.01)..=Hertz(20.0),
            QuarterNotes(0.0625)..=QuarterNotes(64.0),
            Rate::Hertz(0.2),
        )?;
        let wave = Description::choice(
            WAVE,
            "How it moves: smoothly, in lines, in steps, or by chance, where random jumps and \
             wander drifts.",
            SlowWave::default(),
        )?;
        let restart = Description::switch(
            RESTART,
            "When on, it starts anew with each note, and otherwise it runs on or follows the bars.",
            false,
        );
        let rate = rate.logarithmic()?.in_steps_of(Hertz(0.01))?;
        Ok(NodeDescription::new()
            .with_note_input(NOTES, "Notes that can start it anew.")
            .with_cv_output(OUT, "Where it is, from -1 to 1.")
            .with_parameters(Descriptions::parameters([rate, wave, restart])?))
    }
}

impl<S: Sample> MakeNode<S> for SlowOscillator {
    fn make(&self, (): &(), start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        let session = start.session();
        let hertz = f64::from(session.rate().hz());
        let samples = number(session.step().samples());
        Ok(Running {
            output: start.place(OUT)?,
            rate: start.place(RATE)?,
            wave: start.place(WAVE)?,
            restart: start.place(RESTART)?,
            samples,
            seconds: samples / hertz,
            leap_samples: LEAP * hertz,
            is_new: true,
            phase: SlowPhase::default(),
            shape: (SlowWave::default(), Chance::new(0)),
            of_note: None,
            cycle: None,
            is_with_bars: false,
            music_runs: false,
            leap: None,
        })
    }
}

/// A [`SlowOscillator`] in a graph.
#[derive(Debug)]
struct Running {
    output: Place<CvOutput<Plain>>,
    rate: Place<Rate>,
    wave: Place<SlowWave>,
    restart: Place<bool>,
    /// The length of a control step.
    samples: f64,
    seconds: f64,
    /// How many samples it takes to go over where it has to leap.
    leap_samples: f64,
    /// Until the first control step.
    is_new: bool,
    phase: SlowPhase,
    /// The wave, and what it follows from if it goes by chance.
    shape: (SlowWave, Chance),
    /// The chance of the latest note that has started it anew.
    of_note: Option<Chance>,
    /// The length of a cycle in the latest control step, if it was sent in quarter notes.
    cycle: Option<QuarterNotes>,
    /// Whether it is where the bars say.
    is_with_bars: bool,
    /// Whether the music ran at the end of the latest control step.
    music_runs: bool,
    leap: Option<Leap>,
}

/// The way from where the oscillator was to where it is all at once.
#[derive(Debug, Clone, Copy)]
struct Leap {
    from: f64,
    /// When it began, in samples from the start of this control step. Before that it is below 0.
    begin: f64,
    /// How many samples it takes.
    length: f64,
}

impl Running {
    /// The value after so many samples of the control step.
    fn value(&self, sample: f64) -> f64 {
        let (wave, chance) = self.shape;
        let phase = self.phase.at(sample / self.samples);
        let value = self.phase.value(wave, phase, chance);
        match self.leap {
            Some(Leap {
                from,
                begin,
                length,
            }) if sample < begin + length => from + (value - from) * ((sample - begin) / length),
            _ => value,
        }
    }

    /// Lets it go within so many samples from here to where it is afterwards.
    fn leap(&mut self, sample: f64, length: f64) {
        self.leap = Some(Leap {
            from: self.value(sample),
            begin: sample,
            length,
        });
    }

    /// Takes another wave, or other chance, at the end of the latest control step.
    fn take_shape(&mut self, shape: (SlowWave, Chance)) {
        if shape != self.shape {
            self.leap(self.samples, self.leap_samples);
            self.shape = shape;
        }
    }

    /// The last sample of the control step at which the music is elsewhere all at once: where it jumps,
    /// or starts after it stood still.
    fn last_jump<S: Sample>(&mut self, controls: &Controls<'_, S>) -> Option<f64> {
        let transports = controls.transports();
        let begins = !self.music_runs && transports.at_start.is_running();
        let mut last = (begins || self.is_new).then_some(0.0);
        let mut runs = transports.at_start.is_running();
        for change in transports.changes {
            let is_running = change.transport.is_running();
            if change.is_jump || (is_running && !runs) {
                last = Some(within(change.sample, controls.sample()));
            }
            runs = is_running;
        }
        self.music_runs = runs;
        last
    }
}

/// How many samples of a control step come before one of them.
fn within(sample: u64, start: u64) -> f64 {
    u32::try_from(sample.saturating_sub(start)).map_or(0.0, f64::from)
}

impl<S: Sample> Node<S> for Running {
    fn begin_step(&mut self, controls: &Controls<'_, S>) {
        let restarts = controls.parameter(self.restart).now;
        let own = controls.chance();
        let chance = self.of_note.filter(|_| restarts).unwrap_or(own);
        self.take_shape((controls.parameter(self.wave).now, chance));
        self.leap = self.leap.and_then(|leap| {
            let begin = leap.begin - self.samples;
            (begin + leap.length > 0.0).then_some(Leap { begin, ..leap })
        });

        let cycle = controls.cycle(self.rate);
        let stands = cycle == self.cycle;
        self.cycle = cycle;
        let jump = self.last_jump(controls);
        let bars = cycles_by_bars(cycle, controls).filter(|_| !restarts);
        // While the length of a cycle moves, the bars would lead it through many cycles.
        let is_led = stands && jump.is_none() && !self.is_with_bars;
        let rate = controls.parameter(self.rate).map(f64::from);
        self.phase
            .begin(rate, self.seconds, bars.filter(|_| is_led));

        self.is_with_bars = match (bars, jump) {
            (Some(bars), Some(sample)) => {
                self.leap(sample, self.leap_samples);
                self.phase.restart(0.0, Some(bars));
                true
            }
            (Some(bars), None) if stands => {
                let ahead = self.phase.at(1.0) - bars;
                // Up to the rounding.
                let has_arrived = (ahead - ahead.round()).abs() < 1e-9;
                let is_there = self.is_with_bars || has_arrived;
                let by_chance = matches!(self.shape.0, SlowWave::Random | SlowWave::Wander);
                if is_there && by_chance && ahead.round() != 0.0 {
                    // Another count of the cycles is other chance.
                    self.leap(0.0, self.samples / self.phase.way());
                }
                if is_there {
                    self.phase.restart(0.0, Some(bars));
                }
                is_there
            }
            _ => false,
        };
        if std::mem::take(&mut self.is_new) {
            self.leap = None;
        }
    }

    fn compute(&mut self, stretch: &mut Stretch<'_, S>) {
        if stretch.parameter(self.restart).now {
            let start = stretch.sample() - stretch.offset() as u64;
            for event in stretch.notes() {
                if let Some(note) = Note::start(event) {
                    let sample = within(event.sample, start);
                    self.leap(sample, self.leap_samples);
                    self.phase.restart(sample / self.samples, None);
                    let chance = stretch.chance().of_note(&note);
                    self.of_note = Some(chance);
                    self.shape.1 = chance;
                }
            }
        }
        stretch.set_cv(self.output, Plain(self.value(self.samples)));
    }
}
