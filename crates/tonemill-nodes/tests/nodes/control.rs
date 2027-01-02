//! Nodes that make CV: exact times and levels, the same however a node is called and after every jump.

use std::f64::consts::TAU;

use tonemill_core::control::ControlSide;
use tonemill_core::graph::{CvAction, Edge, NodeId, NodeSpec, Target};
use tonemill_core::node::{MakeNode, NodeType, Session, Signal};
use tonemill_core::nodes::source;
use tonemill_core::parameter::{Choice, Values};
use tonemill_core::unit::{
    Decibels, Hertz, Octaves, Plain, QuarterNotes, Rate, Ratio, Seconds, Semitones, Time, Unit,
};
use tonemill_core::{
    Amount, Flicks, Layout, Line, Meter, NoteAction, NoteId, Pitch, Position, Sample, Tempo,
    Transport, math,
};
use tonemill_nodes::basic::{Pan, pan};
use tonemill_nodes::control::follower::Detector;
use tonemill_nodes::control::slow_oscillator::{self as slow, SlowWave};
use tonemill_nodes::control::{
    AudioToCv, Constant, ConvertCv, CvToAudio, Envelope, Follower, MixCv, SlowOscillator, constant,
    convert, cv_to_audio, envelope, follower, mix,
};
use tonemill_nodes::equalizer::{self, Equalizer};
use tonemill_nodes::synthesizer::{self as synth, Filtering, StartPhase, Synthesizer, Waveform};
use tonemill_nodes::tools;

use crate::every_node::{bits, differs, digest, sessions, slices, sounds};
use crate::rig::{Heard, NODE, Rig, SOURCE, Way, measure_memory};
use crate::support::{db, noise, number, rate, step};

const RATES: [u32; 3] = [44_100, 96_000, 192_000];

/// Those that give another value for each cycle by chance come last.
const WAVES: [SlowWave; 7] = [
    SlowWave::Sine,
    SlowWave::Triangle,
    SlowWave::Rise,
    SlowWave::Fall,
    SlowWave::Square,
    SlowWave::Random,
    SlowWave::Wander,
];

fn start(id: u64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(60.0).expect("a pitch"),
        velocity: Amount::clamped(1.0),
    }
}

fn end(id: u64) -> NoteAction {
    NoteAction::End {
        id: NoteId(id),
        velocity: Amount::HALF,
    }
}

/// Music at a tempo at which a quarter note lasts a quarter of a second, that runs from a time on.
fn music(hz: u32, time: Flicks, quarter_notes: i32) -> Transport {
    let tempo = Tempo::from_bpm(240).expect("a tempo");
    let meter = Meter::new(4, 4).expect("a valid meter");
    let from = Position::from_quarter_notes(quarter_notes);
    Transport::new(rate(hz), tempo, meter)
        .moved_to(time, from)
        .started(time)
}

