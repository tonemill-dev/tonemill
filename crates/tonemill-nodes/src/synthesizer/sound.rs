//! The sound of the voices, computed at a higher rate than that of the session.

use std::f64::consts::{PI, TAU};
use std::ops::Range;

use tonemill_core::chance::Chance;
use tonemill_core::profile::Fidelity;
use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use super::Waveform;
use super::breath::{self, Band, Breath, Slope};
use super::moment::Moment;
use super::unison::{UNISON, Unison};
use super::voice::{Aim, Motion, Shared};
use super::waves::{self, Harmonics, OwnWaves, Waves};
use crate::common::line;
use crate::tools::{
    Bending, Envelope, Factor, Lowerer, Memory, Noise, NoiseColour, Phase, PhaseResponse, QUIETEST,
    Raiser, SoftSaturation, TableChoice, TableLine, Tail, VoiceBand, VoiceFilter, VoiceFilterPart,
    VoiceRaiser, VoiceRaiserPast, VoiceResponse, VoiceResponseLine, number, settle, whole,
};

/// As many channels of voices are computed side by side.
const LANES: usize = 4;
/// Noise is computed at so many times the rate of the session.
const NOISE: usize = 2;
/// Beyond this frequency in hertz, nothing that a curve or a ring hears is of use, and its false
/// tones would be heard.
pub(super) const TABLES_END: f64 = 43_500.0;
/// How far tones go beyond the highest frequency that a swing reaches, until they are gone: so many
/// times its own frequency, if it goes one turn far. It grows with the cube root of the turns.
const SIDEBANDS: f64 = 4.0;
/// The highest strong tone that is expected in the sound that modulates all voices.
const INPUT_HERTZ: f64 = 5_000.0;

/// What one voice remembers of its sound.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sound<S> {
    phases: [[Phase; UNISON]; 2],
    /// One for each side.
    filters: [VoiceFilter; 2],
    /// None if the voice has no filter, or before its first way.
    response: Option<Response>,
    /// What has led up to the rate of the curve, if that is higher than the one of the filters.
    raisers: Option<[VoiceRaiserPast; 2]>,
    saturations: [SoftSaturation<S>; 2],
    /// What is constant in the sound of each side.
    offsets: [S; 2],
    /// What is the same on both sides, and what is opposite on them.
    noises: [Raised<S, Noise>; 2],
    /// The same for the breath.
    breaths: [Raised<S, Breath>; 2],
    /// What the breath knows of each side.
    slow: [S; 2],
    envelope: Envelope,
    /// The level at the latest sample.
    level: S,
    /// What the second oscillator has added up to, in cycles, while the depth of its swing moves in a
    /// control step.
    sum: Option<f64>,
    /// Whether nothing was left at the end of the latest control step, while the note is held.
    is_silent: bool,
}

/// What the noises of a voice follow from: the one that is the same on both sides, and the one that
/// is opposite on them.
#[derive(Debug, Clone, Copy)]
pub(super) struct NoiseChances {
    pub(super) noise: [Chance; 2],
    pub(super) breath: [Chance; 2],
}

/// A sound that is computed at the rate of the [`NOISE`], and brought up from there.
#[derive(Debug, Clone, Copy)]
struct Raised<S, T> {
    source: T,
    /// The latest samples.
    heard: [S; 3],
}

/// The way of a filter through a control step, and where it leads.
#[derive(Debug, Clone, Copy)]
struct Response {
    way: Way,
    band: VoiceBand,
    /// The length of the way.
    step: ControlStep,
    /// Whether it is at the end of the way, and the next one begins there.
    has_arrived: bool,
}

#[derive(Debug, Clone, Copy)]
enum Way {
    Straight(VoiceResponseLine),
    Leap(Leap),
}

impl Response {
    /// The band that it has before a sample of the control step, at the rate of a stage. None on a straight
    /// way, whose filters in between belong to no band.
    fn band(&self, sample: usize) -> Option<VoiceBand> {
        match &self.way {
            _ if self.has_arrived => Some(self.band),
            Way::Straight(_) => None,
            Way::Leap(leap) => Some(leap.band(sample)),
        }
    }

    /// Where it is before a sample of the control step, at the rate of a stage.
    fn at(&self, sample: usize) -> VoiceResponse {
        let sample = if self.has_arrived {
            self.step.samples()
        } else {
            sample
        };
        match &self.way {
            Way::Straight(line) => line.at(sample),
            Way::Leap(leap) => leap.at(sample),
        }
    }
}

/// The way of a filter that moves so far in a control step that a straight line would not do.
///
/// Between two filters that lie far apart, such a line leads through some that are damped more than
/// both. That would silence a filter that sounds by itself. So it goes in several lines, through
/// filters that lie evenly between both.
#[derive(Debug, Clone, Copy)]
struct Leap {
    from: VoiceResponse,
    bands: [VoiceBand; 2],
    /// The sample from which it leaves.
    first: usize,
    step: ControlStep,
    /// The length of a line.
    part: ControlStep,
    rate: SampleRate,
}

impl Leap {
    /// None if a straight line does.
    fn new(
        from: VoiceResponse,
        bands: [VoiceBand; 2],
        first: usize,
        stage: &Rates,
    ) -> Option<Self> {
        /// The octaves that one line may lead.
        const FAR: f64 = 0.125;
        const MOST: usize = 16;
        const SHORTEST: usize = 4;

        let [start, end] = bands.map(|band| band.hertz);
        // Most filters hardly move, and this costs less than a logarithm.
        if start < 1.09 * end && end < 1.09 * start {
            return None;
        }
        let octaves = math::log2(end / start).abs();
        let samples = stage.step.samples();
        let parts = whole((octaves / FAR).ceil()).next_power_of_two();
        let part = ControlStep::new(samples / parts.min(MOST).min(samples / SHORTEST).max(1))?;
        Some(Self {
            from,
            bands,
            first,
            step: stage.step,
            part,
            rate: stage.rate,
        })
    }

    /// Where it is between two lines, or where it leaves.
    fn between(&self, sample: usize) -> VoiceResponse {
        if sample <= self.first {
            self.from
        } else {
            self.band(sample).response(self.rate)
        }
    }

