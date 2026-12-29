//! The resonators: which pitches ring, for how long and how loud, whatever comes in.

use std::f64::consts::TAU;

use tonemill_core::control::ControlSide;
use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::unit::{Ratio, Seconds};
use tonemill_core::{Flicks, Layout, NoteAction, NoteChange, Pitch, math};
use tonemill_nodes::resonators::{self, Resonators};

use crate::every_instrument::{change, end, start};
use crate::measure::{pad, tick};
use crate::rig::{NODE, Rig};
use crate::support::{db, noise, number};

const HZ: u32 = 48_000;

fn mono(hz: u32) -> Rig<f64> {
    Rig::new::<Resonators>(hz, Layout::mono())
}

/// Without octaves and fifths.
fn plain(hz: u32) -> Rig<f64> {
    mono(hz)
        .with(resonators::OCTAVES, Ratio(0.0))
        .with(resonators::FIFTH, Ratio(0.0))
}

fn run(rig: &Rig<f64>, sound: Vec<f64>) -> Vec<f64> {
    rig.run(&[&[sound]]).sound.remove(0)
}

fn held(pitches: &[f64]) -> Vec<(usize, NoteAction)> {
    let notes = pitches.iter().zip(1..);
    notes
        .map(|(pitch, id)| (0, start(id, *pitch, 1.0)))
        .collect()
}

fn hertz(pitch: f64) -> f64 {
    Pitch::new(pitch).expect("in range").hertz()
}

fn loudness(sound: &[f64]) -> f64 {
    db((sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len())).sqrt())
}

fn tone(hz: u32, hertz: f64, samples: usize) -> Vec<f64> {
    let turn = TAU * hertz / f64::from(hz);
    (0..samples)
        .map(|place| math::sin(turn * number(place)))
        .collect()
}

/// A tone in a part of a sound, across and up: its length is the level, and its angle the phase.
fn point(sound: &[f64], hz: u32, hertz: f64) -> [f64; 2] {
    let turn = TAU * hertz / f64::from(hz);
    let [mut across, mut up, mut all] = [0.0; 3];
    for (place, sample) in sound.iter().enumerate() {
        let window = 1.0 - math::cos(TAU * (number(place) + 0.5) / number(sound.len()));
        across += window * sample * math::cos(turn * number(place));
        up -= window * sample * math::sin(turn * number(place));
        all += window;
    }
    [across, up].map(|part| 2.0 * part / all)
}

/// The level of a tone in decibels.
fn partial(sound: &[f64], hz: u32, hertz: f64) -> f64 {
    let [across, up] = point(sound, hz, hertz);
    db((across * across + up * up).sqrt())
}

/// How a tone falls in decibels each second, and by how many cents it is out of tune, from its first
/// second to its third one.
fn falls(sound: &[f64], hz: u32, hertz: f64) -> (f64, f64) {
    let second = hz as usize;
    let parts = [0, 2 * second].map(|from| &sound[from..from + second]);
    let [first, third] = parts.map(|part| partial(part, hz, hertz));

    // The angle between both, but for the turns of a tone that is in tune.
    let [first_point, third_point] = parts.map(|part| point(part, hz, hertz));
    let angle = TAU * 2.0 * hertz;
    let wanted = [
        first_point[0] * math::cos(angle) - first_point[1] * math::sin(angle),
        first_point[0] * math::sin(angle) + first_point[1] * math::cos(angle),
    ];
    let along = wanted[0] * third_point[0] + wanted[1] * third_point[1];
    let beside = wanted[0] * third_point[1] - wanted[1] * third_point[0];
    assert!(along > 0.0, "far out of tune");
    let off = beside / along / (TAU * 2.0);
    (
        (first - third) / 2.0,
        1_200.0 * math::log2((hertz + off) / hertz),
    )
}