type Case<S> = (&'static str, fn(Session, Layout) -> Rig<S>);

/// Every node, with settings that take other ways through it.
fn nodes<S: Sample>() -> Vec<Case<S>> {
    fn plain<S: Sample, T: MakeNode<S> + Default>(session: Session, layout: Layout) -> Rig<S> {
        Rig::in_session::<T>(session, layout)
    }
    vec![
        ("slow oscillator", plain::<S, SlowOscillator>),
        ("slow oscillator in time", |session, layout| {
            plain::<S, SlowOscillator>(session, layout)
                .with(slow::RATE, QuarterNotes(0.5))
                .still(slow::RATE)
        }),
        ("envelope", plain::<S, Envelope>),
        ("follower", plain::<S, Follower>),
        ("follower of peaks", |session, layout| {
            plain::<S, Follower>(session, layout).set(follower::DETECTOR, Detector::Peaks)
        }),
        ("constant", plain::<S, Constant>),
        ("cv mix", plain::<S, MixCv>),
        ("cv convert", plain::<S, ConvertCv>),
        ("cv convert to semitones", |session, layout| {
            plain::<S, ConvertCv>(session, layout)
                .set(convert::FROM, Unit::Hertz)
                .set(convert::TO, Unit::Semitones)
        }),
        ("audio to cv", plain::<S, AudioToCv>),
        ("cv to audio", plain::<S, CvToAudio>),
    ]
}

/// Lets a node hear sound, notes at any sample, and music that starts, jumps and stops.
fn play<S: Sample>(rig: &Rig<S>, measure: impl FnMut(&mut dyn FnMut())) -> Heard<S> {
    let sounds = sounds(rig, 192);
    let (hz, samples) = (rig.hz(), rig.step());
    let description = rig.description();
    let hears_notes = description.inputs().any(|end| end.signal == Signal::Notes);
    let send = |step: usize, time, control: &mut ControlSide<S>| {
        let transport = match step {
            20 => Some(music(hz, time, 0)),
            // In the middle of a step.
            80 => Some(music(hz, time + Flicks::from_sample(7, rate(hz)), 3)),
            150 => Some(music(hz, time, 5).stopped(time)),
            _ => None,
        };
        if let Some(transport) = transport {
            control.send_transport(transport).expect("room");
        }
        if !hears_notes {
            return;
        }
        let id = step as u64 / 9;
        let (sample, note) = match step % 9 {
            3 => (step % samples, start(id)),
            // Some are held into the next one.
            8 if id % 3 > 0 => (0, end(id)),
            _ if step == 170 => (5, NoteAction::AllEnd),
            _ => return,
        };
        let time = time + Flicks::from_sample(sample as u64, rate(hz));
        control.send_note(NODE, time, note).expect("room");
    };
    rig.run_measured(&slices(&sounds), send, measure)
}

fn check_ways<S: Sample>(sessions: &[(Session, Layout)]) {
    for (name, make) in nodes::<S>() {
        for (session, layout) in sessions {
            let what = format!("{name} at {} Hz", session.rate().hz());
            let rig = || {
                let rig = make(session.clone(), layout.clone()).moved();
                if rig.inputs().is_empty() {
                    rig.steps(192)
                } else {
                    rig
                }
            };
            let whole = play(&rig(), |compute| compute());
            let values = whole.cv.iter().flatten().copied();
            let sound = whole.sound.iter().flatten().map(|one| (*one).into());
            let mut values: Vec<f64> = values.chain(sound).collect();
            values.sort_unstable_by(f64::total_cmp);
            values.dedup();
            assert!(values.len() > 50, "{what} hardly moves");
            let other = play(&rig().way(Way::CutAndSkipped), |compute| compute());
            let first = differs(&bits(&whole), &bits(&other));
            assert_eq!(first, None, "{what}: the first value that differs");
        }
    }
}

#[test]
fn cuts_and_rest_change_nothing() {
    check_ways::<f32>(&sessions()[1..]);
    check_ways::<f64>(&sessions()[..1]);
}

/// A change that is meant to change what comes out changes these too.
const DIGESTS: [&str; 11] = [
    "slow oscillator: E74C408E15F57408",
    "slow oscillator in time: 06D9644BBCF17532",
    "envelope: 265CF428641FA997",
    "follower: 27E9592C8893A28E",
    "follower of peaks: 8906A8C2B4C5395A",
    "constant: 1E81E88B50306D9D",
    "cv mix: 58BD29D5A3E4E357",
    "cv convert: 6AFCEE06B38E26D4",
    "cv convert to semitones: 3209E9FDB802A105",
    "audio to cv: 5D1EAAC8F9F2EBBD",
    "cv to audio: 0E2CA066C412497E",
];

#[test]
fn every_platform_gives_the_same_bits() {
    let [(session, layout), ..] = sessions();
    let digests = nodes::<f32>().into_iter().map(|(name, make)| {
        let rig = make(session.clone(), layout.clone()).moved().steps(192);
        let digest = digest(&play(&rig, |compute| compute()));
        format!("{name}: {digest:016X}")
    });
    let digests: Vec<_> = digests.collect();
    assert_eq!(digests, DIGESTS, "{digests:#?}");
}

#[test]
fn nothing_takes_memory() {
    let [(session, layout), ..] = sessions();
    for (name, make) in nodes::<f32>() {
        let mut taken = (0, 0);
        let rig = make(session.clone(), layout.clone()).moved().steps(192);
        play(&rig, |compute| {
            let info = measure_memory(compute);
            taken = (taken.0 + info.count_total, taken.1 + info.count_current);
        });
        assert_eq!(taken, (0, 0), "{name}");
    }
}

/// What comes out at the end of each control step, for a node that hears no sound.
fn values(rig: Rig<f64>, steps: usize) -> Vec<f64> {
    rig.steps(steps).run(&[]).cv.swap_remove(0)
}

fn slow_oscillator(hz: u32, wave: SlowWave) -> Rig<f64> {
    Rig::new::<SlowOscillator>(hz, Layout::mono()).with(slow::WAVE, wave)
}

/// It begins at the sample of the note, and goes at its rate whatever the sample rate.
#[test]
fn a_slow_oscillator_starts_with_a_note_and_keeps_its_rate() {
    for hz in RATES {
        for wave in [SlowWave::Sine, SlowWave::Square, SlowWave::Random] {
            let rig = slow_oscillator(hz, wave)
                // Five times in a second.
                .with(slow::RATE, Rate::from(QuarterNotes(0.8)))
                .with(slow::RESTART, true);
            let (step, begin) = (rig.step(), 100 * rig.step() + 13);
            let steps = usize::try_from(hz).expect("a small number") / step;
            let rig = rig.play([(begin, start(1))]).steps(100 + steps);
            // The bars of music that runs do not lead it then.
            let heard = rig.run_with(&[], |step, time, control| {
                if step == 0 {
                    control.send_transport(music(hz, time, 1)).expect("room");
                }
            });
            let values = &heard.cv[0];
            let mut levels = vec![None; 6];
            for (place, value) in values.iter().enumerate().skip(100) {
                let seconds = number((place + 1) * step - begin) / f64::from(hz);
                let cycles = seconds * 5.0;
                // A step takes 2 ms, in which it is somewhere between.
                if (2.0 * cycles).fract() < 0.03 {
                    continue;
                }
                let expected = match wave {
                    SlowWave::Sine => math::sin(TAU * cycles),
                    SlowWave::Square if cycles.fract() < 0.5 => 1.0,
                    SlowWave::Square => -1.0,
                    // The same for a whole cycle, wherever that is.
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "few"
                    )]
                    _ => *levels[cycles as usize].get_or_insert(*value),
                };
                let away = (value - expected).abs();
                assert!(away < 1e-9, "{wave:?} at {hz} Hz, {cycles}: {value}");
            }
            levels.dedup();
            assert!(wave != SlowWave::Random || levels.len() >= 5, "{levels:?}");
        }
    }
}