    /// The band on the way from the first one to the second one.
    fn band(&self, sample: usize) -> VoiceBand {
        let [start, end] = self.bands;
        let passed = sample.saturating_sub(self.first);
        let share = number(passed) / number(self.step.samples() - self.first);
        VoiceBand {
            hertz: start.hertz * math::powf(end.hertz / start.hertz, share),
            resonance: start.resonance + (end.resonance - start.resonance) * share,
            ..end
        }
    }

    /// The line that begins at a sample.
    fn line(&self, start: usize) -> VoiceResponseLine {
        let leaves = self.first.max(start);
        let [from, to] = [leaves, start + self.part.samples()].map(|sample| self.between(sample));
        VoiceResponseLine::new(from, to, leaves - start, self.part)
    }

    fn at(&self, sample: usize) -> VoiceResponse {
        let within = sample % self.part.samples();
        if within == 0 {
            self.between(sample)
        } else {
            self.line(sample - within).at(within)
        }
    }

    /// Lets both sides of a voice through their filters, from a sample of the control step on.
    fn process<S: Sample>(
        &self,
        filters: &mut [VoiceFilter; 2],
        lanes: &mut [Box<[S]>],
        samples: Range<usize>,
    ) {
        let mut place = samples.start;
        while place < samples.end {
            let within = place % self.part.samples();
            let next = (place + self.part.samples() - within).min(samples.end);
            let line = self.line(place - within);
            let sides = filters.iter_mut().zip(&mut *lanes);
            let parts = sides.map(|(filter, lane)| VoiceFilterPart {
                filter,
                line: &line,
                sound: &mut lane[place - samples.start..next - samples.start],
            });
            VoiceFilter::process_all(parts, within);
            place = next;
        }
    }
}

impl<S: Sample> Sound<S> {
    /// The sound of a voice that starts.
    pub(super) fn new(
        phases: [[Phase; UNISON]; 2],
        chances: &NoiseChances,
        colour: NoiseColour,
        rate: SampleRate,
    ) -> Self {
        let mut envelope = Envelope::default();
        envelope.start();
        // Computed at twice the rate, it is as loud as at once.
        let raised = Factor::X2.rate(rate).unwrap_or(rate);
        let noise = Noise::new(chances.noise[0], colour, raised);
        Self {
            phases,
            filters: [VoiceFilter::default(); 2],
            response: None,
            raisers: None,
            saturations: [SoftSaturation::default(); 2],
            offsets: [S::ZERO; 2],
            slow: [S::ZERO; 2],
            noises: [noise, noise.with_chance(chances.noise[1])].map(Raised::new),
            breaths: chances
                .breath
                .map(|chance| Raised::new(Breath::new(chance))),
            envelope,
            level: S::ZERO,
            sum: None,
            is_silent: false,
        }
    }

    /// Lets the filter begin anew with a voice, before a sample of the control step.
    pub(super) fn start(&mut self, motion: &Motion, shared: &Shared, stage: &Rates, sample: usize) {
        if let Some(band) = motion.band(shared, sample) {
            for filter in &mut self.filters {
                filter.start(&band);
            }
        }
        self.aim(motion, shared, stage, sample);
    }

    pub(super) fn release(&mut self) {
        self.envelope.release();
        self.is_silent = false;
    }

    /// Lets it end soon, because another note needs the voice.
    pub(super) fn fade(&mut self) {
        self.envelope.fade();
        self.is_silent = false;
    }

    /// How loud it is by its envelope.
    pub(super) const fn level(&self) -> f64 {
        self.envelope.level()
    }

    pub(super) fn is_over(&self) -> bool {
        self.envelope.is_over()
    }

    /// Whether nothing that is left of the past differs between left and right. A difference below
    /// -120 dB does not count, as it would take long to fade. What breath remembers counts only if there is any.
    fn is_same_on_both_sides(&self, has_breath: bool) -> bool {
        const CLOSE: f64 = 1e-6;

        let [left, right] = &self.filters;
        let filters = left.is_close_to(right, CLOSE);
        let [left, right] = &self.saturations;
        let are_close = |sides: [S; 2]| {
            let [one, other] = sides.map(Into::into);
            (one - other).abs() <= CLOSE
        };
        filters
            && left.is_close_to(right, CLOSE)
            && are_close(self.offsets)
            && (!has_breath || are_close(self.slow))
            && self
                .raisers
                .is_none_or(|[left, right]| left.is_close_to(&right, CLOSE))
    }

    /// Holds the filter where it stands before a sample of the control step.
    pub(super) fn hold(&mut self, stage: &Rates, sample: usize) {
        if let Some(response) = &mut self.response {
            let now = response.at(sample * stage.factor.get());
            response.way = Way::Straight(VoiceResponseLine::new(now, now, 0, stage.step));
        }
    }

    /// Stands at the end of a control step or of a part of one, where the next one begins.
    pub(super) fn arrive(&mut self) {
        if let Some(response) = &mut self.response {
            response.has_arrived = true;
        }
    }

    /// The band of the filter before a sample of the control step, on the way that it takes.
    fn band(
        &self,
        motion: &Motion,
        shared: &Shared,
        stage: &Rates,
        sample: usize,
    ) -> Option<VoiceBand> {
        let response = self.response.as_ref();
        let band = response.and_then(|response| response.band(sample * stage.factor.get()));
        band.or_else(|| motion.band(shared, sample))
    }

    /// Stands before a sample, where another part begins.
    pub(super) fn cut(&mut self, motion: &Motion, shared: &Shared, stage: &Rates, sample: usize) {
        let band = self.band(motion, shared, stage, sample);
        self.hold(stage, sample);
        if let (Some(response), Some(band)) = (&mut self.response, band) {
            response.band = band;
        }
        self.arrive();
    }

    /// Adds up the second oscillator while the depth of its swing moves. For each sample of its `wave`,
    /// which begins at a phase, `sums` has its pitch and gets the sum, in samples at that pitch.
    fn add_up(
        &mut self,
        modulator: impl FnOnce() -> Harmonics,
        phase: u32,
        wave: &[S],
        sums: &mut [S],
    ) {
        let so_far = || modulator().sum(f64::from(phase) / 4_294_967_296.0);
        let total = self.sum.get_or_insert_with(so_far);
        for (sum, sample) in sums.iter_mut().zip(wave) {
            let pitch: f64 = (*sum).into();
            *total += (*sample).into() * pitch;
            *sum = S::from_f64(*total / pitch);
        }
    }

