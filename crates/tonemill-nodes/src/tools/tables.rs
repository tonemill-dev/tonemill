//! Tables for waves, and reading them.

use std::f64::consts::{PI, SQRT_2, TAU};

use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use super::memory::{Memory, QUIETEST};
use super::oversampler::Factor;
use super::{number, whole};

/// Samples that are computed in one go. Longer stretches are cut.
const LONGEST: usize = 64;

/// The share of one harmonic in a [`Wave`], as the levels of a cosine and of a sine. Both begin with
/// the cycle.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Harmonic {
    /// The level of the cosine, which begins at its highest point.
    pub cosine: f64,
    /// The level of the sine, which begins at 0 and rises.
    pub sine: f64,
}

impl Harmonic {
    /// The one with number `n`, counted from 1, of a [saw](Wave::saw).
    pub(crate) fn of_saw(n: usize) -> Self {
        Self {
            cosine: 0.0,
            sine: 2.0 / (PI * number(n)),
        }
    }

    /// The same of a [triangle](Wave::triangle).
    pub(crate) fn of_triangle(n: usize) -> Self {
        let level = 8.0 / (PI * PI * number(n) * number(n));
        Self {
            cosine: 0.0,
            sine: match n % 4 {
                1 => level,
                3 => -level,
                _ => 0.0,
            },
        }
    }
}

/// A periodic wave as tables of one cycle, for one sample rate.
///
/// Each table holds a fixed number of harmonics, and has one for each octave: 1, 2, 4 and so on, up
/// to as many as a note of 20 Hz has below Nyquist. Lower notes lack highs.
///
/// Oscillators compute at a higher rate than the session, at least at twice its rate. Then harmonics
/// that come and go while the pitch moves do so above Nyquist, where the
/// [`Lowerer`](super::Lowerer) takes them away. It has to run once only, for the sum of all voices.
/// The whole way leaves false tones below -120 dB up to 0.907 of Nyquist, and changes no level there
/// by more than 0.01 dB.
///
/// ```
/// # use tonemill_core::profile::Fidelity;
/// # use tonemill_core::{ControlStep, Line, SampleRate};
/// # use tonemill_nodes::tools::{Factor, Lowerer, Phase, PhaseResponse, TableChoice, Wave};
/// let rate = SampleRate::new(48_000).expect("a valid rate");
/// let step = ControlStep::for_rate(rate);
/// let factor = Factor::X2;
/// let raised_step = factor.step(step).expect("a short step");
/// let raised_hz = f64::from(factor.rate(rate).expect("a usual rate").hz());
/// let saw = Wave::<f32>::saw(rate);
///
/// // What each voice keeps, and what all of them share.
/// let (mut phase, choice) = (Phase::default(), TableChoice::new(factor, rate, step));
/// let mut lowerer = Lowerer::new(factor, Fidelity::Full, PhaseResponse::Minimum);
///
/// // One control step, in which the pitch rises from 440 to 441 Hz.
/// let cycles = Line::new(440.0 / raised_hz, 441.0 / raised_hz, raised_step);
/// let tables = choice.follow(cycles);
/// let (mut phases, mut raised, mut sound) = ([0; 64], [0.0; 64], [0.0; 32]);
/// phase.advance(cycles, 0, &mut phases);
/// saw.read(tables, 0, &phases, &mut raised);
/// lowerer.process(&raised, &mut sound);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Wave<S> {
    /// The first one has a single harmonic, and each of the others twice as many as the one before.
    tables: Box<[Table<S>]>,
}

/// One cycle of a wave.
#[derive(Debug, Clone, PartialEq)]
struct Table<S> {
    /// The last point of the cycle, then all of them, and then the first two again.
    points: Box<[S]>,
    /// By how much a phase has to be shifted to become the number of a point.
    shift: u32,
}

impl<S: Sample> Table<S> {
    fn new(cycle: &[f64]) -> Self {
        let last = cycle.last().copied();
        let around = last.iter().chain(cycle).chain(&cycle[..2]);
        Self {
            points: around.map(|point| S::from_f64(*point)).collect(),
            shift: u32::BITS - cycle.len().ilog2(),
        }
    }