/// A slow oscillator that swings once in two quarter notes, in music that starts at so many of them.
/// It may jump to others, and the length may move there from three.
fn in_time(wave: SlowWave, from: i32, jump: Option<(usize, i32)>, moves: bool) -> Vec<f64> {
    let hz = 48_000;
    let length = |quarter_notes| Rate::from(QuarterNotes(quarter_notes));
    let rig = slow_oscillator(hz, wave).with(slow::RATE, length(if moves { 3.0 } else { 2.0 }));
    let heard = rig.steps(6_000).run_with(&[], |step, time, control| {
        if step == 0 {
            let transport = music(hz, time, from);
            control.send_transport(transport).expect("room");
        }
        if let Some((_, to)) = jump.filter(|(at, _)| *at == step) {
            let transport = music(hz, time, to);
            control.send_transport(transport).expect("room");
        }
        if moves && (100..=300).contains(&step) {
            let length = length(3.0 - number(step - 100) / 200.0);
            let sent = control.send_value(NODE, slow::RATE, time, length);
            sent.expect("room");
        }
    });
    heard.cv.into_iter().next().expect("CV")
}

/// Wherever the music comes from, the same place in it gives the same value.
#[test]
fn a_slow_oscillator_is_where_the_bars_are() {
    for wave in WAVES {
        // A quarter note takes 375 control steps.
        let through = in_time(wave, 0, None, false);
        let there = in_time(wave, 5, None, false);
        // The first 2 ms are the way there from where it was before the music.
        assert_eq!(
            through[5 * 375 + 3..],
            there[3..6_000 - 5 * 375],
            "{wave:?}"
        );
        let jumped = in_time(wave, 0, Some((400, 5)), false);
        assert_eq!(jumped[..400], through[..400], "{wave:?}");
        // It goes there within 2 ms, which are three control steps, and not at once.
        assert_eq!(jumped[403..], there[3..6_000 - 400], "{wave:?}");
        let furthest = |values: &[f64]| {
            let ways = values.windows(2).map(|pair| (pair[1] - pair[0]).abs());
            ways.fold(0.0, math::max)
        };
        assert!(furthest(&jumped) < 0.8, "{wave:?}");

        // After its length has moved, it needs some cycles, on a smooth way. So late in a piece, the
        // bars would lead it through many at once.
        let through = in_time(wave, 200, None, false);
        let moved = in_time(wave, 200, None, true);
        for (place, (moved, through)) in moved.iter().zip(&through).enumerate().skip(4_500) {
            assert!((moved - through).abs() < 1e-9, "{wave:?}, {place}: {moved}");
        }
        if matches!(wave, SlowWave::Sine | SlowWave::Triangle | SlowWave::Wander) {
            let (usual, most) = (furthest(&through[3..]), furthest(&moved[3..]));
            assert!(most < 2.2 * usual, "{wave:?}: {most} instead of {usual}");
        }
    }
}

