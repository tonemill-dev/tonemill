//! The tables of the waves, which all synthesizers share.

use std::any::Any;
use std::sync::{Arc, PoisonError, Weak};

use tonemill_core::{ControlStep, Line, Sample, SampleRate, math};

use super::Waveform;
use crate::tools::{Factor, Harmonic, TableChoice, Wave, number};

/// The built-in waves for one sample rate. A pulse is read from those of the saw.
#[derive(Debug)]
pub(super) struct Waves<S> {
    saw: Wave<S>,
    triangle: Wave<S>,
    sine: Wave<S>,
}

impl<S: Sample> Waves<S> {
    fn new(rate: SampleRate) -> Self {
        Self {
            saw: Wave::saw(rate),
            triangle: Wave::triangle(rate),
            sine: Wave::sine(rate),
        }
    }

    /// The tables of a waveform. An own one that is missing is a sine.
    pub(super) fn of<'a>(&'a self, waveform: Waveform, own: Option<&'a Wave<S>>) -> &'a Wave<S> {
        match waveform {
            Waveform::Saw | Waveform::Pulse => &self.saw,
            Waveform::Triangle => &self.triangle,
            Waveform::Sine => &self.sine,
            Waveform::Own => own.unwrap_or(&self.sine),
        }
    }
}

/// The waves for a sample rate, in one sample type or the other.
type Known = (SampleRate, Weak<dyn Any + Send + Sync>);

/// The waves of all rates and sample types in use, which are freed with the last node that has them.
#[derive(Debug, Default, Clone)]
pub(super) struct Library {
    #[expect(
        clippy::disallowed_types,
        reason = "only who makes a node locks it, and never the audio side"
    )]
    waves: Arc<std::sync::Mutex<Vec<Known>>>,
}

impl Library {
    pub(super) fn waves<S: Sample>(&self, rate: SampleRate) -> Arc<Waves<S>> {
        // Whoever failed while it was locked has left a list that still holds.
        let mut all = self.waves.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|(_, waves)| waves.strong_count() > 0);
        let known = all.iter().filter(|(other, _)| *other == rate);
        let mut known = known.filter_map(|(_, waves)| waves.upgrade()?.downcast().ok());
        if let Some(waves) = known.next() {
            return waves;
        }
        let waves = Arc::new(Waves::<S>::new(rate));
        let weak: Weak<Waves<S>> = Arc::downgrade(&waves);
        all.push((rate, weak));
        waves
    }
}

/// The wave with harmonics of these levels, whose highest point is as high as that of the others.
///
/// # Errors
///
/// What is wrong with the levels.
pub(super) fn own<S: Sample>(levels: &[f64], rate: SampleRate) -> Result<Wave<S>, String> {
    const POINTS: u16 = 4_096;

    if let Some(index) = levels.iter().position(|level| !level.is_finite()) {
        let level = levels[index];
        return Err(format!("harmonic {} has the level {level}", index + 1));
    }
    let largest = levels
        .iter()
        .fold(0.0, |most, level| math::max(most, level.abs()));
    if largest == 0.0 {
        return Err("no harmonic has a level".to_owned());
    }
    let wave = |scale: f64| {
        let harmonic = |level: &f64| Harmonic {
            cosine: 0.0,
            sine: level * scale,
        };
        let harmonics: Vec<_> = levels.iter().map(harmonic).collect();
        Wave::<S>::from_harmonics(&harmonics, rate)
            .ok_or("the levels are too small to be scaled up")
    };
    let scale = 1.0 / largest / number(levels.len());
    let first = wave(scale)?;
    // With all of its harmonics.
    let step = ControlStep::for_rate(rate);
    let lowest = 1.0 / f64::from(rate.hz());
    let line = TableChoice::new(Factor::X2, rate, step).follow(Line::new(lowest, lowest, step));
    let phases: Vec<u32> = (0..POINTS).map(|point| u32::from(point) << 20).collect();
    let mut points = vec![S::ZERO; phases.len()];
    first.read(line, 0, &phases, &mut points);
    let peak = points
        .iter()
        .fold(0.0, |peak, point| math::max(peak, (*point).into().abs()));
    if peak == 0.0 {
        return Err("no harmonic is low enough to be heard".to_owned());
    }
    Ok(wave(scale / peak)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The waves take megabytes, so there is one copy for all synthesizers.
    #[test]
    fn synthesizers_share_their_waves_until_the_last_one_goes() {
        let library = Library::default();
        let [one, other] = [44_100, 48_000].map(|hz| SampleRate::new(hz).expect("a valid rate"));
        let first = library.waves::<f32>(one);
        assert!(Arc::ptr_eq(&first, &library.clone().waves(one)));
        assert!(!Arc::ptr_eq(&first, &library.waves(other)));
        assert_eq!(Arc::strong_count(&first), 1);
        let freed = Arc::downgrade(&first);
        drop(first);
        assert!(freed.upgrade().is_none());
    }
}