/// Heard from the third second on, as the gain of a note comes to rest only while it falls.
#[test]
fn notes_are_in_tune_and_ring_as_long_as_asked_at_every_rate() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        for pitch in [33.0, 60.3, 96.0] {
            let rig = plain(hz).with(resonators::DECAY, Seconds(6.0));
            let mut sound = noise(hz as usize / 4);
            sound.resize(6 * hz as usize, 0.0);
            let heard = run(&rig.play(held(&[pitch])), sound);
            let (falls, cents) = falls(&heard[3 * hz as usize..], hz, hertz(pitch));
            assert!(
                (falls - 10.0).abs() < 0.02,
                "{pitch} at {hz} Hz: {falls} dB a second"
            );
            assert!(cents.abs() < 0.001, "{pitch} at {hz} Hz: {cents} cents");
        }
    }
}

/// A note that has ended hears nothing more, and rings out faster than one that is held.
#[test]
fn an_ended_note_falls_by_its_release() {
    let half = HZ as usize / 2;
    let rig = |release: f64| {
        let notes = [(0, start(1, 60.0, 1.0)), (half, end(1))];
        plain(HZ)
            .with(resonators::DECAY, Seconds(20.0))
            .with(resonators::RELEASE, Seconds(release))
            .play(notes)
    };
    for (release, wanted) in [(10.0, 6.0), (60.0, 3.0)] {
        let heard = run(&rig(release), noise(4 * HZ as usize));
        let (falls, _) = falls(&heard[half + 1_000..], HZ, hertz(60.0));
        assert!(
            (falls - wanted).abs() < 0.2,
            "{release} s: {falls} dB a second"
        );
    }
}

#[test]
fn short_releases_are_as_long_as_asked() {
    let half = HZ as usize / 2;
    for release in [0.03, 0.1, 0.3] {
        let rig = plain(HZ).with(resonators::RELEASE, Seconds(release));
        let rig = rig.play([(0, start(1, 69.0, 1.0)), (half, end(1))]);
        let heard = run(&rig, noise(2 * half));
        let samples = (1..HZ as usize)
            .find(|samples| number(*samples) >= release * f64::from(HZ))
            .expect("short");
        // Parts of one cycle in 440, a fifth and four fifths of the way down.
        let level = |fifths: usize| {
            let from = half + fifths * samples / 5;
            loudness(&heard[from..from + 109])
        };
        let falls = level(1) - level(4);
        assert!(
            (falls - 36.0).abs() < 1.5,
            "{release} s: {falls} dB instead of 36"
        );
    }
}

/// The levels of all six resonances behind a single sample, in which each frequency is as strong.
#[test]
fn octaves_and_fifths_ring_along() {
    let levels = |octaves, fifth, brightness| {
        let rig = mono(HZ)
            .with(resonators::DECAY, Seconds(30.0))
            .with(resonators::OCTAVES, Ratio(octaves))
            .with(resonators::FIFTH, Ratio(fifth))
            .with(resonators::BRIGHTNESS, Ratio(brightness));
        let mut sound = vec![0.0; 2 * HZ as usize];
        sound[1_000] = 1.0;
        let heard = run(&rig.play(held(&[60.0])), sound);
        [0.0, 12.0, 24.0, 36.0, 19.0, 31.0]
            .map(|above| partial(&heard[HZ as usize..], HZ, hertz(60.0 + above)))
    };
    for (brightness, tilt) in [(0.0, -12.0), (0.5, -3.0), (1.0, 6.0)] {
        let [root, others @ ..] = levels(1.0, 0.5, brightness);
        let above = [1.0, 2.0, 3.0, 19.0 / 12.0, 31.0 / 12.0];
        let own = [0.0, 0.0, 0.0, db(0.5), db(0.5)];
        for ((level, above), own) in others.into_iter().zip(above).zip(own) {
            let wanted = own + tilt * db(2.0) / 6.0 * above;
            let found = level - root;
            assert!(
                (found - wanted).abs() < 0.2,
                "{brightness}, {above}: {found}, {wanted}"
            );
        }
    }
    let [root, others @ ..] = levels(0.0, 0.0, 1.0);
    assert!(
        others.iter().all(|level| *level < root - 60.0),
        "{others:?}"
    );
}