    /// The same sound for a stage that computes at another rate, from the start of a control step on.
    pub(super) fn moved(&self) -> Self {
        Self {
            response: None,
            raisers: None,
            ..*self
        }
    }

    /// Ends a control step.
    pub(super) fn end_step(&mut self) {
        self.filters.end_step();
        if let Some(raisers) = &mut self.raisers {
            raisers.end_step();
        }
        self.saturations.end_step();
        settle(&mut self.offsets, QUIETEST);
        settle(&mut self.slow, QUIETEST);
        // The next step finds it anew. A width that moves in step with the pitch would lead it away.
        self.sum = None;
        self.is_silent = self.envelope.end_step();
    }

    /// Leads the filter to where the voice should be at the end of the control step.
    pub(super) fn aim(&mut self, motion: &Motion, shared: &Shared, stage: &Rates, sample: usize) {
        let Some(band) = motion.band(shared, shared.step.samples()) else {
            return;
        };
        let first = sample * stage.factor.get();
        let start = self.band(motion, shared, stage, sample).unwrap_or(band);
        let from = match &self.response {
            Some(response) => response.at(first),
            None => start.response(stage.rate),
        };
        let way = if sample == 0 && start == band && self.response.is_some() {
            // It has arrived there, and stays.
            Way::Straight(VoiceResponseLine::new(from, from, 0, stage.step))
        } else if let Some(leap) = Leap::new(from, [start, band], first, stage) {
            Way::Leap(leap)
        } else {
            let to = band.response(stage.rate);
            Way::Straight(VoiceResponseLine::new(from, to, first, stage.step))
        };
        self.response = Some(Response {
            way,
            band,
            step: stage.step,
            has_arrived: false,
        });
    }
}

/// A rate at which a stage computes, and a control step at that rate.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rates {
    pub(super) factor: Factor,
    rate: SampleRate,
    step: ControlStep,
}

impl Rates {
    /// None if the rate or the control step gets too long.
    pub(super) fn new(factor: Factor, rate: SampleRate, step: ControlStep) -> Option<Self> {
        Some(Self {
            factor,
            rate: factor.rate(rate)?,
            step: factor.step(step)?,
        })
    }

    /// The same for a part of the control step, of so many samples of the session.
    pub(super) fn during(self, step: ControlStep) -> Self {
        // One that fits the whole step fits each part.
        let step = self.factor.step(step).unwrap_or(self.step);
        Self { step, ..self }
    }
}

/// What the parameters need of the stage that computes the voices, from the least on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Need {
    /// Waves as they are.
    Plain,
    /// Tones up to far above those of the waves, by modulation at audio rate, a ring, or a width that
    /// moves fast.
    Modulated,
    /// Drive, also behind a ring and a width that moves fast.
    Driven,
    /// Drive behind frequency modulation, whose tones go on up to any height.
    DrivenSwing,
}

/// What is told to all voices of a stage for a stretch.
#[derive(Debug, Clone)]
pub(super) struct Task<'a, S> {
    pub(super) shared: &'a Shared,
    pub(super) waves: &'a Waves<S>,
    pub(super) own: &'a OwnWaves<S>,
    /// The highest level of the modulating sound at both ends of the control step.
    pub(super) swing: [f64; 2],
    /// The samples of the control step.
    pub(super) samples: Range<usize>,
    /// Where they begin in the stretch.
    pub(super) place: usize,
}

/// Memory for what is on its way.
#[derive(Debug)]
pub(super) struct Scratch<S> {
    phases: Box<[u32]>,
    /// One wave, and the pitch or the gain that belongs to each of its samples.
    wave: Box<[S]>,
    line: Box<[S]>,
    /// One of two waves that are mixed.
    part: Box<[S]>,
    /// By how much sound raises the frequency of an oscillator, and that of the second one alone.
    factors: Box<[S]>,
    other: Box<[S]>,
    /// What the second one has added up to, in samples at its pitch.
    sums: Box<[S]>,
    /// Both sides of both oscillators.
    oscillators: [[Box<[S]>; 2]; 2],
    lanes: [Box<[S]>; LANES],
    levels: Box<[S]>,
}

impl<S: Sample> Scratch<S> {
    /// For control steps of up to so many samples at the highest rate.
    pub(super) fn new(raised: usize) -> Self {
        let sound = || vec![S::ZERO; raised].into_boxed_slice();
        Self {
            phases: vec![0; raised].into(),
            wave: sound(),
            line: sound(),
            part: sound(),
            factors: sound(),
            other: sound(),
            sums: sound(),
            oscillators: [[sound(), sound()], [sound(), sound()]],
            lanes: [sound(), sound(), sound(), sound()],
            levels: sound(),
        }
    }
}

/// Everything that computes voices at a rate, and brings their sum down to that of the session.
#[derive(Debug)]
pub(super) struct Stage<S> {
    pub(super) rates: Rates,
    /// Those of the curve and of all behind it. They are higher only for [`Need::Driven`].
    curve: Rates,
    /// Leads each voice up to them.
    voice_raiser: Option<VoiceRaiser>,
    need: Need,
    /// What is constant in a voice is followed by the mean of so many samples, and how far each time.
    offset_samples: usize,
    offset_follows: S,
    /// Up to where the rate allows it, and up to [`TABLES_END`].
    choices: [TableChoice; 2],
    /// By how much further the first one goes.
    further: f64,
    /// Up to where it goes, in cycles for each sample.
    end: f64,
    raiser: Raiser<S>,
    /// The sound that modulates the voices.
    input: Box<[S]>,
    has_input: bool,
    mix: [Box<[S]>; 2],
    tails: [Tail<S>; 2],
    lowerers: [Lowerer<S>; 2],
    /// Whether nothing was left at the end of the latest control step.
    pub(super) is_silent: bool,
}