    /// Reads as many samples as there are phases.
    fn read(&self, phases: &[u32], sound: &mut [S]) {
        const LANES: usize = 8;
        let mut blocks = phases.chunks_exact(LANES);
        let mut sound = sound.chunks_exact_mut(LANES);
        for (phases, sound) in blocks.by_ref().zip(sound.by_ref()) {
            self.lanes::<LANES>(phases, sound);
        }
        let (phases, sound) = (blocks.remainder(), sound.into_remainder());
        for (phases, sound) in phases.chunks_exact(1).zip(sound.chunks_exact_mut(1)) {
            self.lanes::<1>(phases, sound);
        }
    }

    /// Reads `LANES` samples side by side, each on the cubic curve through the four points around it.
    #[inline]
    fn lanes<const LANES: usize>(&self, phases: &[u32], sound: &mut [S]) {
        // The step between two phases is a power of two, so nothing is rounded twice.
        let [half, third, sixth, one] = [0.5, 1.0 / 3.0, 1.0 / 6.0, 1.0 / CYCLE].map(S::from_f64);
        let mut points = [[S::ZERO; 4]; LANES];
        for (points, phase) in points.iter_mut().zip(phases) {
            let index = (phase >> self.shift) as usize;
            points.copy_from_slice(&self.points[index..index + 4]);
        }
        let mut parts = [S::ZERO; LANES];
        for (part, phase) in parts.iter_mut().zip(phases) {
            let rest = phase << (u32::BITS - self.shift);
            *part = S::from_u32(rest) * one;
        }
        for ((sample, points), part) in sound.iter_mut().zip(&points).zip(&parts) {
            let [before, here, next, after] = *points;
            let first = next - before * third - here * half - after * sixth;
            let second = (before + next) * half - here;
            let third = (after - before) * sixth + (here - next) * half;
            *sample = ((third * *part + second) * *part + first) * *part + here;
        }
    }
}

impl<S: Sample> Wave<S> {
    /// The lowest pitch that has all of its harmonics, in hertz.
    const LOWEST: f64 = 20.0;

    /// Falls in a line from 1 to -1 and jumps back.
    #[must_use]
    pub fn saw(rate: SampleRate) -> Self {
        Self::with(rate, usize::MAX, Harmonic::of_saw)
    }

    /// Goes from 0 up to 1, down to -1 and back in lines.
    #[must_use]
    pub fn triangle(rate: SampleRate) -> Self {
        Self::with(rate, usize::MAX, Harmonic::of_triangle)
    }

    /// A single harmonic.
    #[must_use]
    pub fn sine(rate: SampleRate) -> Self {
        Self::with(rate, 1, |_| Harmonic {
            cosine: 0.0,
            sine: 1.0,
        })
    }

    /// Any wave without a constant part, by its harmonics from the first one on. Those that a note
    /// of 20 Hz would have above Nyquist are left out.
    ///
    /// None if a level is not a finite number, or if the wave becomes too high for its samples.
    #[must_use]
    pub fn from_harmonics(harmonics: &[Harmonic], rate: SampleRate) -> Option<Self> {
        let mut levels = harmonics.iter().flat_map(|own| [own.cosine, own.sine]);
        if !levels.all(f64::is_finite) {
            return None;
        }
        let wave = Self::with(rate, harmonics.len(), |n| harmonics[n - 1]);
        let mut points = wave.tables.iter().flat_map(|table| &table.points);
        let is_finite = points.all(|point| point.abs() < S::from_f64(f64::INFINITY));
        is_finite.then_some(wave)
    }

    /// The wave with these harmonics, of which there are `most` at most, counted from 1.
    fn with(rate: SampleRate, most: usize, harmonic: impl Fn(usize) -> Harmonic) -> Self {
        /// Points for the highest harmonic of a table. Four of them give the wave between two, and
        /// with half as many their error would be 25 dB larger.
        const POINTS: usize = 16;
        const LEAST_POINTS: usize = 4_096;
        /// Enough for a rate of 655 kHz. Rates beyond that lack only what nobody hears.
        const MOST: usize = 1 << 14;

        let audible = 0.5 * f64::from(rate.hz()) / Self::LOWEST;
        let most = most.min(whole(audible).clamp(1, MOST).next_power_of_two());
        let harmonics: Vec<Harmonic> = (1..=most).map(harmonic).collect();
        let points = |harmonics: usize| (POINTS * harmonics).max(LEAST_POINTS);

        let octaves = most.max(1).next_power_of_two().ilog2();
        let turns = turns(points(1 << octaves));
        let tables = (0..=octaves).map(|octave| {
            let harmonics = &harmonics[..most.min(1 << octave)];
            Table::new(&cycle(harmonics, points(1 << octave), &turns))
        });
        Self {
            tables: tables.collect(),
        }
    }