/// White noise comes out quieter, as little of it is near a pitch. The longer the decay the less of it
/// there is, so the bounds are wide.
#[test]
fn noise_comes_out_quieter_but_is_heard() {
    let chord = [48.0, 52.0, 55.0, 60.0, 64.0, 67.0];
    for decay in [0.1, 1.0, 5.0] {
        for pitches in [&[33.0][..], &[60.0], &[84.0], &chord] {
            let rig = mono(HZ).with(resonators::DECAY, Seconds(decay));
            let sound = noise(24 * HZ as usize);
            let before = loudness(&sound);
            let heard = run(&rig.play(held(pitches)), sound);
            let after = loudness(&heard[4 * HZ as usize..]);
            let gain = after - before;
            assert!(
                (-24.0..-10.0).contains(&gain),
                "{decay} s, {pitches:?}: {gain} dB"
            );
        }
    }
}

/// A narrow resonance would raise a tone at its pitch by more than 40 dB.
#[test]
fn a_tone_at_a_resonance_stays_in_bounds() {
    let steady = |decay: f64, pitches: &[f64], pitch: f64| {
        let rig = mono(HZ).with(resonators::DECAY, Seconds(decay));
        let sound = tone(HZ, hertz(pitch), 6 * HZ as usize);
        let heard = run(&rig.play(held(pitches)), sound);
        let peak = heard
            .iter()
            .fold(0.0, |most, one| math::max(most, one.abs()));
        let steady = loudness(&heard[5 * HZ as usize..]) - db(0.5_f64.sqrt());
        assert!(
            db(peak) < math::max(steady, 1.0) + 3.0,
            "{decay} s, {pitches:?}: {} dB, {steady}",
            db(peak)
        );
        steady
    };
    for decay in [0.1, 3.0, 30.0] {
        for pitch in [45.0, 69.0, 93.0] {
            let found = steady(decay, &[pitch], pitch);
            assert!((7.0..10.2).contains(&found), "{decay} s, {pitch}: {found}");
        }
        let triad = steady(decay, &[57.0, 61.0, 64.0], 57.0);
        assert!(triad < 10.2, "{decay} s: {triad}");
        // It is the fourth, third and second partial of the others.
        let octaves = steady(decay, &[45.0, 57.0, 69.0, 81.0], 81.0);
        assert!(octaves < 16.2, "{decay} s: {octaves}");
    }
}

/// The octave is held down to what comes in near the octave, not near the note.
#[test]
fn a_tone_at_the_octave_of_a_note_is_heard() {
    let rig = mono(HZ).play(held(&[60.0]));
    let heard = run(&rig, tone(HZ, hertz(72.0), 6 * HZ as usize));
    let level = partial(&heard[5 * HZ as usize..], HZ, hertz(72.0));
    assert!(level.abs() < 5.0, "{level} dB");
}

/// A tone at a resonance is held down by about 30 dB. What it has stored there must not come out when
/// a louder sound joins it farther away.
#[test]
fn no_other_sound_lets_a_note_swell() {
    let second = HZ as usize;
    for decay in [1.0, 3.0, 12.0] {
        let rig = plain(HZ).with(resonators::DECAY, Seconds(decay));
        let mut sound = tone(HZ, hertz(60.0), 8 * second);
        for sample in &mut sound {
            *sample *= 0.1;
        }
        let other = tone(HZ, hertz(67.3), 4 * second);
        for (sample, other) in sound[4 * second..].iter_mut().zip(other) {
            *sample += other;
        }
        let heard = run(&rig.play(held(&[60.0])), sound);
        let level = |from: usize| partial(&heard[from..from + second / 2], HZ, hertz(60.0));
        let before = level(3 * second);
        for later in 0..8 {
            let found = level(4 * second + later * second / 2) - before;
            assert!(found.abs() < 2.5, "{decay} s, {later}: {found} dB");
        }
    }
}