impl<S: Sample> Stage<S> {
    /// The oscillators and all up to the curve compute at the first ones of these rates.
    pub(super) fn new(
        need: Need,
        [rates, curve]: [Rates; 2],
        fidelity: Fidelity,
        rate: SampleRate,
        step: ControlStep,
    ) -> Self {
        /// What lies below is no tone. At 20 Hz, 0.3 dB are lost.
        const LOWEST: f64 = 5.0;
        /// So many means for each sample of the session. With fewer, tones around their rate would
        /// fold back into the mean, and be heard.
        const MEANS: usize = 8;

        let sound = |rates: Rates| vec![S::ZERO; rates.step.samples()].into_boxed_slice();
        let offset_samples = (curve.factor.get() / MEANS).max(1);
        let seconds = number(offset_samples) / f64::from(curve.rate.hz());
        let doublings = (curve.factor.get() / rates.factor.get()).trailing_zeros();
        let choice = TableChoice::new(rates.factor, rate, step);
        let lowerer = || Lowerer::new(curve.factor, fidelity, PhaseResponse::Minimum);
        Self {
            rates,
            curve,
            voice_raiser: VoiceRaiser::new(doublings as usize),
            need,
            offset_samples,
            offset_follows: S::from_f64(1.0 - math::exp(-TAU * LOWEST * seconds)),
            choices: [choice, choice.with_end(TABLES_END)],
            further: choice.end() / math::min(TABLES_END, choice.end()),
            end: choice.end() / f64::from(rates.rate.hz()),
            raiser: Raiser::new(rates.factor, fidelity, PhaseResponse::Minimum),
            input: sound(rates),
            has_input: false,
            mix: [sound(curve), sound(curve)],
            tails: [Tail::new(curve.rate), Tail::new(curve.rate)],
            lowerers: [lowerer(), lowerer()],
            is_silent: true,
        }
    }

    /// The highest factor at which it computes.
    pub(super) const fn factor(&self) -> usize {
        self.curve.factor.get()
    }

    /// Whether sound may swing the frequency of voices here. It makes tones up to any height, for which
    /// there is no room below another rate.
    pub(super) const fn can_swing(&self) -> bool {
        self.voice_raiser.is_none()
    }

    /// Computes a control step from here on, or a part of one, of so many samples of the session.
    fn go_through(&mut self, step: ControlStep) {
        let rates = self.rates.during(step);
        if rates.step != self.rates.step {
            self.rates = rates;
            self.choices = self.choices.map(|choice| choice.during(rates.step));
            self.curve = self.curve.during(step);
        }
    }

    /// Begins a stretch of so many samples, with the sound that modulates the voices in it, if there
    /// is any.
    pub(super) fn begin_stretch(&mut self, input: Option<&[S]>, samples: usize) {
        self.clear(samples);
        self.has_input = input.is_some();
        if let Some(input) = input {
            let raised = input.len() * self.rates.factor.get();
            self.raiser.process(input, &mut self.input[..raised]);
        } else {
            self.raiser.reset();
        }
    }

    /// Ends a stretch, and gives the sum of all voices that were added to it.
    pub(super) fn end_stretch(&mut self, output: [&mut [S]; 2]) {
        let sides = self.mix.iter_mut().zip(&mut self.tails);
        for (((mix, tail), lowerer), output) in sides.zip(&mut self.lowerers).zip(output) {
            let mix = &mut mix[..output.len() * self.curve.factor.get()];
            tail.add_to(mix);
            lowerer.process(mix, output);
        }
    }

    /// Computes the rest of a voice that fades, from the next sample on.
    pub(super) fn finish(
        &mut self,
        motion: &Motion,
        sound: &mut Sound<S>,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
    ) {
        let mut later = 0;
        self.has_input = false;
        while !sound.envelope.is_over() {
            self.clear(task.samples.len());
            self.add(std::iter::once((motion, &mut *sound)), task, scratch);
            let samples = task.samples.len() * self.curve.factor.get();
            for (mix, tail) in self.mix.iter().zip(&mut self.tails) {
                tail.add(later, &mix[..samples]);
            }
            later += samples;
        }
    }

    pub(super) fn end_step(&mut self) {
        self.is_silent = self.raiser.end_step() & self.tails.end_step() & self.lowerers.end_step();
    }

    pub(super) fn reset(&mut self) {
        self.raiser.reset();
        self.tails.reset();
        self.lowerers.reset();
        self.is_silent = true;
    }
}

/// The voices whose sound waits for their filters, each with the lanes that it has.
type Batch<'v, S> = [Option<(&'v Motion, &'v mut Sound<S>, Range<usize>)>; LANES];

impl<S: Sample> Stage<S> {
    fn clear(&mut self, samples: usize) {
        for mix in &mut self.mix {
            mix[..samples * self.curve.factor.get()].fill(S::ZERO);
        }
    }