    /// How many harmonics it can have, from the first one on. Any beyond were left out.
    pub(crate) fn most(&self) -> usize {
        1 << (self.tables.len() - 1)
    }

    /// Its highest point with all of its harmonics.
    pub(crate) fn peak(&self) -> f64 {
        let points = self.tables.iter().next_back();
        let points = points.into_iter().flat_map(|table| &table.points);
        points.fold(0.0, |peak, point| math::max(peak, (*point).into().abs()))
    }

    /// Reads the wave at these phases, for the stretch that begins at sample `first` of the control
    /// step, counted at the raised rate.
    ///
    /// # Panics
    ///
    /// If there are not as many phases as samples.
    pub fn read(&self, line: TableLine, first: usize, phases: &[u32], sound: &mut [S]) {
        assert_eq!(phases.len(), sound.len(), "a phase for each sample");
        let mut blend = self.blend(&line);
        for ((phases, sound), place) in (phases.chunks(LONGEST))
            .zip(sound.chunks_mut(LONGEST))
            .zip((first..).step_by(LONGEST))
        {
            blend.follow(&line, place, sound.len());
            self.blended(&blend, phases, sound);
        }
    }

    /// Reads a pulse from the tables of a [saw](Self::saw): high for the part of the cycle that
    /// `width` says, and then low. The step between both is 2, and the mean is 0.
    ///
    /// It is a saw minus the same saw later in its cycle. While the width moves, that second one
    /// has another pitch. So the change of the width with each sample has to be added to the pitch
    /// that the [`TableChoice`] hears. At twice the rate, highs up to 0.9 of Nyquist stay whole
    /// while this change is less than 0.1 times the pitch, and at four times the rate up to 0.5
    /// times. Beyond that they lose some tenths of a decibel.
    ///
    /// # Panics
    ///
    /// If there are not as many phases as samples.
    pub fn read_pulse(
        &self,
        line: TableLine,
        width: Line<f64>,
        first: usize,
        phases: &[u32],
        sound: &mut [S],
    ) {
        assert_eq!(phases.len(), sound.len(), "a phase for each sample");
        let mut blend = self.blend(&line);
        let mut widths = [0.0; LONGEST];
        let (mut later, mut second) = ([0; LONGEST], [S::ZERO; LONGEST]);
        for ((phases, sound), place) in (phases.chunks(LONGEST))
            .zip(sound.chunks_mut(LONGEST))
            .zip((first..).step_by(LONGEST))
        {
            let samples = sound.len();
            width.write(place, &mut widths[..samples]);
            for ((later, phase), width) in later.iter_mut().zip(phases).zip(&widths) {
                *later = phase.wrapping_sub(part_of_cycle(*width));
            }
            blend.follow(&line, place, samples);
            self.blended(&blend, phases, sound);
            self.blended(&blend, &later[..samples], &mut second[..samples]);
            for (sample, second) in sound.iter_mut().zip(&second) {
                *sample -= *second;
            }
        }
    }

    /// Finds the tables for a control step.
    fn blend(&self, line: &TableLine) -> Blend<S> {
        let richest = self.tables.len() - 1;
        let [start, end] = [line.pitch.start(), line.pitch.end()]
            .map(|pitch| Blend::at(line.highest, pitch, richest));
        let (table, share) = end;
        // The pitch goes in a line, so what holds at both ends holds in between.
        if start == end && share == S::ONE {
            return Blend::Alone(table);
        }
        Blend::Pairs {
            richest,
            tables: [table; LONGEST],
            shares: [share; LONGEST],
        }
    }