#[test]
fn a_slow_oscillator_takes_its_chance_from_the_seed() {
    let random = |seed| {
        let rig = slow_oscillator(48_000, SlowWave::Random).with(slow::RATE, Rate::Hertz(10.0));
        values(rig.seed(seed), 600)
    };
    assert_eq!(random(1), random(1));
    assert_ne!(random(1), random(2));
}

/// The first half of a quarter note is high and the second one low, for whatever it moves.
#[test]
fn a_slow_oscillator_moves_a_pan_and_a_cutoff() {
    let hz = 48_000;
    let square = NodeSpec::new(slow::NAME)
        .with_value(slow::WAVE, SlowWave::Square)
        .with_value(slow::RATE, Rate::from(QuarterNotes(1.0)));
    // Left and right in both halves, when the filter and the pan have settled.
    let levels = |rig: Rig<f64>| {
        let sound = match rig.inputs()[..] {
            [] => Vec::new(),
            _ => vec![noise::<f64>(12_000)],
        };
        let heard = rig.steps(375).run_with(&[&sound], |step, time, control| {
            if step == 0 {
                control.send_transport(music(hz, time, 0)).expect("room");
            }
        });
        let level = |sound: &[f64]| {
            let power: f64 = sound.iter().map(|one| one * one).sum();
            db((power / number(sound.len())).sqrt())
        };
        let halves = heard.sound.iter();
        let halves = halves.flat_map(|sound| [level(&sound[2_000..6_000]), level(&sound[8_000..])]);
        halves.collect::<Vec<_>>()
    };
    let check = |what: &str, still: [Rig<f64>; 2], moved: Rig<f64>| {
        let [high, low] = still.map(&levels);
        let moved = levels(moved);
        let pairs = high.iter().zip(&low).zip(&moved).enumerate();
        for (place, ((high, low), moved)) in pairs {
            let expected = if place % 2 == 0 { high } else { low };
            assert!((moved - expected).abs() < 0.05, "{what}, {place}: {moved}");
        }
        assert!((moved[0] - moved[1]).abs() > 3.0, "{what}: {moved:?}");
    };

    let panned = |to| Rig::new::<Pan>(hz, Layout::mono()).with(pan::PAN, to);
    check(
        "pan",
        [panned(0.5), panned(-0.5)],
        panned(0.0).swing(square.clone(), pan::PAN, Plain(0.5)),
    );
    let filtered = |cutoff| {
        Rig::new::<Synthesizer>(hz, Layout::mono())
            .play([(0, start(1))])
            .with(synth::WAVE, Waveform::Saw)
            .with(synth::OSCILLATOR_LEVEL.at(1), Decibels(f64::NEG_INFINITY))
            .with(synth::START_PHASE, StartPhase::Fixed)
            .with(synth::FILTER, Filtering::Low)
            .with(synth::ENVELOPE_TO_CUTOFF, Octaves(0.0))
            .with(synth::SUSTAIN, Ratio(1.0))
            .with(synth::CUTOFF, Hertz(cutoff))
    };
    check(
        "cutoff",
        [filtered(500.0), filtered(125.0)],
        filtered(250.0).swing(square, synth::CUTOFF, Semitones(12.0)),
    );
}

