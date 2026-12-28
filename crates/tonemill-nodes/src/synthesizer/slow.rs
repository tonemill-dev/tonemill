//! Oscillators that are too slow to be heard, and move something else.

use std::f64::consts::TAU;

use tonemill_core::math;
use tonemill_core::parameter::Reading;

use super::SlowWave;
use crate::tools::scatter;

/// The phase of a slow oscillator through a control step.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct SlowPhase {
    /// In cycles since it began, at both ends of the step.
    ends: [f64; 2],
    /// The same if no bars had ever led it elsewhere.
    alone: [f64; 2],
    /// The cycles that go by in the step at its rate.
    way: f64,
    /// In hertz, at the end.
    hertz: f64,
}

impl SlowPhase {
    /// Goes on by the rate for a control step of so many seconds. If the bars say where it should be
    /// at the end, it comes closer to that, and is there after about two cycles. On the way it goes
    /// at most twice as fast, and never backwards, so that it does not stand out.
    pub(super) fn begin(&mut self, hertz: Reading<f64>, seconds: f64, bars: Option<f64>) {
        /// So close, in cycles, nobody hears the last step.
        const THERE: f64 = 1e-4;

        let start = self.ends[1];
        self.way = f64::midpoint(hertz.before, hertz.now) * seconds;
        let mut end = start + self.way;
        if let Some(bars) = bars {
            let away = bars - end;
            let away = away - away.round();
            // It keeps its own count of the cycles. A random wave would leap with another one.
            end += if away.abs() < THERE {
                away
            } else {
                // It is half a cycle at most, and this no more than twice the way.
                away * (1.0 - math::exp(-2.0 * self.way))
            };
        }
        self.ends = [start, end];
        self.alone = [self.alone[1], self.alone[1] + self.way];
        self.hertz = hertz.now;
    }

    /// Begins anew with a note that nothing came before, after a share of the control step: at the
    /// start of a cycle, or where the bars say.
    pub(super) fn restart(&mut self, share: f64, bars: Option<f64>) {
        // Nothing of what came before may be left, as it differs if the core has left out a rest.
        let end = bars.unwrap_or(self.way * (1.0 - share));
        self.ends = [end - self.way, end];
        self.alone = self.ends;
    }

    /// The phase after a share of the control step.
    pub(super) fn at(&self, share: f64) -> f64 {
        self.ends[0] + (self.ends[1] - self.ends[0]) * share
    }

    /// The same for a voice that has let it start with its note, and so does not follow the bars.
    pub(super) fn alone_at(&self, share: f64) -> f64 {
        self.alone[0] + (self.alone[1] - self.alone[0]) * share
    }

    /// The value of a wave at a phase, from -1 to 1. Its steps take about 2 ms, so that they do not
    /// click. `key` is for the random one.
    pub(super) fn value(&self, wave: SlowWave, phase: f64, key: u64) -> f64 {
        const STEP: f64 = 0.002;

        let step = math::clamp(STEP * self.hertz, 1e-9, 0.25);
        let cycle = phase.floor();
        let place = phase - cycle;
        // From 0 to 1 at the start of the cycle.
        let begins = math::min(place / step, 1.0);
        match wave {
            SlowWave::Sine => math::sin(TAU * place),
            SlowWave::Triangle => 1.0 - 4.0 * ((place + 0.25).fract() - 0.5).abs(),
            SlowWave::Rise => rise(place, step),
            SlowWave::Fall => -rise(place, step),
            SlowWave::Square if place < 0.5 => 2.0 * begins - 1.0,
            SlowWave::Square => 1.0 - 2.0 * math::min((place - 0.5) / step, 1.0),
            SlowWave::Random => {
                let [before, now] = [cycle - 1.0, cycle].map(|cycle| chance(key, cycle));
                before + (now - before) * begins
            }
        }
    }
}

/// From -1 to 1, and back within the step at the end.
fn rise(place: f64, step: f64) -> f64 {
    let way = place / (1.0 - step);
    if way < 1.0 {
        2.0 * way - 1.0
    } else {
        2.0 * (1.0 - place) / step - 1.0
    }
}

/// A number from -1 to 1 that belongs to a cycle.
fn chance(key: u64, cycle: f64) -> f64 {
    // Two whole numbers are never the same bits.
    let [a, b, c, d, ..] = scatter(key ^ scatter(cycle.to_bits())).to_be_bytes();
    f64::from(i32::from_be_bytes([a, b, c, d])) / 2_147_483_648.0
}