    /// Reads up to `LONGEST` samples from the tables that belong to each.
    fn blended(&self, blend: &Blend<S>, phases: &[u32], sound: &mut [S]) {
        let (tables, shares) = match blend {
            Blend::Alone(table) => return self.tables[*table].read(phases, sound),
            Blend::Pairs { tables, shares, .. } => (tables, shares),
        };
        let mut start = 0;
        for run in tables[..sound.len()].chunk_by(|one, next| one == next) {
            let range = start..start + run.len();
            start = range.end;
            let (phases, sound) = (&phases[range.clone()], &mut sound[range.clone()]);
            let (table, shares) = (run[0], &shares[range]);
            self.tables[table].read(phases, sound);
            if shares.iter().all(|share| *share == S::ONE) {
                continue;
            }
            let mut poorer = [S::ZERO; LONGEST];
            let poorer = &mut poorer[..sound.len()];
            self.tables[table - 1].read(phases, poorer);
            for ((sample, poorer), share) in sound.iter_mut().zip(poorer).zip(shares) {
                // The same bits as without the other table.
                if *share != S::ONE {
                    *sample = *poorer + (*sample - *poorer) * *share;
                }
            }
        }
    }
}

/// From which tables the samples of a control step come.
#[expect(
    clippy::large_enum_variant,
    reason = "there is one at a time, on the stack"
)]
enum Blend<S> {
    /// All of them from this one.
    Alone(usize),
    /// Each from two neighbours: the richer one, and its share.
    Pairs {
        tables: [usize; LONGEST],
        shares: [S; LONGEST],
        /// The richest one that there is.
        richest: usize,
    },
}

impl<S: Sample> Blend<S> {
    /// For so many samples from a place in the control step on.
    fn follow(&mut self, line: &TableLine, place: usize, samples: usize) {
        let Self::Pairs {
            tables,
            shares,
            richest,
        } = self
        else {
            return;
        };
        if line.pitch.is_still() {
            return;
        }
        let mut pitches = [0.0; LONGEST];
        line.pitch.write(place, &mut pitches[..samples]);
        let blends = tables.iter_mut().zip(shares);
        for ((table, share), pitch) in blends.zip(&pitches[..samples]) {
            (*table, *share) = Self::at(line.highest, *pitch, *richest);
        }
    }

    /// The richer table for one sample, and its share. The harmonics of the pitch may go up to
    /// `highest`.
    #[inline]
    fn at(highest: f64, pitch: f64, richest: usize) -> (usize, S) {
        const FRACTION: u32 = f64::MANTISSA_DIGITS - 1;
        const ONE: u64 = 1.0_f64.to_bits();
        /// One over the way from a power of two to the middle of the octave above it.
        const TO_MIDDLE: f64 = 1.0 / (SQRT_2 - 1.0);

        // For so many harmonics there is room, and always for the first.
        let room = math::max(highest / pitch, 1.0).to_bits() - ONE;
        // The exponent counts octaves, and the fraction is the place between two of them.
        let octave = (room >> FRACTION) as usize;
        // The first table has no poorer one beside it, and the richest one no richer one.
        if octave == 0 || octave > richest {
            return (octave.min(richest), S::ONE);
        }
        let place = f64::from_bits(room & ((1 << FRACTION) - 1) | ONE) - 1.0;
        let share = math::min(place * TO_MIDDLE, 1.0);
        (octave, S::from_f64(share * share * (3.0 - 2.0 * share)))
    }
}

/// All phases of a cycle, as a number.
const CYCLE: f64 = 4_294_967_296.0;

/// A part of a cycle, from -0.5 to 0.5, as a phase. What lies beyond is held there, and what is not
/// a number is 0.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it is held within its range, and backwards is the same as almost a whole cycle on"
)]
#[inline]
fn step_of_phase(cycles: f64) -> u32 {
    (cycles * CYCLE) as i32 as u32
}

/// A part of a cycle from 0 to 1 as a phase. What lies beyond is held there.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "it is held within its range"
)]
#[inline]
fn part_of_cycle(cycles: f64) -> u32 {
    (cycles * CYCLE) as u32
}

/// Where an oscillator is in its cycle.
///
/// Phases are whole numbers, 2^32 for a cycle. So they wrap around by themselves, no error adds up,
/// and an [offset](Self::offset), as for modulating the phase, is added with `wrapping_add`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Phase(u32);