    /// Adds voices to the mix.
    pub(super) fn add<'v>(
        &mut self,
        voices: impl Iterator<Item = (&'v Motion, &'v mut Sound<S>)>,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
    ) {
        self.go_through(task.shared.step);
        let sustain = task.shared.line(|moment| moment.common.sustain);
        let is_held_silent = sustain.is_still() && sustain.end() == 0.0;
        let moments = &task.shared.moments;
        let of = |of: fn(&Moment) -> f64| is_used(moments.each_ref().map(of));
        let has_breath = of(|moment| moment.common.breath);
        let is_wide = of(|moment| moment.common.noise_width)
            && (of(|moment| moment.common.noise) || has_breath);
        let mut batch: Batch<'v, S> = [const { None }; LANES];
        let (mut count, mut lanes) = (0, 0);
        for (motion, sound) in voices {
            if sound.is_silent && is_held_silent {
                continue;
            }
            let is_mono = motion.unison.iter().flatten().all(Unison::is_mono);
            let needs = if is_mono && !is_wide && sound.is_same_on_both_sides(has_breath) {
                1
            } else {
                2
            };
            if lanes + needs > LANES {
                self.pass_on(&mut batch, task, scratch);
                (count, lanes) = (0, 0);
            }
            let own = lanes..lanes + needs;
            self.fill_lanes(motion, sound, task, scratch, own.clone());
            batch[count] = Some((motion, sound, own));
            count += 1;
            lanes += needs;
        }
        self.pass_on(&mut batch, task, scratch);
    }

    /// Computes the oscillators and the noise of a voice into its lanes.
    fn fill_lanes(
        &self,
        motion: &Motion,
        sound: &mut Sound<S>,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
        lanes: Range<usize>,
    ) {
        let factor = self.rates.factor.get();
        let samples = task.samples.len() * factor;
        let first = task.samples.start * factor;
        let moments = &task.shared.moments;
        let of = |of: fn(&Moment) -> f64| moments.each_ref().map(of);
        let ring = of(|moment| moment.common.ring);
        let is_swung = moments.iter().any(Moment::is_swung);
        let levels = [0, 1].map(|which: usize| {
            [0, 1].map(|end: usize| {
                moments[end].oscillators[which].level * motion.ends[end].heard[which]
            })
        });
        let rings = is_used(ring);
        let needs = [
            rings || is_used(levels[0]),
            rings || is_used(levels[1]) || (is_used(levels[0]) && is_swung),
        ];

        // The second one first, as it can modulate the other one.
        for which in [1, 0] {
            if needs[which] {
                self.oscillate(which, motion, sound, task, scratch, lanes.len());
            }
        }

        let Scratch {
            line: memory,
            wave,
            oscillators,
            lanes: all,
            ..
        } = scratch;
        let lanes = &mut all[lanes];
        for (side, lane) in lanes.iter_mut().enumerate() {
            let lane = &mut lane[..samples];
            lane.fill(S::ZERO);
            let mut add = |sound: &[S], ends| {
                add(lane, sound, line(ends, self.rates.step), first, memory);
            };
            for which in [0, 1] {
                add(&oscillators[which][side], levels[which]);
            }
            if rings {
                let [one, other] = [0, 1].map(|which: usize| &oscillators[which][side][..samples]);
                for ((wave, one), other) in wave.iter_mut().zip(one).zip(other) {
                    *wave = *one * *other;
                }
                add(wave, ring);
            }
        }

        let level = of(|moment| moment.common.noise);
        if !is_used(level) {
            return;
        }
        let shares = sides(moments);
        for part in 0..2 {
            let shares = shares.map(|shares| shares[part]);
            if !is_used(shares) {
                continue;
            }
            let noise = &mut wave[..samples];
            let Raised { source, heard } = &mut sound.noises[part];
            raise(heard, noise, factor, |noise| source.process(noise));
            for (lane, side) in lanes.iter_mut().zip([1.0, -1.0]) {
                let sign = if part == 0 { 1.0 } else { side };
                let gain = [0, 1].map(|end: usize| sign * shares[end] * level[end]);
                let gain = line(gain, self.rates.step);
                add(&mut lane[..samples], noise, gain, first, memory);
            }
        }
    }

    /// Finds out by how much sound raises the frequency of an oscillator, for each sample. What comes
    /// back is how far that is at most, at both ends of the control step.
    fn modulate(
        &self,
        which: usize,
        motion: &Motion,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
    ) -> Swing {
        let step = self.rates.step;
        let samples = task.samples.len() * self.rates.factor.get();
        let first = task.samples.start * self.rates.factor.get();
        let common = task.shared.moments.each_ref().map(|moment| &moment.common);
        let factors = &mut scratch.factors[..samples];
        let mut swing = Swing::default();
        let mut hear = |sound: &[S], hertz: [f64; 2], depths: [f64; 2], peaks: [f64; 2]| {
            if !is_used(depths) {
                return;
            }
            if !swing.is_used {
                factors.fill(S::ONE);
                swing.is_used = true;
            }
            add(factors, sound, line(depths, step), first, &mut scratch.line);
            for end in 0..2 {
                swing.depths[end] += depths[end] * peaks[end];
                let pitch = hertz[end].abs() / f64::from(self.rates.rate.hz());
                swing.pitches[end] = math::max(swing.pitches[end], pitch);
            }
        };
        let depths = motion.ends.each_ref().map(|aim| aim.swing);
        if which == 0 && is_used(depths) {
            let peak = |wave: usize, width: f64| match motion.chosen.waves[wave] {
                // Its mean is 0, so a narrow one is high.
                Waveform::Pulse => 2.0 * math::max(width, 1.0 - width),
                _ => 1.0,
            };
            let peaks = if motion.plays(1, 0) {
                let ends = motion.lines(task.shared, |aim| {
                    let [one, own] = shares(1, motion, task, aim);
                    [one * peak(0, aim.widths[0]) + own * peak(1, aim.widths[1])]
                });
                ends.map(|[peak]| peak)
            } else {
                motion.ends.each_ref().map(|aim| peak(1, aim.widths[1]))
            };
            let hertz = motion.ends.each_ref().map(|aim| aim.hertz[1]);
            hear(&scratch.other[..samples], hertz, depths, peaks);
        }
        if self.has_input {
            let depths = common.map(|common| common.by_input);
            let from = task.place * self.rates.factor.get();
            hear(
                &self.input[from..from + samples],
                [INPUT_HERTZ; 2],
                depths,
                task.swing,
            );
        }
        if which == 0 {
            // Each change of the depth counts from the mean of what the second one adds up to.
            // Otherwise it would leave a constant part, and the note would thump.
            let more = self.deepening(motion);
            let more = line([more, more], step);
            add(factors, &scratch.sums, more, first, &mut scratch.line);
        }
        swing
    }

    /// By how much the second oscillator swings the first one further with each sample.
    fn deepening(&self, motion: &Motion) -> f64 {
        let [from, to] = motion.ends.each_ref().map(|aim| aim.swing);
        (to - from) / number(self.rates.step.samples())
    }

    /// The tables for an oscillator with these pitches at both ends of the control step, in cycles
    /// for each sample.
    fn tables(&self, pitches: [f64; 2], swing: Swing, is_ended: bool, is_bent: bool) -> TableLine {
        let pitch = |end: usize| {
            let highest = self.highest(pitches[end], swing.depths[end], swing.pitches[end]);
            if is_ended {
                // The tables end there for the frequency itself, and further up while it swings.
                math::max(pitches[end], highest / self.further)
            } else {
                highest
            }
        };
        let [from, to] = [pitch(0), pitch(1)];
        // Such a line comes from anywhere, before the voice begins with it. From above, it is right from there
        // on. From below, it can come from no pitch at all, and the end has room for all that is before it.
        let from = if is_bent { math::max(from, to) } else { from };
        self.choices[usize::from(is_ended)].follow(Line::new(from, to, self.rates.step))
    }

    /// The pitch that has the harmonics for which there is room, when one swings so far at another.
    fn highest(&self, pitch: f64, depth: f64, swing: f64) -> f64 {
        let highest = pitch * (1.0 + depth);
        if depth == 0.0 || swing == 0.0 {
            return highest;
        }
        // That of the last harmonic, for which it goes the furthest.
        let turns = depth / (1.0 + depth) * self.end / swing;
        let sidebands = SIDEBANDS * swing * math::powf(turns, 1.0 / 3.0);
        highest / (1.0 - math::min(sidebands / self.end, 0.5))
    }

    /// Computes one oscillator of a voice, with all that sound in unison, for so many sides.
    fn oscillate(
        &self,
        which: usize,
        motion: &Motion,
        sound: &mut Sound<S>,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
        sides: usize,
    ) {
        let step = self.rates.step;
        let samples = task.samples.len() * self.rates.factor.get();
        let first = task.samples.start * self.rates.factor.get();
        let swing = self.modulate(which, motion, task, scratch);

        let moments = &task.shared.moments;
        let waveform = motion.chosen.waves[which];
        let is_mixed = motion.plays(which, 1 - which);
        let shares =
            is_mixed.then(|| motion.lines(task.shared, |aim| shares(which, motion, task, aim)));
        // What swings another one needs no more either, and with more it would swing it so fast that
        // there are tones up to any height.
        let is_ended = self.need >= Need::Driven
            || moments
                .iter()
                .any(|moment| moment.common.ring != 0.0 || (which == 1 && moment.is_swung()));
        let is_heard = moments
            .iter()
            .any(|moment| moment.oscillators[which].level + moment.common.ring != 0.0);
        let (phases, wave) = (&mut scratch.phases[..samples], &mut scratch.wave[..samples]);
        let sum = &mut scratch.oscillators[which][..sides];
        for side in &mut *sum {
            side[..samples].fill(S::ZERO);
        }
        let count = motion.chosen.counts[which];
        for copy in 0..count {
            let modulates = which == 1 && copy == count / 2;
            if !modulates && !is_heard {
                continue;
            }
            let pitches = [0, 1].map(|end: usize| {
                let hertz = motion.ends[end].hertz[which];
                hertz * motion.unison[end][which].ratios[copy] / f64::from(self.rates.rate.hz())
            });
            let phase = &mut sound.phases[which][copy];
            if swing.is_used {
                let pitch = &mut scratch.line[..samples];
                line(pitches, step).write(first, pitch);
                for (pitch, factor) in pitch.iter_mut().zip(&scratch.factors) {
                    *pitch *= *factor;
                }
                phase.advance_by(pitch, phases);
            } else {
                phase.advance(line(pitches, step), first, phases);
            }
            let room = |of_width: f64| {
                let pitches = pitches.map(|pitch| math::max(pitch, 0.0) + of_width);
                self.tables(pitches, swing, is_ended, motion.is_bent())
            };
            if let Some(shares) = shares {
                wave.fill(S::ZERO);
                for source in 0..2 {
                    let shares = shares.map(|shares| shares[source]);
                    if is_used(shares) {
                        let part = &mut scratch.part[..samples];
                        self.read(source, motion, task, room, phases, part);
                        add(wave, part, line(shares, step), first, &mut scratch.line);
                    }
                }
            } else {
                self.read(which, motion, task, room, phases, wave);
            }
            if modulates {
                scratch.other[..samples].copy_from_slice(wave);
                if self.deepening(motion) == 0.0 {
                    sound.sum = None;
                } else {
                    let sums = &mut scratch.sums[..samples];
                    line(pitches, step).write(first, sums);
                    let modulator = || modulator(motion, task.waves, task.own);
                    sound.add_up(modulator, phases[0], wave, sums);
                }
            }
            if is_heard {
                for (side, sum) in sum.iter_mut().enumerate() {
                    let gains = [0, 1].map(|end: usize| {
                        trim(waveform) * motion.unison[end][which].sides[copy][side]
                    });
                    let (sum, memory) = (&mut sum[..samples], &mut scratch.line);
                    add(sum, wave, line(gains, step), first, memory);
                }
            }
        }
    }

    /// Shakes the lanes of a voice with its breath.
    fn breathe(
        &self,
        motion: &Motion,
        sound: &mut Sound<S>,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
        lanes: Range<usize>,
    ) {
        let moments = &task.shared.moments;
        if !is_used(moments.each_ref().map(|moment| moment.common.breath)) {
            return;
        }
        let factor = self.rates.factor.get();
        let samples = task.samples.len() * factor;
        let first = task.samples.start * factor;
        let shares = sides(moments);
        let ages = motion.ages(task.shared);
        // The higher one of a leap. For a tone that still swings faster, the slope would be far too steep.
        let [now, end] =
            [motion.now(task.shared), motion.ends[1]].map(|aim| pitch_heard(&moments[1], &aim));
        let hertz = math::max(now, end);
        let slope = Slope::new(hertz, self.rates.rate.hz().into());
        let band = Band::new(hertz, f64::from(task.shared.rate.hz()) * number(NOISE));
        let levels = [0, 1].map(|end: usize| {
            slope.strength(moments[end].common.breath * breath::course(ages[end]))
        });

        let Scratch {
            line: memory,
            factors: breath,
            oscillators: [[same, opposite], _],
            lanes: all,
            ..
        } = scratch;
        let noises = [same, opposite].map(|part| &mut part[..samples]);
        let used = [0, 1].map(|part: usize| is_used(shares.map(|shares| shares[part])));
        for (part, Raised { source, heard }) in sound.breaths.iter_mut().enumerate() {
            if used[part] {
                raise(heard, noises[part], factor, |noise| {
                    source.process(noise, band);
                });
            }
        }
        let breath = &mut breath[..samples];
        let sides = all[lanes.clone()].iter_mut().zip(&mut sound.slow);
        for ((lane, slow), sign) in sides.zip([1.0, -1.0]) {
            breath.fill(S::ZERO);
            for part in [0, 1] {
                if used[part] {
                    let sign = if part == 0 { 1.0 } else { sign };
                    let gain = [0, 1].map(|end: usize| sign * shares[end][part] * levels[end]);
                    let gain = line(gain, self.rates.step);
                    add(breath, noises[part], gain, first, memory);
                }
            }
            slope.add_to(&mut lane[..samples], breath, slow);
        }
        if lanes.len() == 1 {
            sound.slow[1] = sound.slow[0];
        }
    }

    /// Reads one of the two waves at these phases, with the tables that have `room` for them. Those
    /// follow from how far the width moves with each sample.
    fn read(
        &self,
        source: usize,
        motion: &Motion,
        task: &Task<'_, S>,
        room: impl Fn(f64) -> TableLine,
        phases: &[u32],
        wave: &mut [S],
    ) {
        let first = task.samples.start * self.rates.factor.get();
        let step = self.rates.step;
        let waveform = motion.chosen.waves[source];
        let tables = &task.waves.of(waveform, task.own[source].as_deref()).tables;
        if waveform == Waveform::Pulse {
            let widths = motion.ends.each_ref().map(|aim| aim.widths[source]);
            // The edge that moves has another pitch than the other one.
            let room = room((widths[1] - widths[0]).abs() / number(step.samples()));
            tables.read_pulse(room, line(widths, step), first, phases, wave);
        } else {
            tables.read(room(0.0), first, phases, wave);
        }
    }

    /// Lets the sound of some voices through their filters and on to the mix.
    fn pass_on(&mut self, batch: &mut Batch<'_, S>, task: &Task<'_, S>, scratch: &mut Scratch<S>) {
        let factor = self.rates.factor.get();
        let frames = task.samples.len();
        let samples = frames * factor;
        let first = task.samples.start * factor;

        let mut parts = [const { None }; LANES];
        for (_, sound, own) in batch.iter_mut().flatten() {
            let Sound {
                filters, response, ..
            } = &mut **sound;
            match response.as_ref().map(|response| &response.way) {
                None => {}
                Some(Way::Leap(leap)) => {
                    let lanes = &mut scratch.lanes[own.clone()];
                    leap.process(filters, lanes, first..first + samples);
                }
                Some(Way::Straight(line)) => {
                    let sides = parts.iter_mut().skip(own.start).take(own.len());
                    for (part, filter) in sides.zip(filters) {
                        *part = Some((filter, line));
                    }
                }
            }
        }
        let parts = parts.into_iter().zip(&mut scratch.lanes);
        let parts = parts.filter_map(|(part, lane)| {
            let (filter, line) = part?;
            Some(VoiceFilterPart {
                filter,
                line,
                sound: &mut lane[..samples],
            })
        });
        VoiceFilter::process_all(parts, first);

        for (motion, sound, own) in batch.iter_mut().flatten() {
            self.breathe(motion, sound, task, scratch, own.clone());
        }
        self.add_to_mix(batch, task, scratch);
        batch.fill_with(|| None);
    }

    /// Leads the sound of some voices up to the rate of the curve, drives it if they are driven, gives
    /// it the level of the notes and adds it to the mix.
    fn add_to_mix(
        &mut self,
        batch: &mut Batch<'_, S>,
        task: &Task<'_, S>,
        scratch: &mut Scratch<S>,
    ) {
        let shared = task.shared;
        let frames = task.samples.len();
        let factor = self.curve.factor.get();
        let samples = frames * factor;
        let first = task.samples.start * factor;

        let shapes = shared
            .moments
            .each_ref()
            .map(|moment| Shape::new(moment.common.drive));
        let way = |of: fn(&Shape) -> f64| line(shapes.each_ref().map(of), self.curve.step);
        let bending = Bending {
            drive: way(|shape| shape.drive),
            level: way(|shape| shape.level),
            share: way(|shape| shape.share),
        };
        let sustain = shared.line(|moment| moment.common.sustain);
        let share = S::from_f64(1.0 / number(factor));
        for (motion, sound, own) in batch.iter_mut().flatten() {
            let lanes = &mut scratch.lanes[own.clone()];
            if let Some(raiser) = &self.voice_raiser {
                let pasts = sound.raisers.get_or_insert_default();
                for (lane, past) in lanes.iter_mut().zip(&mut *pasts) {
                    raiser.process(past, &mut lane[..samples]);
                }
                if own.len() == 1 {
                    pasts[1] = pasts[0];
                }
            }
            if self.need >= Need::Driven {
                for (lane, saturation) in lanes.iter_mut().zip(&mut sound.saturations) {
                    saturation.bend(&mut lane[..samples], bending, first);
                }
            }
            if self.need != Need::Plain {
                for (lane, offset) in lanes.iter_mut().zip(&mut sound.offsets) {
                    take_offset(
                        &mut lane[..samples],
                        self.offset_samples,
                        offset,
                        self.offset_follows,
                    );
                }
            }
            if own.len() == 1 {
                // The other side goes on from here when the two begin to differ.
                sound.filters[1] = sound.filters[0];
                sound.saturations[1] = sound.saturations[0];
                sound.offsets[1] = sound.offsets[0];
            }

            let rates = if motion.chosen.is_soft {
                &shared.soft_rates
            } else {
                &shared.level_rates
            };
            let levels = &mut scratch.levels[..frames];
            let of_note = &mut scratch.line[..frames];
            sound
                .envelope
                .process(rates, sustain, task.samples.start, levels);
            let [from, to] = motion.ends.each_ref().map(|aim| aim.level);
            line([from, to], shared.step).write(task.samples.start, of_note);
            let raised = &mut scratch.wave[..samples];
            for ((raised, level), of_note) in
                raised.chunks_exact_mut(factor).zip(levels).zip(of_note)
            {
                let level = *level * *of_note;
                let way = (level - sound.level) * share;
                for (raised, passed) in raised.iter_mut().zip(1_u8..) {
                    *raised = sound.level + way * S::from_f64(passed.into());
                }
                sound.level = level;
            }
            for (side, mix) in self.mix.iter_mut().enumerate() {
                let mix = &mut mix[task.place * factor..][..samples];
                let lane = &lanes[side.min(own.len() - 1)][..samples];
                for ((mix, sample), level) in mix.iter_mut().zip(lane).zip(&*raised) {
                    *mix += *sample * *level;
                }
            }
        }
    }
}