/// Also if another sound goes on far from its pitch.
#[test]
fn a_note_falls_by_its_decay_when_its_tone_stops() {
    let second = HZ as usize;
    for decay in [3.0, 12.0] {
        let rig = plain(HZ).with(resonators::DECAY, Seconds(decay));
        let mut sound = tone(HZ, hertz(60.0), 3 * second);
        sound.extend(tone(HZ, hertz(76.3), 2 * second));
        let heard = run(&rig.play(held(&[60.0])), sound);
        let level = |from: usize| partial(&heard[from..from + second / 2], HZ, hertz(60.0));
        let falls = level(3 * second + second / 5) - level(4 * second + second / 5);
        assert!(
            (falls - 60.0 / decay).abs() < 1.0,
            "{decay} s: {falls} dB a second"
        );
    }
}

/// The next note of a melody is near enough to count for the one before, which must give way all the same.
#[test]
fn a_note_falls_when_a_melody_steps_on() {
    let second = HZ as usize;
    let steps = [60.0, 62.0].map(|pitch| tone(HZ, hertz(pitch), 3 * second));
    let heard = run(&plain(HZ).play(held(&[60.0, 62.0])), steps.concat());
    let level = |from: usize| partial(&heard[from..from + second / 2], HZ, hertz(60.0));
    let falls = level(5 * second / 2) - level(4 * second);
    assert!(falls > 10.0, "{falls} dB");
}

/// What a tone has left behind must not hold down what comes later, also after a rest at whose end almost
/// nothing rings any more.
#[test]
fn a_tone_and_a_rest_leave_the_next_sound_alone() {
    let second = HZ as usize;
    let after = |loud: f64, rest: usize| {
        let mut sound = tone(HZ, hertz(60.0), 2 * second);
        for sample in &mut sound {
            *sample *= loud;
        }
        sound.resize(2 * second + rest * second / 10, 0.0);
        let from = sound.len();
        sound.extend(noise::<f64>(3 * second));
        let rig = plain(HZ).with(resonators::DECAY, Seconds(1.0));
        let heard = run(&rig.play(held(&[60.0])), sound);
        [0, 1].map(|later| loudness(&heard[from + later * second..][..second]))
    };
    // Without a rest, the tone rings on into the first second.
    for (rest, first) in [(0, 1), (7, 0), (20, 0), (49, 0), (50, 0), (51, 0)] {
        let (found, wanted) = (after(0.3, rest), after(0.0, rest));
        for (found, wanted) in found.iter().zip(wanted).skip(first) {
            assert!(
                (found - wanted).abs() < 1.5,
                "{rest} tenths: {found}, {wanted}"
            );
        }
    }
}

/// It beats against the resonance only until that has died away.
#[test]
fn a_tone_beside_the_pitch_is_steady_and_nearly_as_loud() {
    let second = HZ as usize;
    for decay in [3.0, 8.0, 12.0] {
        let level = |cents: f64| {
            let rig = plain(HZ).with(resonators::DECAY, Seconds(decay));
            let sound = tone(HZ, hertz(60.0 + cents / 100.0), 24 * second);
            let heard = run(&rig.play(held(&[60.0])), sound);
            let parts = heard[20 * second..].chunks(second / 20).map(loudness);
            let (least, most) = parts.fold((300.0, -300.0), |(least, most), one| {
                (math::min(least, one), math::max(most, one))
            });
            assert!(most - least < 0.5, "{decay} s, {cents}: {least} to {most}");
            most
        };
        let own = level(0.0);
        for cents in [3.0, 10.0, 20.0] {
            let found = level(cents) - own;
            assert!((-3.0..0.5).contains(&found), "{decay} s, {cents}: {found}");
        }
    }
}

#[test]
fn a_tone_keeps_its_level_when_the_decay_changes() {
    let second = HZ as usize;
    for (from, to) in [(12.0, 0.5), (0.5, 12.0)] {
        let rig = plain(HZ).with(resonators::DECAY, Seconds(from));
        let rig = rig.play(held(&[60.0]));
        let there = 4 * second / rig.step();
        let sound = [tone(HZ, hertz(60.0), 10 * second)];
        let heard = rig.run_with(&[&sound], |step, time, control| {
            if step == there {
                let sent = control.send_value(NODE, resonators::DECAY, time, Seconds(to));
                sent.expect("room");
            }
        });
        let level = |from: usize| loudness(&heard.sound[0][from * second..][..second]);
        let found = level(9) - level(2);
        assert!(found.abs() < 1.5, "{from} to {to} s: {found} dB");
    }
}