/// The cut of an equalizer lies where the level of its own sound says, two octaves higher for each
/// 20 dB more. Before the first sound there is silence, for which no level is low enough.
#[test]
fn a_louder_sound_opens_a_filter() {
    let cut = |frequency| {
        Rig::<f64>::new::<Equalizer>(48_000, Layout::mono())
            .set(equalizer::BANDS, 1)
            .with(equalizer::KIND.at(0), equalizer::Kind::HighCut24)
            .with(equalizer::FREQUENCY.at(0), Hertz(frequency))
    };
    let (level, scaled) = (NodeId::new(10), NodeId::new(11));
    let nodes = [
        (level, NodeSpec::new(follower::NAME)),
        (
            scaled,
            // From -40 dB to 0 dB it goes from 0 to 1.
            NodeSpec::new(convert::NAME)
                .with_setting(convert::FROM, Unit::Decibels)
                .with_setting(convert::TO, Unit::Plain)
                .with_value(convert::scale::<Plain>(), Plain(0.025))
                .with_value(convert::offset::<Plain>(), Plain(1.0)),
        ),
    ];
    let cutoff = Target::parameter(NODE, equalizer::FREQUENCY.at(0), CvAction::Moves);
    let edges = [
        Edge::new((SOURCE, source::OUT), (level, follower::IN)),
        Edge::new((level, follower::LEVEL), (scaled, convert::IN)),
        Edge::new((scaled, convert::OUT), cutoff).with_gain(Semitones(48.0)),
    ];
    let moved = cut(250.0).beside(nodes, edges);

    // How much of a tone is left once the follower has settled.
    let left = |rig: &Rig<f64>, loudness: f64| {
        let Ratio(gain) = Decibels(loudness).into();
        let angle = |sample| TAU * number(sample) / 48.0;
        let sound = (0..48_000).map(|sample| gain * math::sin(angle(sample)));
        let sound = sound.collect::<Vec<_>>();
        let heard = rig.run(&[std::slice::from_ref(&sound)]);
        let power = |sound: &[f64]| sound[43_200..].iter().map(|one| one * one).sum::<f64>();
        db((power(&heard.sound[0]) / power(&sound)).sqrt())
    };
    for (loudness, frequency) in [(-40.0, 250.0), (-20.0, 1_000.0), (0.0, 4_000.0)] {
        let (heard, expected) = (left(&moved, loudness), left(&cut(frequency), loudness));
        assert!(
            (heard - expected).abs() < 0.1,
            "{loudness} dB: {heard} instead of {expected}"
        );
    }
}

/// At the end of each control step it is where the envelope of an instrument is, for notes that start
/// and end at any sample.
#[test]
fn an_envelope_goes_as_that_of_an_instrument() {
    for hz in RATES {
        let rig = Rig::<f64>::new::<Envelope>(hz, Layout::mono())
            .with(envelope::ATTACK, Time::Seconds(0.013))
            .with(envelope::DECAY, Time::Seconds(0.05))
            .with(envelope::SUSTAIN, Ratio(0.3))
            .with(envelope::RELEASE, Time::Seconds(0.03));
        let samples = rig.step();
        let at = |thousandth: usize| thousandth * usize::try_from(hz).expect("small") / 1_000;
        // It ends in the decay, starts again on the way down, and then lasts.
        let events = [
            (at(10) + 5, start(1)),
            (at(31) + 1, end(1)),
            (at(40), start(2)),
            (at(140) + 3, end(2)),
        ];
        let steps = at(250) / samples;
        let values = values(rig.play(events), steps);

        let times = tools::EnvelopeTimes {
            attack: 0.013,
            decay: 0.05,
            release: 0.03,
        };
        let (rates, sustain) = (times.rates(rate(hz)), Line::new(0.3, 0.3, step()));
        let mut envelope = tools::Envelope::default();
        for sample in 0..steps * samples {
            for (_, event) in events.iter().filter(|(at, _)| *at == sample) {
                if matches!(event, NoteAction::Start { .. }) {
                    envelope.start();
                } else {
                    envelope.release();
                }
            }
            envelope.process(&rates, sustain, 0, &mut [0.0_f64]);
            if (sample + 1) % samples == 0 {
                let (value, expected) = (values[sample / samples], envelope.level());
                // A part of the tool ends at a whole sample, and that of the node when it is over.
                let away = (value - expected).abs();
                assert!(away < 0.01, "{hz} Hz, {sample}: {value}, not {expected}");
            }
        }
        assert_eq!(values.last(), Some(&0.0));
    }
}