impl Phase {
    /// The phase that is the first to be read. With a number that comes by chance, any phase is as
    /// likely.
    #[must_use]
    pub const fn new(phase: u32) -> Self {
        Self(phase)
    }

    /// Cycles as a phase, to add them to others. These can be many turns, forwards or backwards, up
    /// to 2^31 of them. What is not a number is 0.
    ///
    /// ```
    /// # use tonemill_nodes::tools::Phase;
    /// let quarter = 1 << 30;
    /// assert_eq!(Phase::offset(3.25), quarter);
    /// assert_eq!(Phase::offset(-0.75), quarter);
    /// ```
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole turns are left out, and backwards is the same as the rest of a cycle on"
    )]
    #[must_use]
    #[inline]
    pub fn offset(cycles: f64) -> u32 {
        (cycles * CYCLE) as i64 as u32
    }

    /// Writes the phase of each sample of a stretch, which begins at sample `first` of the control
    /// step, while the pitch moves along a line. Both are at the raised rate, and the pitch is in
    /// cycles for each sample.
    pub fn advance(&mut self, cycles: Line<f64>, first: usize, phases: &mut [u32]) {
        if cycles.is_still() {
            let step = step_of_phase(cycles.end());
            for phase in phases {
                *phase = self.0;
                self.0 = self.0.wrapping_add(step);
            }
            return;
        }
        let mut pitches = [0.0; 32];
        for (part, phases) in phases.chunks_mut(pitches.len()).enumerate() {
            let pitches = &mut pitches[..phases.len()];
            cycles.write(first + part * 32, pitches);
            self.advance_by(pitches, phases);
        }
    }

    /// The same for a pitch that has a value for each sample, because sound modulates it. Below 0 it
    /// runs backwards. The pitch is held at half a cycle for each sample.
    ///
    /// # Panics
    ///
    /// If there are not as many phases as pitches.
    pub fn advance_by<S: Sample>(&mut self, cycles: &[S], phases: &mut [u32]) {
        assert_eq!(cycles.len(), phases.len(), "a phase for each pitch");
        for (phase, cycles) in phases.iter_mut().zip(cycles) {
            *phase = self.0;
            self.0 = self.0.wrapping_add(step_of_phase((*cycles).into()));
        }
    }
}

/// Finds the tables for one oscillator, so that no harmonic folds back into what is heard.
///
/// Neighbouring tables fade into each other over half an octave, so nothing jumps while the pitch
/// moves. If sound modulates the pitch, following every swing of it would itself make false tones.
/// So then the tables [hold](Self::hold) for the highest pitch of the last 0.2 s, and only after
/// that sink to a lower one, by an octave in another 0.2 s.
///
/// How good this is depends on the rate, on the pitch, and on how fast and how far it swings. Twice
/// the rate is enough for a pitch that bends. For one that sound modulates it takes eight times the
/// rate. Up to a swing of twice the pitch, false tones then stay
///
/// - below -95 dB if the pitch is up to a twentieth of the rate of the session, and the modulating
///   sound has nothing above a tenth of it, which are 2.4 and 4.8 kHz at 48 kHz,
/// - below -80 dB for a pitch of up to 10 kHz with the same sound.
///
/// While a higher pitch is held, highs can be missing. At eight times the rate this begins more than
/// two octaves below it, and at twice the rate at once. So an instrument resets the choice when a
/// voice starts.
///
/// Its [`Memory`] is about that pitch alone. It is silent if none is held, and a choice that only
/// [follows](Self::follow) remembers nothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableChoice {
    /// The highest frequency that a harmonic may have, in cycles for each raised sample. Further up it
    /// would fold into the range that the lowerer passes, if nothing else ends the tables before.
    highest: f64,
    /// The raised rate.
    hertz: f64,
    step: ControlStep,
    pitch: Held,
}