/// The more notes ring, the quieter is each. That must not depend on how long they waited for a sound.
#[test]
fn a_strike_is_as_loud_with_an_early_chord() {
    let second = HZ as usize;
    let mut sound = vec![0.0; 3 * second];
    sound[second..second + 2_000].copy_from_slice(&noise(2_000));
    let peak = |sample: usize| {
        let chord = [48.0, 52.0, 55.0, 60.0, 64.0, 67.0].iter().zip(1..);
        let chord = chord.map(|(pitch, id)| (sample, start(id, *pitch, 1.0)));
        let heard = run(&mono(HZ).play(chord), sound.clone());
        db(heard
            .iter()
            .fold(0.0, |most, one| math::max(most, one.abs())))
    };
    let [early, late] = [0, second].map(peak);
    assert!((early - late).abs() < 0.5, "{early}, {late}");
}

/// Each side has resonances of its own, and both are held down alike.
#[test]
fn a_tone_on_one_side_rings_there() {
    let samples = 6 * HZ as usize;
    let sound = [vec![0.0; samples], tone(HZ, hertz(60.0), samples)];
    let rig = Rig::new::<Resonators>(HZ, Layout::stereo())
        .with(resonators::OCTAVES, Ratio(0.0))
        .with(resonators::FIFTH, Ratio(0.0))
        .with(resonators::WIDTH, Ratio(0.0));
    let heard = rig.play(held(&[60.0])).run(&[&sound]).sound;
    assert!(heard[0].iter().all(|one| *one == 0.0));
    let level = partial(&heard[1][5 * HZ as usize..], HZ, hertz(60.0));
    assert!((level - 10.0).abs() < 0.5, "{level} dB");
}

/// A note at half the velocity is half as loud, and one that is hardly heard leaves the others alone.
#[test]
fn the_velocity_sets_the_level() {
    let level = |notes: &[(f64, f64)], pitch: f64| {
        let notes = notes.iter().zip(1..);
        let notes = notes.map(|((pitch, velocity), id)| (0, start(id, *pitch, *velocity)));
        let heard = run(&plain(HZ).play(notes), noise(6 * HZ as usize));
        partial(&heard[4 * HZ as usize..], HZ, hertz(pitch))
    };
    let alone = level(&[(60.0, 1.0)], 60.0);
    let half = level(&[(60.0, 0.5)], 60.0);
    assert!((alone - half - db(2.0)).abs() < 0.01, "{alone}, {half}");
    let silent = level(&[(60.0, 1.0), (64.0, 0.0), (67.0, 0.01)], 60.0);
    assert!((alone - silent).abs() < 0.1, "{alone}, {silent}");
}

/// At 8 kHz, the octave of this note would come back at 2,726 Hz.
#[test]
fn nothing_folds_back() {
    let heard = run(&mono(8_000).play(held(&[100.0])), noise(32_000));
    let [own, back] =
        [hertz(100.0), 8_000.0 - hertz(112.0)].map(|hertz| partial(&heard[16_000..], 8_000, hertz));
    assert!(back < own - 40.0, "{back}, {own}");
}

/// If the gain that holds a tone down trembled with it, others would be heard that were not there.
#[test]
fn a_steady_tone_stays_pure() {
    let rig = plain(HZ)
        .with(resonators::DECAY, Seconds(0.3))
        .play(held(&[45.0]));
    let heard = run(&rig, tone(HZ, 110.0, 4 * HZ as usize));
    let level = |hertz| partial(&heard[2 * HZ as usize..], HZ, hertz);
    let own = level(110.0);
    for hertz in [220.0, 330.0, 440.0, 550.0] {
        let found = level(hertz) - own;
        assert!(found < -80.0, "{hertz} Hz: {found} dB");
    }
}