/// Ten control steps are 1/150 of a second.
#[test]
fn an_envelope_waits_holds_and_starts_again() {
    let part = Time::Seconds(1.0 / 150.0);
    let rig = || {
        Rig::<f64>::new::<Envelope>(48_000, Layout::mono())
            .with(envelope::ATTACK, Time::Seconds(0.001))
            .with(envelope::DECAY, part)
            .with(envelope::RELEASE, part)
    };
    let waiting = || rig().with(envelope::DELAY, part).with(envelope::HOLD, part);
    let at = |step: usize| step * 32;
    let long = values(waiting().play([(at(5), start(1)), (at(50), end(1))]), 70);
    assert!(long[..14].iter().all(|value| *value == 0.0), "{long:?}");
    assert!(
        long[15..24].iter().all(|value| (value - 1.0).abs() < 1e-12),
        "{long:?}"
    );
    assert!(long[25] < 0.95 && (long[40] - 0.5).abs() < 1e-9, "{long:?}");
    assert!(long[55] < 0.05 && long[60] == 0.0, "{long:?}");
    // A note that ends before that starts nothing.
    let short = values(waiting().play([(at(5), start(1)), (at(12), end(1))]), 40);
    assert!(short.iter().all(|value| *value == 0.0), "{short:?}");

    // Nor while another one is held, and one that takes the place of the same note ends nothing.
    let events = [
        (at(5), start(1)),
        (at(40), start(2)),
        (at(45), end(2)),
        (at(60), start(1)),
    ];
    let both = values(waiting().play(events), 80);
    assert!((both[35] - 0.5).abs() < 1e-12, "{both:?}");
    assert!(
        both[35..69].iter().all(|value| (value - 0.5).abs() < 1e-12),
        "{both:?}"
    );
    assert!(both[71] > 0.99, "{both:?}");

    // A delay belongs to the latest note, whatever ends before it is over.
    let events = [(at(5), start(1)), (at(40), start(2)), (at(45), end(1))];
    let latest = values(waiting().play(events), 55);
    assert!(latest[48] < 0.51 && latest[51] > 0.99, "{latest:?}");

    // Another note starts it again, and it lasts until both have ended.
    let two = [
        (at(5), start(1)),
        (at(30), start(2)),
        (at(50), end(1)),
        (at(60), end(2)),
    ];
    let two = values(rig().play(two), 80);
    assert!(two[29] < 0.51 && two[30] > 0.7, "{two:?}");
    assert!(
        two[45..60].iter().all(|value| (value - 0.5).abs() < 1e-12),
        "{two:?}"
    );
    assert!(two[65] < 0.05 && two[75] == 0.0, "{two:?}");
}

/// A sine at half of full scale has -6 dB, in one channel as in all, and the times are those of the
/// clock.
#[test]
fn a_follower_has_right_levels_and_times() {
    for hz in RATES {
        for detector in Detector::ALL {
            let rig = Rig::<f64>::new::<Follower>(hz, Layout::stereo())
                .set(follower::DETECTOR, *detector)
                .with(follower::ATTACK, Seconds(0.05))
                .with(follower::RELEASE, Seconds(0.1));
            let step = rig.step();
            let second = usize::try_from(hz).expect("a small number");
            let sine = |place| {
                if place < second {
                    0.5 * math::sin(TAU * 1_000.0 * number(place) / f64::from(hz))
                } else {
                    0.0
                }
            };
            let right: Vec<_> = (0..2 * second).map(sine).collect();
            let heard = rig.run(&[&[vec![0.0; 2 * second], right]]);
            let after = |seconds: f64| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "few"
                )]
                let step = (seconds * f64::from(hz)) as usize / step;
                heard.cv[0][step]
            };
            let what = format!("{detector:?} at {hz} Hz");
            // The mean of the last milliseconds comes on top of the attack, and peaks are only found
            // once in half of a cycle.
            let (level, risen) = (after(0.99), after(0.05));
            assert!((level + 6.02).abs() < 0.3, "{what}: {level}");
            let expected = -6.02 + db(1.0 - math::exp(-1.0));
            assert!((risen - expected).abs() < 1.0, "{what}: {risen}");
            let fallen = after(1.5) - after(1.6);
            assert!((fallen - 8.69).abs() < 0.2, "{what}: {fallen}");
        }
    }
    let silent = Rig::<f64>::new::<Follower>(48_000, Layout::mono());
    let heard = silent.run(&[&[vec![0.0; 3_200]]]);
    assert!(heard.cv[0].iter().all(|level| *level == f64::NEG_INFINITY));
}