impl TableChoice {
    /// For an oscillator that computes at `factor` times the rate of the session. `rate` and `step`
    /// are those of the session.
    ///
    /// # Panics
    ///
    /// If the control step has 2^32 samples or more at the raised rate.
    #[must_use]
    pub fn new(factor: Factor, rate: SampleRate, step: ControlStep) -> Self {
        /// Where the filters of the lowerer pass nothing any more, in parts of Nyquist.
        const STOP: f64 = 2.0 - 20.0 / 22.05;

        let raised = factor.step(step);
        Self {
            hertz: f64::from(rate.hz()) * number(factor.get()),
            highest: 1.0 - 0.5 * STOP / number(factor.get()),
            step: raised.expect("a control step of less than 2^32 samples"),
            pitch: Held::new(rate, step),
        }
    }

    /// The same, with no harmonic above this frequency. Those up to half of it stay whole. The first
    /// harmonic is always there.
    ///
    /// By itself, a choice lets harmonics fold back at the raised rate, as long as the lowerer takes
    /// away what comes of it. A curve between the two would turn that into false tones that are
    /// heard. It also makes the more of them, the further up the harmonics go. So tables in front of
    /// a curve end much earlier: at 43,500 Hz, all that is heard is whole. A
    /// [`SoftSaturation`](super::SoftSaturation) that drives one note 16 times then leaves false
    /// tones below -100 dB at a raised rate of 1.4 MHz or more.
    ///
    /// ```
    /// # use tonemill_core::{ControlStep, SampleRate};
    /// # use tonemill_nodes::tools::{Factor, TableChoice};
    /// let rate = SampleRate::new(48_000).expect("a valid rate");
    /// let step = ControlStep::for_rate(rate);
    /// let choice = TableChoice::new(Factor::X32, rate, step).with_end(43_500.0);
    /// ```
    #[must_use]
    pub fn with_end(self, hertz: f64) -> Self {
        Self {
            highest: math::min(hertz / self.hertz, self.highest),
            ..self
        }
    }

    /// The same for a part of the control step, which has so many raised samples. It is only for
    /// tables that [follow](Self::follow) the pitch.
    pub(crate) fn during(self, step: ControlStep) -> Self {
        Self { step, ..self }
    }

    /// The highest frequency in hertz that a harmonic may have.
    pub(crate) fn end(&self) -> f64 {
        self.highest * self.hertz
    }

    /// The tables for a control step in which the pitch goes along this line, in cycles for each
    /// raised sample.
    ///
    /// If the pitch jumps within a step, as when a voice goes on with another note, this gives the
    /// tables for what is left of the step from the line that holds from there on.
    #[must_use]
    pub fn follow(&self, cycles: Line<f64>) -> TableLine {
        // Not limited, as such a line can come from far above where the pitch ever is.
        self.line(either_way(cycles.start()), either_way(cycles.end()))
    }

    /// The tables for a control step in which sound modulates the pitch, with the pitch at each
    /// sample of the whole step.
    ///
    /// [`end_step`](Memory::end_step) has to follow at the end of the step. Without it, the highest
    /// pitch is held for ever, and highs are missing.
    pub fn hold<S: Sample>(&mut self, cycles: &[S]) -> TableLine {
        const LANES: usize = 8;
        let infinity = S::from_f64(f64::INFINITY);
        // What is not finite counts for nothing.
        let higher = |highest: S, cycles: S| {
            let cycles = cycles.abs();
            let is_higher = cycles > highest && cycles < infinity;
            if is_higher { cycles } else { highest }
        };
        // Side by side.
        let mut highest = [S::ZERO; LANES];
        for cycles in cycles.chunks(LANES) {
            for (highest, cycles) in highest.iter_mut().zip(cycles) {
                *highest = higher(*highest, *cycles);
            }
        }
        let highest = limited(highest.into_iter().fold(S::ZERO, math::max).into());
        self.pitch.hear(highest);
        self.line(highest, highest)
    }

    /// The tables for a pitch that goes from one value to another, or for the one that is held.
    fn line(&self, start: f64, end: f64) -> TableLine {
        let [held, sunk] = self.pitch.ends();
        let (start, end) = (math::max(held, start), math::max(sunk, end));
        TableLine {
            pitch: Line::new(start, end, self.step),
            highest: self.highest,
        }
    }
}

impl Memory for TableChoice {
    fn reset(&mut self) {
        self.pitch.reset();
    }

    fn end_step(&mut self) -> bool {
        self.pitch.end_step()
    }
}