impl<S: Sample, T> Raised<S, T> {
    fn new(source: T) -> Self {
        Self {
            source,
            heard: [S::ZERO; 3],
        }
    }
}

/// Writes noise, on curves between the samples of a lower rate. `write` fills in the next ones of
/// those, and `heard` are the latest ones.
fn raise<S: Sample>(
    heard: &mut [S; 3],
    raised: &mut [S],
    factor: usize,
    mut write: impl FnMut(&mut [S]),
) {
    const LONGEST: usize = 32;
    let between = factor / NOISE;
    let part = S::from_f64(1.0 / number(between));
    let [half, two, three, four, five] = [0.5, 2.0, 3.0, 4.0, 5.0].map(S::from_f64);
    let mut noise = [S::ZERO; LONGEST];
    for raised in raised.chunks_mut(LONGEST * between) {
        let noise = &mut noise[..raised.len() / between];
        write(noise);
        for (raised, next) in raised.chunks_exact_mut(between).zip(noise) {
            let [a, b, c] = *heard;
            let d = *next;
            let first = (c - a) * half;
            let second = (two * a - five * b + four * c - d) * half;
            let third = (d - a + three * (b - c)) * half;
            for (sample, passed) in raised.iter_mut().zip(0_u8..) {
                let way = part * S::from_f64(passed.into());
                *sample = ((third * way + second) * way + first) * way + b;
            }
            *heard = [b, c, d];
        }
    }
}