/// What can be converted without a scale.
const PAIRS: [(Unit, Unit); 6] = [
    (Unit::Hertz, Unit::Semitones),
    (Unit::Semitones, Unit::Hertz),
    (Unit::Decibels, Unit::Ratio),
    (Unit::Ratio, Unit::Decibels),
    (Unit::Seconds, Unit::QuarterNotes),
    (Unit::QuarterNotes, Unit::Seconds),
];

/// What comes out for a value that stands still.
fn converted(from: Unit, to: Unit, value: f64) -> Rig<f64> {
    Rig::new::<ConvertCv>(48_000, Layout::mono())
        .set(convert::FROM, from)
        .set(convert::TO, to)
        .give(convert::IN, value)
}

#[test]
fn cv_gets_into_other_units() {
    let last = |rig| *values(rig, 4).last().expect("a value");
    // The tempo is 120 if nobody says anything else.
    for (from, to, value, expected) in [
        (Unit::Hertz, Unit::Semitones, 880.0, 12.0),
        (Unit::Semitones, Unit::Hertz, -12.0, 220.0),
        (Unit::Decibels, Unit::Ratio, f64::NEG_INFINITY, 0.0),
        (Unit::Decibels, Unit::Ratio, 20.0, 10.0),
        (Unit::Ratio, Unit::Decibels, 0.1, -20.0),
        (Unit::Ratio, Unit::Decibels, 0.0, f64::NEG_INFINITY),
        (Unit::Seconds, Unit::QuarterNotes, 1.5, 3.0),
        (Unit::QuarterNotes, Unit::Seconds, 3.0, 1.5),
    ] {
        let value = last(converted(from, to, value));
        let is_right = value.total_cmp(&expected).is_eq() || (value - expected).abs() < 1e-9;
        assert!(is_right, "{from} to {to}: {value} instead of {expected}");
    }
    let faster = converted(Unit::Seconds, Unit::QuarterNotes, 1.5).steps(4);
    let faster = faster.run_with(&[], |step, time, control| {
        if step == 0 {
            control
                .send_transport(music(48_000, time, 0))
                .expect("room");
        }
    });
    assert_eq!(faster.cv[0].last(), Some(&6.0));
    let scaled = converted(Unit::Plain, Unit::Hertz, -0.5)
        .with(convert::scale::<Hertz>(), Hertz(200.0))
        .with(convert::offset::<Hertz>(), Hertz(500.0));
    assert_eq!(last(scaled), 400.0);
    for (value, scale, offset, expected) in [
        (-30.0, 0.025, 1.0, 0.25),
        // Silence is a very low level here, and not nothing.
        (f64::NEG_INFINITY, 0.025, 1.0, -6.5),
        (f64::NEG_INFINITY, 0.0, 0.5, 0.5),
    ] {
        let level = converted(Unit::Decibels, Unit::Plain, value)
            .with(convert::scale::<Plain>(), Plain(scale))
            .with(convert::offset::<Plain>(), Plain(offset));
        let level = last(level);
        assert!((level - expected).abs() < 1e-9, "{value} dB: {level}");
    }
    let tuned =
        converted(Unit::Hertz, Unit::Semitones, 432.0).with(convert::REFERENCE, Hertz(432.0));
    assert_eq!(last(tuned), 0.0);
    let tuned = converted(Unit::Semitones, Unit::Hertz, -12.0);
    assert_eq!(last(tuned.with(convert::REFERENCE, Hertz(432.0))), 216.0);

    let settings = Values::new()
        .with(convert::FROM, Unit::Hertz)
        .with(convert::TO, Unit::Seconds);
    let refusal = ConvertCv
        .read(&settings)
        .expect_err("a refusal")
        .to_string();
    assert!(
        refusal.contains("no way from hertz to seconds"),
        "{refusal}"
    );
}