/// The highest value of the last 0.2 seconds, which then sinks slowly.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Held {
    /// How many control steps a value is held, and by how much it sinks with each one after that.
    holds: usize,
    sinks: f64,
    /// The one that is held at the start of this step, or 0, and how many steps have passed since it
    /// was heard.
    value: f64,
    passed: usize,
    /// The highest one of this step.
    heard: f64,
}

impl Held {
    pub(crate) fn new(rate: SampleRate, step: ControlStep) -> Self {
        /// Seconds for which a value is held, as long as one swing at 5 Hz.
        const HOLDS: f64 = 0.2;
        /// Seconds in which it then sinks by an octave.
        const SINKS: f64 = 0.2;

        let seconds = number(step.samples()) / f64::from(rate.hz());
        Self {
            holds: whole(HOLDS / seconds),
            sinks: math::exp2(-seconds / SINKS),
            value: 0.0,
            passed: 0,
            heard: 0.0,
        }
    }

    pub(crate) fn hear(&mut self, value: f64) {
        self.heard = math::max(self.heard, value);
    }

    /// What is held at the start of this step and at its end, if nothing higher is heard in it.
    pub(crate) fn ends(&self) -> [f64; 2] {
        let sunk = if self.passed < self.holds {
            self.value
        } else {
            self.value * self.sinks
        };
        [self.value, sunk]
    }
}

impl Memory for Held {
    fn reset(&mut self) {
        self.value = 0.0;
        self.passed = 0;
        self.heard = 0.0;
    }

    fn end_step(&mut self) -> bool {
        let [_, sunk] = self.ends();
        // Samples do not meet the peak of each swing exactly.
        if self.heard > 0.99 * self.value {
            self.passed = 0;
        } else {
            self.passed = self.passed.saturating_add(1);
        }
        self.value = math::max(sunk, self.heard);
        self.heard = 0.0;
        if self.value < QUIETEST {
            self.reset();
        }
        self.value == 0.0
    }
}

/// A pitch in cycles for each sample, forwards and up to half a cycle.
fn limited(cycles: f64) -> f64 {
    math::min(either_way(cycles), 0.5)
}

/// A pitch in cycles for each sample, forwards. What is not finite counts for nothing.
fn either_way(cycles: f64) -> f64 {
    let cycles = cycles.abs();
    if cycles.is_finite() { cycles } else { 0.0 }
}

/// The tables that an oscillator reads in one control step, from [`TableChoice`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TableLine {
    /// The pitch, or a higher one that is held, in cycles for each raised sample.
    pitch: Line<f64>,
    /// The highest frequency that a harmonic may have, in the same unit.
    highest: f64,
}

/// The first half of a circle in steps of `2 * PI / points`.
fn turns(points: usize) -> Vec<[f64; 2]> {
    let turn = |point: usize| {
        let angle = TAU * number(point) / number(points);
        [math::cos(angle), math::sin(angle)]
    };
    (0..points / 2).map(turn).collect()
}

/// Adds up harmonics at so many points of the cycle, by a fast Fourier transform. `turns` are for
/// at least as many points.
fn cycle(harmonics: &[Harmonic], points: usize, turns: &[[f64; 2]]) -> Vec<f64> {
    let shift = usize::BITS - points.ilog2();
    let mut sums = vec![[0.0; 2]; points];
    // The real part of the sum of `(cosine - i sine) * e^(i n x)`.
    for (harmonic, n) in harmonics.iter().zip(1_usize..) {
        sums[n.reverse_bits() >> shift] = [harmonic.cosine, -harmonic.sine];
    }
    let mut half = 1;
    while half < points {
        let turns = turns.iter().step_by(turns.len() / half);
        for block in sums.chunks_exact_mut(2 * half) {
            let (first, second) = block.split_at_mut(half);
            for ((first, second), turn) in first.iter_mut().zip(second).zip(turns.clone()) {
                let turned = [
                    second[0] * turn[0] - second[1] * turn[1],
                    second[0] * turn[1] + second[1] * turn[0],
                ];
                *second = [first[0] - turned[0], first[1] - turned[1]];
                *first = [first[0] + turned[0], first[1] + turned[1]];
            }
        }
        half *= 2;
    }
    sums.into_iter().map(|[real, _]| real).collect()
}