/// The harmonics with which the second oscillator of a voice swings the first one.
pub(super) fn modulator<S: Sample>(
    motion: &Motion,
    waves: &Waves<S>,
    own: &OwnWaves<S>,
) -> Harmonics {
    let aim = &motion.ends[1];
    let both = [0, 1].map(|wave: usize| {
        waves.harmonics(
            motion.chosen.waves[wave],
            own[wave].as_deref(),
            aim.widths[wave],
        )
    });
    Harmonics::mixed(both, waves::mix(&both, 1, aim.positions[1]))
}

/// How much an oscillator plays of each of the two waves.
fn shares<S: Sample>(which: usize, motion: &Motion, task: &Task<'_, S>, aim: &Aim) -> [f64; 2] {
    let waves = harmonics(motion, task, aim.widths);
    waves::mix(&waves, which, aim.positions[which])
}

/// Those of both waves, for pulses with these widths.
fn harmonics<S: Sample>(motion: &Motion, task: &Task<'_, S>, widths: [f64; 2]) -> [Harmonics; 2] {
    [0, 1].map(|wave: usize| {
        let own = task.own[wave].as_deref();
        let waveform = motion.chosen.waves[wave];
        task.waves.harmonics(waveform, own, widths[wave])
    })
}

/// The frequency by which the slope of a voice is measured: that of its oscillators, each by its level.
fn pitch_heard(moment: &Moment, aim: &Aim) -> f64 {
    let hertz = aim.hertz;
    let powers = [0, 1].map(|which: usize| {
        let level = moment.oscillators[which].level * aim.heard[which];
        level * level
    });
    let power = powers[0] + powers[1];
    if power == 0.0 {
        return hertz[0];
    }
    ((powers[0] * hertz[0] * hertz[0] + powers[1] * hertz[1] * hertz[1]) / power).sqrt()
}