#[test]
fn a_note_follows_its_bends() {
    let bend = change(1, NoteChange::Pitch(Pitch::new(62.0).expect("in range")));
    let notes = [(0, start(1, 60.0, 1.0)), (20_000, bend)];
    let rig = plain(HZ).with(resonators::DECAY, Seconds(30.0)).play(notes);
    let mut sound = noise(10_000);
    sound.resize(4 * HZ as usize, 0.0);
    let heard = run(&rig, sound);
    let (_, cents) = falls(&heard[24_000..], HZ, hertz(62.0));
    assert!(cents.abs() < 0.001, "{cents} cents");
}

#[test]
fn width_spreads_the_resonances_and_mono_stays() {
    let run = |layout: Layout, width: f64| {
        let sound = vec![noise::<f64>(4 * HZ as usize); layout.channels().len()];
        let rig = Rig::new::<Resonators>(HZ, layout)
            .with(resonators::WIDTH, Ratio(width))
            .play(held(&[48.0, 55.0, 64.0]));
        rig.run(&[&sound]).sound
    };
    assert_eq!(run(Layout::mono(), 0.0), run(Layout::mono(), 1.0));

    let narrow = run(Layout::stereo(), 0.0);
    let mut sides = narrow[0].iter().zip(&narrow[1]);
    assert!(sides.all(|(left, right)| (left - right).abs() < 1e-12));
    let wide = run(Layout::stereo(), 1.0);
    let apart = |pitch: f64| {
        let [left, right] =
            [0, 1].map(|side: usize| partial(&wide[side][2 * HZ as usize..], HZ, hertz(pitch)));
        left - right
    };
    let sides = [48.0, 60.0, 72.0, 55.0, 64.0].map(apart);
    let is_spread = sides.iter().any(|side| *side > 4.0) && sides.iter().any(|side| *side < -4.0);
    assert!(is_spread, "{sides:?}");
    // All in all, no side gets much louder.
    let [left, right] = [0, 1].map(|side: usize| loudness(&wide[side]) - loudness(&narrow[side]));
    assert!(left.abs() < 3.0 && right.abs() < 3.0, "{left}, {right}");
}

/// A tone at a resonance rings louder than it came in, so this is quieter than the [`pad`] by as much.
fn quiet_pad(samples: usize) -> Vec<f64> {
    pad(HZ, samples).into_iter().map(|one| 0.3 * one).collect()
}

/// Notes that ring out of the [`quiet_pad`] for 0.8 seconds. Neither has anything above 4 kHz, so a [`tick`] is
/// heard if a level or a pitch leaps.
fn soft() -> Rig<f64> {
    Rig::new::<Resonators>(HZ, Layout::stereo())
        .with(resonators::DECAY, Seconds(1.0))
        .steps(1_200)
}

/// What ticks while `send` is called before each control step.
fn ticks(rig: &Rig<f64>, send: impl FnMut(usize, Flicks, &mut ControlSide<f64>)) -> f64 {
    let sound = vec![quiet_pad(1_200 * rig.step()); 2];
    let heard = rig.run_with(&[&sound], send);
    let ticks = heard.sound.iter().map(|channel| tick(channel, HZ, 3_000));
    ticks.fold(-300.0, math::max)
}

#[test]
fn no_note_ticks_at_its_start_or_end() {
    let low = (0, start(1, 45.0, 1.0));
    let then = |action| vec![low, (10_005, action)];
    let one = || soft().set(resonators::VOICES, 1);
    let bend = change(1, NoteChange::Pitch(Pitch::new(57.0).expect("in range")));
    // Six loud notes give way at one sample, and fade in all places that there are for it. Then six more
    // need them.
    let six = |sample, first: u64| (0..6).map(move |note| (sample, start(first + note, 45.0, 1.0)));
    let flood = six(0, 1).chain(six(10_000, 7)).chain(six(10_010, 13));
    let short = soft().with(resonators::RELEASE, Seconds(0.2));
    for (what, rig, notes) in [
        ("another note", soft(), then(start(2, 52.0, 1.0))),
        ("an end", short, then(end(1))),
        ("a bend", soft(), then(bend)),
        // The next note is silent, so that only the end of the first one is heard.
        ("giving way", one(), then(start(2, 45.0, 0.0))),
        (
            "a flood",
            soft().set(resonators::VOICES, 6),
            flood.collect(),
        ),
    ] {
        let found = ticks(&rig.play(notes), |_, _, _| {});
        // Six notes in step are that much louder than one.
        let most = if what == "a flood" { -50.0 } else { -60.0 };
        assert!(found < most, "{what}: {found}");
    }
}