/// The rig looks whether all that comes out are numbers.
#[test]
fn the_largest_values_leave_numbers() {
    let [_, (session, layout), ..] = sessions();
    let most = f64::from(f32::MAX);
    let extremes = [most, -most, f64::from(f32::MIN_POSITIVE), 0.0];
    let scaled = Unit::ALL.iter();
    let scaled = scaled.flat_map(|unit| [(Unit::Plain, *unit), (*unit, Unit::Plain)]);
    for (from, to) in PAIRS.into_iter().chain(scaled) {
        let silence = (from == Unit::Decibels).then_some(f64::NEG_INFINITY);
        for value in extremes.into_iter().chain(silence) {
            let rig = Rig::<f32>::in_session::<ConvertCv>(session.clone(), layout.clone())
                .set(convert::FROM, from)
                .set(convert::TO, to);
            let rig = rig.give(convert::IN, value).steps(4);
            rig.run(&[]);
            // With a scale and an offset from their whole range.
            rig.moved().run(&[]);
        }
    }
    for value in extremes {
        let rig = Rig::<f32>::in_session::<MixCv>(session.clone(), layout.clone());
        let rig = rig.give(mix::IN.at(0), value).give(mix::IN.at(1), value);
        let sum = rig.steps(4).run(&[]).cv[0][3];
        assert_eq!(sum, math::clamp(2.0 * value, -most, most));
    }
    // Silence wins over any level, also where the sum of the others has no number.
    let rig = Rig::<f64>::in_session::<MixCv>(session.clone(), layout.clone())
        .set(mix::UNIT, Unit::Decibels)
        .give(mix::IN.at(0), f64::MAX)
        .give(mix::IN.at(1), f64::MAX)
        .give(mix::IN.at(2), f64::NEG_INFINITY);
    assert_eq!(rig.steps(4).run(&[]).cv[0][3], f64::NEG_INFINITY);
    for value in extremes {
        let rig = Rig::<f32>::in_session::<CvToAudio>(session.clone(), layout.clone());
        rig.give(cv_to_audio::IN, value).steps(4).run(&[]);
    }
    for detector in Detector::ALL {
        let rig = Rig::<f32>::in_session::<Follower>(session.clone(), layout.clone());
        let loud = vec![vec![f32::MAX; 640]; layout.channels().len()];
        rig.set(follower::DETECTOR, *detector).run(&[&loud]);
    }
}

#[test]
fn constants_mixes_and_sound_keep_their_values() {
    let hz = 48_000;
    let last = |rig| *values(rig, 4).last().expect("a value");
    let constant = Rig::new::<Constant>(hz, Layout::mono())
        .set(constant::UNIT, Unit::Semitones)
        .with(constant::value::<Semitones>(), Semitones(7.0));
    assert_eq!(last(constant), 7.0);
    for unit in Unit::ALL {
        let first = Rig::new::<Constant>(hz, Layout::mono()).set(constant::UNIT, *unit);
        let expected = if *unit == Unit::Hertz { 440.0 } else { 0.0 };
        assert_eq!(last(first), expected, "{unit}");
    }
    let mix = || Rig::new::<MixCv>(hz, Layout::mono()).set(mix::UNIT, Unit::Decibels);
    assert_eq!(last(mix()).to_bits(), 0.0_f64.to_bits());
    let two = |second| mix().give(mix::IN, -3.0).give(mix::IN.at(1), second);
    assert_eq!(last(two(-4.5)), -7.5);
    assert_eq!(last(two(f64::NEG_INFINITY)), f64::NEG_INFINITY);

    // The last sample of each control step.
    let sound = noise::<f64>(3_200);
    let rig = Rig::new::<AudioToCv>(hz, Layout::mono());
    let heard = rig.run(&[std::slice::from_ref(&sound)]);
    let expected: Vec<_> = sound.iter().skip(31).step_by(32).copied().collect();
    assert_eq!(heard.cv[0], expected);
    let still = Rig::<f64>::new::<CvToAudio>(hz, Layout::mono()).give(cv_to_audio::IN, -0.25);
    let heard = still.steps(4).run(&[]);
    assert!(heard.sound[0].iter().all(|one| (one + 0.25).abs() < 1e-12));
}