/// How much both sides have of the noise that is the same on them, and of the one that is opposite, at
/// both ends of a control step.
///
/// Both sides are as strong at any width, and nothing on one of them is the opposite of what is on the
/// other one.
fn sides(moments: &[Moment; 2]) -> [[f64; 2]; 2] {
    moments.each_ref().map(|moment| {
        let width = moment.common.noise_width;
        if width == 0.0 {
            return [1.0, 0.0];
        }
        let turn = 0.25 * PI * width;
        [math::cos(turn), math::sin(turn)]
    })
}

/// Takes away what is constant in a sound, as modulation, a ring and drive leave it. With several
/// voices it would add up, and use up what is left to full scale.
///
/// It is a gentle low cut, which follows the mean of each `count` samples.
fn take_offset<S: Sample>(sound: &mut [S], count: usize, offset: &mut S, follows: S) {
    let share = follows * S::from_f64(1.0 / number(count));
    let stays = S::ONE - follows;
    for samples in sound.chunks_exact_mut(count) {
        let mut sum = S::ZERO;
        for sample in samples {
            sum += *sample;
            *sample -= *offset;
        }
        *offset = *offset * stays + sum * share;
    }
}

/// How sound is driven at one moment, as in [`Bending`].
#[derive(Debug, Clone, Copy)]
struct Shape {
    drive: f64,
    level: f64,
    share: f64,
}

impl Shape {
    fn new(decibels: f64) -> Self {
        /// The peak of a sine whose level stays, whatever the drive is.
        const KEPT: f64 = 0.8;

        let drive = math::db_to_gain(decibels);
        // The mean power of such a sine behind the curve.
        let driven = drive * KEPT;
        let power = 1.0 - 1.0 / (1.0 + driven * driven).sqrt();
        Self {
            drive,
            level: KEPT / (2.0 * power).sqrt(),
            // Nothing without a drive.
            share: 1.0 - 1.0 / (drive * drive),
        }
    }
}

/// How loud a wave plays, so that another one does not leap in level.
fn trim(waveform: Waveform) -> f64 {
    match waveform {
        Waveform::Saw | Waveform::Triangle | Waveform::Own => 1.0,
        Waveform::Pulse => 0.6,
        Waveform::Sine => 0.8,
    }
}

/// What sound does to the frequency of an oscillator, at both ends of a control step.
#[derive(Debug, Default, Clone, Copy)]
struct Swing {
    /// Whether there is anything that swings it. What comes from outside can begin to do so before anything is
    /// known of its level.
    is_used: bool,
    /// By which share of itself the frequency goes up at most.
    depths: [f64; 2],
    /// How fast it swings, in cycles for each sample.
    pitches: [f64; 2],
}

/// Whether anything is left of a gain in a control step.
fn is_used(ends: [f64; 2]) -> bool {
    ends.iter().any(|end| *end != 0.0)
}

/// Adds sound behind a gain, of which `memory` holds the values. `first` is the place in the control
/// step.
fn add<S: Sample>(to: &mut [S], sound: &[S], gain: Line<S>, first: usize, memory: &mut [S]) {
    if !gain.is_still() {
        let gains = &mut memory[..to.len()];
        gain.write(first, gains);
        for ((to, sample), gain) in to.iter_mut().zip(sound).zip(gains) {
            *to += *sample * *gain;
        }
    } else if gain.end() != S::ZERO {
        for (to, sample) in to.iter_mut().zip(sound) {
            *to += *sample * gain.end();
        }
    }
}