/// A tone at the pitch stops while another one goes on, so that the gain moves.
#[test]
fn nothing_ticks_when_a_tone_ends() {
    for decay in [0.3, 3.0, 12.0] {
        let rig = soft().with(resonators::DECAY, Seconds(decay));
        let rig = rig.play(held(&[45.0]));
        let mut sound = quiet_pad(1_200 * rig.step());
        let samples = sound.len() / 2;
        for (place, sample) in tone(HZ, hertz(45.0), samples).into_iter().enumerate() {
            let left = number(samples - place) / 2_000.0;
            sound[place] += 0.2 * sample * math::min(left * left, 1.0);
        }
        let heard = rig.run(&[&[sound.clone(), sound]]).sound;
        let found = tick(&heard[0], HZ, samples - 4_000);
        assert!(found < -60.0, "{decay} s: {found}");
    }
}

#[test]
fn no_parameter_ticks_when_it_leaps() {
    /// From one end to the other, now and then.
    fn leap<Q: ParameterType + Copy>(key: Key<Q>, ends: [Q; 2], notes: &[(usize, NoteAction)]) {
        let rig = soft().play(notes.to_vec());
        let found = ticks(&rig, |step, time, control| {
            if step > 100 && step % 50 == 0 {
                let value = ends[step / 50 % 2];
                control.send_value(NODE, key, time, value).expect("room");
            }
        });
        assert!(found < -60.0, "{key:?}: {found}");
    }
    let held = [(0, start(1, 45.0, 1.0))];
    for key in [
        resonators::OCTAVES,
        resonators::FIFTH,
        resonators::BRIGHTNESS,
        resonators::WIDTH,
        resonators::MIX,
    ] {
        leap(key, [Ratio(0.0), Ratio(1.0)], &held);
    }
    leap(resonators::DECAY, [Seconds(0.1), Seconds(60.0)], &held);
    let ended = [(0, start(1, 45.0, 1.0)), (4_000, end(1))];
    leap(resonators::RELEASE, [Seconds(0.2), Seconds(60.0)], &ended);
}

/// The channel for low effects plays no notes, and passes only with the original.
#[test]
fn a_channel_for_low_effects_does_not_ring() {
    let layout = Layout::surround_5_1();
    let sound = vec![noise::<f64>(20_000); layout.channels().len()];
    let rig = Rig::new::<Resonators>(HZ, layout.clone()).play(held(&[60.0]));
    let heard = rig.run(&[&sound]).sound;
    for (channel, heard) in layout.channels().iter().zip(heard) {
        let is_silent = heard.iter().all(|one| *one == 0.0);
        assert_eq!(is_silent, channel.is_for_low_effects(), "{channel:?}");
    }
}

/// Also if there is nothing else, so that nothing rings.
#[test]
fn the_mix_does_not_leap_in_a_channel_for_low_effects() {
    let layout = Layout::surround_5_1();
    let channels = layout.channels().iter();
    let sound: Vec<_> = channels
        .map(|channel| {
            if channel.is_for_low_effects() {
                tone(HZ, 50.0, 200 * 32)
            } else {
                vec![0.0; 200 * 32]
            }
        })
        .collect();
    let rig = Rig::new::<Resonators>(HZ, layout).with(resonators::MIX, Ratio(0.0));
    let heard = rig.run_with(&[&sound], |step, time, control| {
        if step == 100 {
            let sent = control.send_value(NODE, resonators::MIX, time, Ratio(1.0));
            sent.expect("room");
        }
    });
    for channel in &heard.sound {
        let steps = channel.windows(2).map(|pair| (pair[1] - pair[0]).abs());
        assert!(steps.fold(0.0, math::max) < 0.02);
    }
}
