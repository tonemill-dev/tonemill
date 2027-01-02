//! The struck instrument: its materials against what tells real ones apart, and each parameter.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use tonemill_core::control::ControlSide;
use tonemill_core::data::{Data, DataId};
use tonemill_core::node::Session;
use tonemill_core::parameter::Choice;
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Hertz, Plain, Ratio, Seconds, Semitones};
use tonemill_core::{ControlStep, Flicks, Layout, NoteAction, NoteChange, NoteId, Pitch, math};
use tonemill_nodes::struck::{self, Material, OwnPartial, PartialTuning, Struck};
use tonemill_nodes::tools::{Band, Filter, FilterKind, MovingBand};

use crate::every_instrument::{amount, at, change, chords, end, start};
use crate::measure::{lines, tick};
use crate::rig::{NODE, Rig};
use crate::support::{db, number, product, rate, turn};

const HZ: u32 = 48_000;

/// The materials that sound without partials of an application.
fn materials() -> impl Iterator<Item = Material> {
    let all = Material::ALL.iter().copied();
    all.filter(|material| *material != Material::Own)
}

/// Without the noise of the strike, so that only partials are heard.
fn rig(material: Material) -> Rig<f64> {
    Rig::new::<Struck>(HZ, Layout::stereo())
        .with(struck::MATERIAL, material)
        .with(struck::NOISE, Decibels(f64::NEG_INFINITY))
}

fn tone(ratio: f64, level: f64, seconds: f64) -> OwnPartial {
    OwnPartial {
        ratio,
        level,
        seconds,
    }
}

/// With partials of its own that build up in these times, and without the noise.
fn building_up(partials: &[OwnPartial], rises: &[f64]) -> Rig<f64> {
    let [tones, times] = [1, 2].map(DataId::new);
    rig(Material::Own)
        .data(tones, OwnPartial::data(partials))
        .data(times, Data::Numbers(rises.into()))
        .set(struck::PARTIALS, tones)
        .set(struck::RISES, times)
}

/// With partials that are given one by one, and without the noise.
fn one_by_one(partials: &[OwnPartial]) -> Rig<f64> {
    given(rig(Material::Own), partials)
}

fn given(rig: Rig<f64>, partials: &[OwnPartial]) -> Rig<f64> {
    partials.iter().zip(0..).fold(rig, |rig, (partial, place)| {
        let level = Decibels(math::gain_to_db(partial.level));
        rig.with(struck::PARTIAL_PITCH.at(place), Plain(partial.ratio))
            .with(struck::PARTIAL_LEVEL.at(place), level)
            .with(struck::PARTIAL_DECAY.at(place), Seconds(partial.seconds))
    })
}

/// Both sides when these things happen, each at the first sample of a control step.
pub(crate) fn sides(rig: Rig<f64>, seconds: f64, events: &[(usize, NoteAction)]) -> [Vec<f64>; 2] {
    let mut steps = 0;
    while number(steps * rig.step()) < seconds * f64::from(rig.hz()) {
        steps += 1;
    }
    let rate = rate(rig.hz());
    let rig = rig.steps(steps);
    let heard = rig.run_with(&[], |step, time, control| {
        for (_, action) in events.iter().filter(|(at, _)| *at == step) {
            control
                .send_note(NODE, at(time, 0, rate), *action)
                .expect("room");
        }
    });
    heard.sound.try_into().expect("two channels")
}

/// What is heard in mono.
pub(crate) fn play(rig: Rig<f64>, seconds: f64, events: &[(usize, NoteAction)]) -> Vec<f64> {
    mono(&sides(rig, seconds, events))
}

/// The middle of the two sides of a sound.
pub(crate) fn mono(sides: &[Vec<f64>]) -> Vec<f64> {
    let pairs = sides[0].iter().zip(&sides[1]);
    pairs
        .map(|(left, right)| f64::midpoint(*left, *right))
        .collect()
}

/// A note that is held.
fn ring(rig: Rig<f64>, seconds: f64, pitch: f64) -> Vec<f64> {
    play(rig, seconds, &[(0, start(1, pitch, 0.7))])
}

fn hertz(pitch: f64) -> f64 {
    Pitch::new(pitch).expect("in range").hertz()
}

/// The level of one frequency in a part of a sound, and of nothing further away than a few hertz.
pub(crate) fn level_at(sound: &[f64], hz: u32, hertz: f64) -> f64 {
    let samples = number(sound.len());
    let (mut real, mut imaginary) = (0.0, 0.0);
    // Both go on by the same angle with each sample, so a product does instead of a sine.
    let (mut window, mut wave) = (turn(0.5 * TAU / samples), turn(0.0));
    let (window_step, wave_step) = (turn(TAU / samples), turn(TAU * hertz / f64::from(hz)));
    for sample in sound {
        let weighed = sample * (1.0 - window.0);
        real += weighed * wave.0;
        imaginary += weighed * wave.1;
        window = product(window, window_step);
        wave = product(wave, wave_step);
    }
    db(2.0 * (real * real + imaginary * imaginary).sqrt() / samples)
}

/// The mean level in decibels.
pub(crate) fn mean(sound: &[f64]) -> f64 {
    let power: f64 = sound.iter().map(|one| one * one).sum();
    db((power / number(sound.len())).sqrt())
}

/// The part from a time on, in seconds, for a time.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "some seconds"
)]
pub(crate) fn part(sound: &[f64], from: f64, seconds: f64) -> &[f64] {
    let place = |seconds: f64| sound.len().min((seconds * f64::from(HZ)).ceil() as usize);
    &sound[place(from)..place(from + seconds)]
}

/// Takes away what lies on one side of a frequency.
pub(crate) fn cut(sound: &mut [f64], kind: FilterKind, hertz: f64) {
    let band = Band {
        kind,
        hertz,
        q: FRAC_1_SQRT_2,
        gain: 0.0,
    };
    let band = MovingBand::new(band, rate(HZ), ControlStep::for_rate(rate(HZ)));
    Filter::new(1).process(band.line(), 0, [sound]);
}

/// The middle of the power above 0 Hz, which is about how bright a sound is.
pub(crate) fn brightness(sound: &[f64]) -> f64 {
    let (mut power, mut sum) = (0.0, 0.0);
    // The power of the steps between samples grows with the square of the frequency.
    for pair in sound.windows(2) {
        power += pair[1] * pair[1];
        sum += (pair[1] - pair[0]) * (pair[1] - pair[0]);
    }
    (sum / power).sqrt() * f64::from(HZ) / TAU
}

/// The tone and the overtones that tell each material from the others, as multiples of the pitch:
/// they are there, and between them is nothing.
#[test]
fn every_material_has_the_partials_of_the_real_one() {
    // The partials of real ones at a pitch, and places where nothing sounds.
    let known: [(Material, f64, &[f64], &[f64]); 7] = [
        (
            Material::Vibraphone,
            57.0,
            &[1.0, 4.01, 10.55],
            &[2.0, 3.0, 5.0],
        ),
        (
            Material::Marimba,
            45.0,
            &[1.0, 4.03, 10.07],
            &[2.0, 3.0, 5.0],
        ),
        (
            Material::Glockenspiel,
            81.0,
            &[1.0, 2.72, 5.29],
            &[2.0, 3.0, 4.0],
        ),
        (
            Material::TubularBell,
            69.0,
            &[1.21, 2.0, 2.988, 4.173],
            &[1.0, 1.5, 2.5],
        ),
        (
            Material::ChurchBell,
            60.0,
            &[0.5, 1.0, 1.195, 2.0, 3.0, 4.15],
            &[0.75, 1.75, 3.5],
        ),
        (
            Material::SmallBell,
            88.0,
            &[1.0, 2.0, 3.0],
            &[0.5, 1.4, 2.5],
        ),
        (
            Material::PluckedString,
            45.0,
            &[1.0, 2.0, 3.0, 4.002],
            &[0.5, 1.5, 2.5],
        ),
    ];
    for (material, pitch, partials, gaps) in known {
        let sound = ring(rig(material).with(struck::HARDNESS, Ratio(0.8)), 0.4, pitch);
        let level = |ratio: f64| level_at(part(&sound, 0.01, 0.3), HZ, ratio * hertz(pitch));
        let quietest = partials.iter().map(|one| level(*one)).fold(0.0, math::min);
        let loudest = gaps.iter().map(|one| level(*one)).fold(-300.0, math::max);
        assert!(quietest > -65.0, "{material:?}: {quietest}");
        assert!(
            loudest < quietest - 15.0,
            "{material:?}: {loudest}, {quietest}"
        );
    }
}

/// The overtones of small bars lie closer together, as they are thicker.
#[test]
fn overtones_follow_the_size_of_a_bar() {
    let overtone = |pitch: f64, ratio: f64| {
        let sound = ring(rig(Material::Marimba), 0.2, pitch);
        level_at(part(&sound, 0.0, 0.1), HZ, ratio * hertz(pitch))
    };
    assert!(overtone(45.0, 4.03) > overtone(45.0, 3.32) + 10.0);
    assert!(overtone(81.0, 3.32) > overtone(81.0, 4.03) + 10.0);
}

/// A stiff string has overtones that are a little too high.
#[test]
fn stiff_strings_stretch_their_overtones() {
    let rig = rig(Material::PluckedString).with(struck::HARDNESS, Ratio(1.0));
    let sound = ring(rig, 0.6, 60.0);
    let level = |ratio: f64| level_at(part(&sound, 0.0, 0.5), HZ, ratio * hertz(60.0));
    assert!(level(10.03) > level(10.0) + 10.0);
    assert!(level(10.03) > level(10.4) + 10.0);
}

/// An instrument sounds the same in every session.
#[test]
fn a_note_is_the_same_at_every_rate() {
    for material in materials() {
        for pitch in [40.0, 76.0, 105.0] {
            let levels = |hz: u32| {
                let rig = Rig::<f64>::new::<Struck>(hz, Layout::stereo());
                let rig = rig.with(struck::NOISE, Decibels(f64::NEG_INFINITY));
                let sound = ring(rig.with(struck::MATERIAL, material), 0.25, pitch);
                let sounds = [0.0, 0.1].map(|from| {
                    let place = |seconds: f64| number(sound.len()) * seconds / 0.25;
                    let part = |one: &(usize, &f64)| {
                        let at = number(one.0);
                        (place(from)..place(from + 0.1)).contains(&at)
                    };
                    let part = sound.iter().enumerate().filter(part);
                    let part: Vec<_> = part.map(|(_, sample)| *sample).collect();
                    [mean(&part), level_at(&part, hz, hertz(pitch))]
                });
                sounds.concat()
            };
            let known = levels(48_000);
            for hz in [44_100, 96_000, 192_000] {
                for (level, known) in levels(hz).into_iter().zip(&known) {
                    let same = (level - known).abs() < 0.2 || math::max(level, *known) < -70.0;
                    assert!(same, "{material:?}, {pitch} at {hz}: {level}, {known}");
                }
            }
        }
    }
}

/// A loud strike on a bar of steel is much brighter than a soft one. What strikes it is heard just as
/// well.
#[test]
fn a_glockenspiel_shows_how_it_is_struck() {
    for pitch in [84.0, 96.0] {
        let bright = |hardness: f64, velocity: f64| {
            let rig = rig(Material::Glockenspiel).with(struck::HARDNESS, Ratio(hardness));
            brightness(&play(rig, 0.1, &[(0, start(1, pitch, velocity))]))
        };
        let faster = bright(0.5, 0.95) / bright(0.5, 0.35);
        let harder = bright(0.9, 0.65) / bright(0.5, 0.65);
        let softer = bright(0.5, 0.65) / bright(0.1, 0.65);
        assert!((1.4..4.0).contains(&faster), "{pitch}: {faster}");
        assert!(harder > 1.2, "{pitch}: {harder}");
        assert!(softer > 1.5, "{pitch}: {softer}");
    }
}

#[test]
fn harder_and_faster_strikes_are_brighter() {
    for material in materials() {
        let sound = |hardness: f64, velocity: f64| {
            let rig = rig(material).with(struck::HARDNESS, Ratio(hardness));
            let sound = play(rig, 0.1, &[(0, start(1, 57.0, velocity))]);
            (brightness(&sound), mean(&sound))
        };
        let [soft, usual, hard] = [0.0, 0.5, 1.0].map(|hardness| sound(hardness, 0.7));
        assert!(
            1.02 * soft.0 < usual.0 && 1.02 * usual.0 < hard.0,
            "{material:?}"
        );
        // The mallet changes the colour, not the level.
        assert!(
            (soft.1 - hard.1).abs() < 5.0,
            "{material:?}: {}, {}",
            soft.1,
            hard.1
        );
        let [quiet, loud] = [0.2, 1.0].map(|velocity| sound(0.5, velocity));
        assert!(1.02 * quiet.0 < loud.0, "{material:?}");
        assert!((18.0..28.0).contains(&(loud.1 - quiet.1)), "{material:?}");
    }
    // Without a depth, velocity changes nothing at all.
    let rig = || rig(Material::PluckedString).with(struck::VELOCITY, Ratio(0.0));
    let [quiet, loud] =
        [0.1, 1.0].map(|velocity| play(rig(), 0.1, &[(0, start(1, 57.0, velocity))]));
    assert_eq!(quiet, loud);
}

#[test]
fn the_place_of_the_strike_decides_which_partials_sound() {
    let level = |material, place: f64, ratio: f64| {
        let sound = ring(rig(material).with(struck::PLACE, Ratio(place)), 0.4, 45.0);
        let level = |ratio: f64| level_at(part(&sound, 0.0, 0.3), HZ, ratio * hertz(45.0));
        level(ratio) - level(1.0)
    };
    // In its middle, a string swings in no way that keeps still there: only odd partials sound.
    for ratio in [2.0, 4.0] {
        assert!(level(Material::PluckedString, 1.0, ratio) < -80.0);
        assert!(level(Material::PluckedString, 0.5, ratio) > -30.0);
    }
    // So also the second partial of a bar, and at its end all of them sound.
    let [edge, usual, middle] = [0.0, 0.5, 1.0].map(|place| level(Material::Marimba, place, 4.03));
    assert!(middle < -40.0 && middle + 10.0 < usual && usual + 3.0 < edge);
    // The thin sound close to the bridge.
    let [edge, usual] = [0.0, 0.5].map(|place| level(Material::PluckedString, place, 8.0));
    assert!(edge > usual + 3.0, "{edge}, {usual}");
}

/// The levels of single notes from one end of a keyboard to the other, and those of a chord.
#[test]
fn notes_are_even_and_chords_leave_room() {
    for material in materials() {
        let level = |pitch: f64| {
            let sides = sides(rig(material), 0.1, &[(0, start(1, pitch, 0.8))]);
            let peak = sides
                .iter()
                .flatten()
                .fold(0.0, |peak, one| math::max(peak, one.abs()));
            (mean(&sides.concat()), db(peak))
        };
        let levels: Vec<_> = (0..8_u8)
            .map(|octave| level(24.0 + 12.0 * f64::from(octave)))
            .collect();
        for pair in levels.windows(2) {
            assert!(
                (pair[0].0 - pair[1].0).abs() < 4.0,
                "{material:?}: {levels:?}"
            );
        }
        assert!(
            levels.iter().all(|level| level.1 < -4.0),
            "{material:?}: {levels:?}"
        );
        let chord = [48.0, 55.0, 60.0, 64.0, 67.0, 72.0];
        let chord: Vec<_> = (0..)
            .zip(chord)
            .map(|(id, pitch)| (0, start(id, pitch, 0.8)))
            .collect();
        let sides = sides(rig(material), 0.3, &chord);
        let peak = sides
            .iter()
            .flatten()
            .fold(0.0, |peak, one| math::max(peak, one.abs()));
        assert!(db(peak) < 1.0, "{material:?}: {}", db(peak));
    }
}

/// The highest notes, bent up even further, and as bright as they get.
#[test]
fn high_notes_neither_fold_back_nor_turn_into_a_click() {
    for material in materials() {
        // Most partials of this note lie above Nyquist, and its first ones at 7.1 kHz.
        let pitch = 117.3;
        let bright = rig(material).with(struck::HARDNESS, Ratio(1.0));
        let events = [
            (0, start(1, pitch, 1.0)),
            (0, change(1, NoteChange::Timbre(amount(1.0)))),
        ];
        let sound = play(bright, 0.4, &events);
        let known: Vec<_> = (1..30)
            .map(|partial| level_at(part(&sound, 0.0, 0.2), HZ, 233.0 * f64::from(partial)))
            .collect();
        // Below the lowest partial of all materials there is nothing.
        let lowest = match material {
            Material::TubularBell => 0.2,
            Material::ChurchBell => 0.45,
            _ => 0.9,
        };
        for (level, partial) in known.iter().zip(1..) {
            let hertz_of = 233.0 * f64::from(partial);
            if hertz_of < lowest * hertz(pitch) {
                assert!(*level < -85.0, "{material:?}, {hertz_of} Hz: {level}");
            }
        }
        // What nobody hears is not there either, so that it cannot become something else later.
        let high = Rig::new::<Struck>(96_000, Layout::stereo())
            .with(struck::MATERIAL, material)
            .with(struck::HARDNESS, Ratio(1.0))
            .with(struck::NOISE, Decibels(f64::NEG_INFINITY));
        let high = ring(high, 0.1, 105.0);
        for partial in 105..220_u8 {
            let level = level_at(&high, 96_000, 200.0 * f64::from(partial));
            assert!(level < -75.0, "{material:?}: {level} at {partial}");
        }
        // It rings, and is no click, though a bar of wood is short up there.
        let falls = mean(part(&sound, 0.0, 0.02)) - mean(part(&sound, 0.1, 0.02));
        assert!((0.0..40.0).contains(&falls), "{material:?}: {falls}");
    }
}

#[test]
fn a_note_is_damped_when_it_ends() {
    let after = |material, damping: f64| {
        let rig = rig(material).with(struck::DAMPING, Ratio(damping));
        let sound = play(rig, 0.6, &[(0, start(1, 60.0, 0.7)), (150, end(1))]);
        mean(part(&sound, 0.3, 0.1))
    };
    for material in materials() {
        let held = mean(part(&ring(rig(material), 0.6, 60.0), 0.3, 0.1));
        let [none, little, usual, firm] = [0.0, 0.25, 0.5, 1.0].map(|one| after(material, one));
        assert!((none - held).abs() < 1e-9, "{material:?}: {none}, {held}");
        assert!(usual < little && little < held, "{material:?}");
        assert!(firm < held - 100.0, "{material:?}: {firm}, {held}");
    }
    // A finger ends a string soon, and a bell only slowly.
    assert!(after(Material::PluckedString, 0.5) < -80.0);
    assert!(after(Material::ChurchBell, 0.5) > -40.0);
}

/// The time for what nobody hears any more goes to others in *draft*.
#[test]
fn a_note_ends_at_the_rest_level_of_the_profile() {
    let heard = |profile| {
        let session = Session::new(rate(HZ)).with_profile(profile);
        let rig = Rig::<f64>::in_session::<Struck>(session, Layout::stereo())
            .with(struck::MATERIAL, Material::Glockenspiel);
        let steps = 24 * HZ as usize / rig.step();
        let rig = rig.steps(steps);
        rig.run_with(&[], |step, time, control| {
            if step == 0 {
                control
                    .send_note(NODE, time, start(1, 84.0, 0.7))
                    .expect("room");
            }
        })
    };
    let [render, draft] = [Profile::render(), Profile::draft()].map(heard);
    assert!(
        2 * draft.awake < render.awake,
        "{} and {}",
        draft.awake,
        render.awake
    );
    for (draft, render) in draft.sound.iter().zip(&render.sound) {
        let differences = draft
            .iter()
            .zip(render)
            .map(|(one, other)| (one - other).abs());
        let most = differences.fold(0.0, math::max);
        assert!(most < 1e-4, "{} dB", db(most));
    }
}

#[test]
fn the_decay_changes_how_long_notes_ring() {
    let falls = |decay: f64| {
        let rig = rig(Material::Vibraphone).with(struck::DECAY, Plain(decay));
        let sound = ring(rig, 0.9, 72.0);
        mean(part(&sound, 0.1, 0.2)) - mean(part(&sound, 0.6, 0.2))
    };
    let usual = falls(1.0);
    assert!((falls(0.25) / usual - 4.0).abs() < 0.1);
    assert!((falls(4.0) / usual - 0.25).abs() < 0.05);
}

/// What the table of the design says of pressure and timbre, and that a depth of 0 turns them off.
#[test]
fn pressure_damps_and_timbre_brightens() {
    let play = |depth: f64, to: Option<NoteChange>| {
        let rig = rig(Material::PluckedString)
            .with(struck::PRESSURE, Ratio(depth))
            .with(struck::TIMBRE, Ratio(depth));
        let to = to.map(|to| (60, change(1, to)));
        let events: Vec<_> = [(0, start(1, 50.0, 0.7))].into_iter().chain(to).collect();
        let sound = play(rig, 0.4, &events);
        let late = part(&sound, 0.2, 0.1);
        (mean(late), brightness(late), sound)
    };
    let plain = play(1.0, None);
    let [light, full] = [0.3, 1.0].map(|one| play(1.0, Some(NoteChange::Pressure(amount(one)))).0);
    assert!(full < plain.0 - 60.0 && light < plain.0 - 3.0 && full < light);
    let [dark, bright] = [0.0, 1.0].map(|one| play(1.0, Some(NoteChange::Timbre(amount(one)))).1);
    assert!(1.05 * dark < plain.1 && 1.05 * plain.1 < bright);
    for to in [
        NoteChange::Pressure(amount(1.0)),
        NoteChange::Timbre(amount(1.0)),
    ] {
        assert_eq!(play(0.0, Some(to)).2, play(0.0, None).2);
    }
}

/// The seconds in which one partial falls by 60 dB, from its levels at two moments.
fn rings(sound: &[f64], ratio: f64, pitch: f64, [from, to]: [f64; 2]) -> f64 {
    let level = |from| level_at(part(sound, from, 0.1), HZ, ratio * hertz(pitch));
    60.0 * (to - from) / (level(from) - level(to))
}

/// The tone of each rings about as long as one expects of its material.
#[test]
fn materials_ring_as_long_as_real_ones() {
    for (material, pitch, ratio, moments, seconds) in [
        (Material::Marimba, 48.0, 1.0, [0.1, 2.0], 5.0..10.0),
        (Material::Marimba, 72.0, 1.0, [0.1, 1.0], 1.6..3.0),
        (Material::Marimba, 96.0, 1.0, [0.05, 0.3], 0.3..0.8),
        (Material::Vibraphone, 60.0, 1.0, [0.1, 2.0], 9.0..18.0),
        (Material::Vibraphone, 81.0, 1.0, [0.1, 2.0], 6.0..11.0),
        (Material::Glockenspiel, 84.0, 1.0, [0.1, 2.0], 6.0..10.0),
        (Material::Glockenspiel, 108.0, 1.0, [0.1, 0.6], 1.3..2.6),
        // Of a tube, the partials an octave above its tone.
        (Material::TubularBell, 72.0, 2.0, [0.1, 2.0], 8.0..24.0),
        // Overtones are short: bars of wood and metal are a tone soon after the strike.
        (Material::Marimba, 60.0, 4.02, [0.05, 0.3], 0.5..1.8),
        (Material::Vibraphone, 60.0, 4.01, [0.05, 0.5], 1.2..4.0),
        (Material::Glockenspiel, 84.0, 2.71, [0.05, 0.4], 0.7..1.6),
    ] {
        let sound = ring(rig(material), 2.2, pitch);
        let found = rings(&sound, ratio, pitch, moments);
        assert!(
            seconds.contains(&found),
            "{material:?}, {ratio} at {pitch}: {found}"
        );
    }
}

/// Bars between those that were measured have ratios between theirs.
#[test]
fn a_bar_between_two_measured_ones_lies_between_them() {
    // Between the bars at 440 and 880 Hz, half an octave from each.
    let sound = ring(rig(Material::Marimba), 0.3, 75.0);
    let level = |ratio: f64| level_at(part(&sound, 0.0, 0.2), HZ, ratio * hertz(75.0));
    let between = f64::midpoint(4.04, 3.32);
    assert!(level(between) > level(4.04) + 10.0);
    assert!(level(between) > level(3.32) + 10.0);
}

/// A place in which a note was damped before keeps nothing of that.
#[test]
fn a_note_in_a_used_place_rings_like_the_first() {
    let one = || rig(Material::Vibraphone).set(struck::VOICES, 1);
    let first = play(one(), 1.0, &[(0, start(1, 60.0, 0.7))]);
    let events = [
        (0, start(1, 67.0, 0.7)),
        (30, change(1, NoteChange::Pressure(amount(1.0)))),
        (60, end(1)),
        (3_000, start(2, 60.0, 0.7)),
    ];
    let later = play(one(), 3.0, &events);
    let levels = [part(&first, 0.8, 0.1), part(&later, 2.8, 0.1)].map(mean);
    assert!((levels[0] - levels[1]).abs() < 0.1, "{levels:?}");
}

/// A key can use its id again and again.
#[test]
fn no_two_strikes_make_the_same_noise() {
    let usual = || rig(Material::Marimba).with(struck::NOISE, Decibels(0.0));
    let again = [(0, start(1, 60.0, 0.7)), (6_000, start(1, 60.0, 0.7))];
    let sound = play(usual().set(struck::VOICES, 2), 4.5, &again);
    let (one, other) = (part(&sound, 0.0, 0.1), part(&sound, 4.0, 0.1));
    let differs = one.iter().zip(other).map(|(one, other)| one - other);
    let differs = mean(&differs.collect::<Vec<_>>());
    // As far apart as two noises are that have nothing in common, and what is left of the first note.
    assert!(differs > mean(one) - 30.0, "{differs}");
    let seeded = ring(usual().seed(1), 0.1, 60.0);
    assert_ne!(seeded, ring(usual().seed(2), 0.1, 60.0));
}

/// A harder strike also knocks more brightly.
#[test]
fn the_knock_follows_the_strike() {
    let knock = |velocity: f64| {
        let events = [(0, start(1, 60.0, velocity))];
        let [with, without] = [Decibels(0.0), Decibels(f64::NEG_INFINITY)].map(|noise| {
            play(
                rig(Material::Glockenspiel).with(struck::NOISE, noise),
                0.1,
                &events,
            )
        });
        let noise = with.iter().zip(&without).map(|(one, other)| one - other);
        brightness(&noise.collect::<Vec<_>>())
    };
    assert!(knock(1.0) > 1.15 * knock(0.2));
}

/// A listener who changes the material keeps the volume where it is, and eight notes struck as hard
/// as possible stay near full scale.
#[test]
fn materials_are_about_as_loud_as_each_other() {
    let loudness = |material| {
        // The octaves in which all of them are at home.
        let notes = [60.0, 67.0, 72.0].map(|pitch| mean(&ring(rig(material), 0.4, pitch)));
        notes.iter().sum::<f64>() / 3.0
    };
    let known = loudness(Material::Vibraphone);
    for material in materials() {
        let level = loudness(material);
        assert!(
            (level - known).abs() < 5.0,
            "{material:?}: {level}, {known}"
        );

        let chord = [48.0, 52.0, 55.0, 60.0, 64.0, 67.0, 72.0, 76.0];
        let chord = (0..)
            .zip(chord)
            .map(|(id, pitch)| (0, start(id, pitch, 1.0)));
        let sides = sides(rig(material), 0.5, &chord.collect::<Vec<_>>());
        let highest = sides
            .iter()
            .flatten()
            .fold(0.0, |most, one| math::max(most, one.abs()));
        assert!(db(highest) < 5.0, "{material:?}: {}", db(highest));
    }
}

/// The two halves of a partial that beats start together. So it is there from the strike on, and does
/// not swell out of nothing.
#[test]
fn bells_have_all_their_partials_from_the_strike_on() {
    let bell = ring(rig(Material::ChurchBell), 1.6, 60.0);
    let level = |from, ratio: f64| level_at(part(&bell, from, 0.15), HZ, ratio * hertz(60.0));
    let tierce = level(0.0, 1.195);
    for (name, ratio, below) in [
        ("hum", 0.5, 12.0),
        ("prime", 1.0, 9.0),
        ("nominal", 2.0, 9.0),
        ("twelfth", 3.0, 20.0),
        ("upper octave", 4.15, 20.0),
    ] {
        let first = level(0.0, ratio);
        assert!(first > tierce - below, "{name}: {first}, tierce {tierce}");
        assert!(first > level(1.0, ratio), "{name}");
    }

    let bell = ring(rig(Material::SmallBell), 1.6, 72.0);
    let level = |from| level_at(part(&bell, from, 0.1), HZ, hertz(72.0));
    let first = level(0.0);
    for from in [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7] {
        assert!(
            level(from) > first - 20.0,
            "{from}: {} of {first}",
            level(from)
        );
    }
}

/// The level of what lies between 4 and 10 kHz in so many seconds from a time on.
fn highs(sound: &[f64], from: f64, seconds: f64) -> f64 {
    let lines = lines(part(sound, from, seconds), HZ, [4_000.0, 10_000.0]);
    db(lines.iter().sum::<f64>().sqrt())
}

/// A clapper of metal makes a click, which is there at once and is made of partials that ring on. Noise
/// would be gone. Felt makes neither.
#[test]
fn the_hardness_of_a_clapper_goes_from_felt_to_metal() {
    for (material, pitch) in [
        (Material::ChurchBell, 48.0),
        (Material::ChurchBell, 60.0),
        (Material::SmallBell, 72.0),
    ] {
        let strike = |hardness| {
            let rig = rig(material).with(struck::HARDNESS, Ratio(hardness));
            let bell = ring(rig.with(struck::NOISE, Decibels(0.0)), 0.5, pitch);
            let whole = mean(part(&bell, 0.0, 0.1));
            (highs(&bell, 0.0, 0.02) - whole, bell)
        };
        let [(felt, _), (usual, bell), (metal, _)] = [0.0, 0.5, 1.0].map(strike);
        assert!(felt < usual - 20.0, "{material:?}: {felt}, {usual}");
        assert!(metal > usual + 6.0, "{material:?}: {metal}, {usual}");

        if material == Material::SmallBell {
            // Its named partials are high enough to ring as loud.
            continue;
        }
        let (click, ring) = (tick(&bell[..96], HZ, 0), tick(&bell[..2_400], HZ, 480));
        // Far above the ring, it would be a noise and not the bell.
        assert!(
            (3.0..20.0).contains(&(click - ring)),
            "{material:?}: {click}, {ring}"
        );
        let later = tick(&bell, HZ, 4_800);
        assert!(later > ring - 20.0, "{material:?}: {later}, {ring}");
    }
}

/// The ear takes the pitch of a tower bell from its upper partials. When they fade at once, or swell and
/// vanish by turns, it is an electric piano.
#[test]
fn the_upper_partials_of_a_church_bell_ring_on() {
    for pitch in [48.0, 60.0, 72.0] {
        let bell = ring(rig(Material::ChurchBell), 2.2, pitch);
        for ratio in [2.0, 3.0, 4.15] {
            let level = |from| level_at(part(&bell, from, 0.15), HZ, ratio * hertz(pitch));
            let levels: Vec<_> = (0..40).map(|step| level(0.05 * f64::from(step))).collect();
            let lost = levels[0] - levels[39];
            assert!(lost < 45.0, "{pitch}, {ratio}: {lost}");
            // Nowhere does it vanish to come back.
            for (place, now) in levels.iter().enumerate() {
                let loudest = |levels: &[f64]| levels.iter().copied().fold(-300.0, math::max);
                let (before, after) = levels.split_at(place);
                let dip = math::min(loudest(before), loudest(after)) - now;
                assert!(dip < 12.0, "{pitch}, {ratio}, {place}: {dip}");
            }
        }
    }
}

/// How far a partial sways in decibels, and how often in a second.
fn sway(bell: &[f64], hertz: f64) -> (f64, f64) {
    const APART: f64 = 0.02;
    let level = |step: u8| level_at(part(bell, APART * f64::from(step), 0.1), HZ, hertz);
    let levels: Vec<_> = (0..180)
        .map(|step| (f64::from(step), level(step)))
        .collect();
    // What is left without its steady fall, which is a line.
    let middle = |of: fn(&(f64, f64)) -> f64| levels.iter().map(of).sum::<f64>() / 180.0;
    let (time, usual) = (middle(|one| one.0), middle(|one| one.1));
    let along = levels
        .iter()
        .map(|(at, level)| (at - time) * (level - usual));
    let falls = along.sum::<f64>()
        / levels
            .iter()
            .map(|(at, _)| (at - time) * (at - time))
            .sum::<f64>();
    let rest = levels
        .iter()
        .map(|(at, level)| level - usual - falls * (at - time));
    let rest: Vec<_> = rest.collect();
    let (low, high) = (rest.iter()).fold((0.0, 0.0), |(low, high), one| {
        (math::min(low, *one), math::max(high, *one))
    });
    let rises: Vec<_> = (0_u8..)
        .zip(rest.windows(2))
        .filter(|(_, two)| two[0] < 0.0 && two[1] >= 0.0)
        .map(|(at, _)| f64::from(at))
        .collect();
    let time = APART * (rises[rises.len() - 1] - rises[0]);
    (high - low, number(rises.len() - 1) / time)
}

/// No bell is quite round, so its partials sway, but never vanish. Each does so at a rate of its own, as
/// otherwise one sweep would go through the whole bell.
#[test]
fn the_partials_of_a_bell_sway_each_at_its_own_rate() {
    let pitch = 84.0;
    for (material, ratios) in [
        (Material::ChurchBell, [1.0, 1.195]),
        (Material::SmallBell, [1.0, 3.0]),
    ] {
        let bell = ring(rig(material), 4.0, pitch);
        let [one, other] = ratios.map(|ratio| {
            let (far, often) = sway(&bell, ratio * hertz(pitch));
            assert!((2.0..12.0).contains(&far), "{material:?}, {ratio}: {far}");
            // Halves that all lie equally far apart, for their pitch, sway in proportion to it.
            often / ratio
        });
        let apart = math::max(one / other, other / one);
        assert!(apart > 1.3, "{material:?}: {one}, {other}");
    }
}

/// The lowest partial of a handbell is soon alone. If the high ones ring as long, it is an electric
/// piano.
#[test]
fn the_high_partials_of_a_small_bell_are_soon_gone() {
    let bell = ring(rig(Material::SmallBell), 1.2, 72.0);
    let lost = |ratio: f64| {
        let level = |from| level_at(part(&bell, from, 0.1), HZ, ratio * hertz(72.0));
        level(0.0) - level(1.0)
    };
    for ratio in [3.53, 4.24, 5.57, 8.93] {
        assert!(lost(ratio) > lost(1.0) + 20.0, "{ratio}: {}", lost(ratio));
    }
}

/// The ear finds the pitch of a tube from the partials at 2, 3 and 4 times the note. The one below them
/// is about a minor third above the note. Where it wins, a melody sounds out of tune.
#[test]
fn high_tubes_keep_the_partials_that_give_the_pitch() {
    for pitch in [76.0, 81.0, 84.0, 88.0, 91.0, 96.0] {
        let bell = ring(rig(Material::TubularBell), 1.4, pitch);
        let against = |from| {
            let level = |ratio: f64| level_at(part(&bell, from, 0.3), HZ, ratio * hertz(pitch));
            level(1.21) - level(2.0)
        };
        let (first, later) = (against(0.02), against(1.0));
        assert!(first < 1.0 && later < 8.0, "{pitch}: {first}, {later}");
    }
}

/// Whatever the pitch was for a moment, no strike is louder than one that is not bent.
#[test]
fn no_bend_makes_a_note_louder() {
    let to = |pitch| {
        let pitch = math::clamp(pitch, -1_000.0, 1_000.0);
        NoteChange::Pitch(Pitch::new(pitch).expect("in range"))
    };
    // Its loudest 20 ms, as the highest peak also depends on how partials meet.
    let loudest = |sound: &[f64]| {
        let levels = sound.chunks(960).map(mean);
        math::db_to_gain(levels.fold(-300.0, math::max))
    };
    for material in materials() {
        let new =
            || Rig::<f64>::new::<Struck>(HZ, Layout::stereo()).with(struck::MATERIAL, material);
        let plain = loudest(&play(new(), 0.3, &[(1, start(1, 64.0, 1.0))]));
        for away in [-1_000.0, -48.0, -24.0, -7.0, 7.0, 24.0, 48.0, 1_000.0] {
            let events = [
                (1, start(1, 64.0, 1.0)),
                (1, change(1, to(64.0 + away))),
                (2, change(1, to(64.0))),
            ];
            let bent = loudest(&play(new(), 0.3, &events));
            assert!(
                bent < 1.4 * plain,
                "{material:?} by {away}: {bent} of {plain}"
            );
        }
    }
}

/// A tone fades towards the end of what can be heard, and that is not made up for. So a note from up there is
/// as loud as others when it bends down.
#[test]
fn what_is_too_high_to_be_heard_makes_no_note_louder() {
    let peak = |sound: &[f64]| sound.iter().map(|one| one.abs()).fold(0.0, math::max);
    for (material, pitch) in [
        (Material::Vibraphone, 133.0),
        (Material::Marimba, 133.0),
        (Material::Glockenspiel, 133.0),
        (Material::PluckedString, 133.0),
    ] {
        let to = NoteChange::Pitch(Pitch::new(pitch).expect("in range"));
        let usual = play(rig(material), 0.1, &[(0, start(1, pitch, 1.0))]);
        let edge = pitch + 2.0;
        let high = play(rig(material), 0.1, &[(0, start(1, edge, 1.0))]);
        assert!(
            peak(&high) < 0.1 * peak(&usual),
            "{material:?}: it does not fade"
        );
        let bent = play(
            rig(material),
            0.1,
            &[(0, start(1, edge, 1.0)), (20, change(1, to))],
        );
        assert!(peak(&bent) < 1.4 * peak(&usual), "{material:?}: it leaps");
        let [bent, usual] = [bent, usual].map(|sound| mean(part(&sound, 0.02, 0.05)));
        assert!(
            (bent - usual).abs() < 1.0,
            "{material:?}: {bent} dB, {usual} dB"
        );
    }
}

/// What lies too low for the ear counts as if a little of it were heard, so it does not fill all that there is
/// up to full scale.
#[test]
fn a_tone_that_is_too_low_to_be_heard_stays_in_bounds() {
    for pitch in [0.0, 12.0, 24.0, 36.0] {
        let low = one_by_one(&[tone(0.25, 1.0, 10.0)]);
        let sides = sides(low, 0.5, &[(0, start(1, pitch, 1.0))]);
        let samples = sides.iter().flatten();
        let peak = db(samples.fold(0.0, |peak, one| math::max(peak, one.abs())));
        assert!(peak < -4.0, "{pitch}: {peak}");
    }
}

/// A note that is struck down there is as loud as any other once it has bent up to where it is heard.
#[test]
fn a_note_that_bends_up_from_too_low_is_as_loud_as_others() {
    let to = NoteChange::Pitch(Pitch::new(60.0).expect("in range"));
    let level = |events: &[(usize, NoteAction)]| {
        let sound = play(one_by_one(&[tone(1.0, 1.0, 10.0)]), 0.5, events);
        mean(part(&sound, 0.1, 0.3))
    };
    let usual = level(&[(0, start(1, 60.0, 1.0))]);
    for pitch in [0.0, 4.0, 12.0, 21.0, 40.0] {
        let bent = level(&[(0, start(1, pitch, 1.0)), (20, change(1, to))]);
        assert!((bent - usual).abs() < 0.5, "{pitch}: {bent} dB, {usual} dB");
    }
}

/// A strong partial that fades up there takes nothing from one below that is heard well. That one makes up for it
/// bit by bit.
#[test]
fn a_partial_that_is_too_high_to_be_heard_pulls_no_other_one_down() {
    for strong in [1.0, 2.0, 10.0] {
        let new = || one_by_one(&[tone(1.0, 0.1 * strong, 1.0), tone(2.0, 1.0, 1.0)]);
        let level = |pitch| {
            let sound = play(new(), 0.05, &[(0, start(1, pitch, 1.0))]);
            [mean(&sound), level_at(&sound, HZ, hertz(pitch))]
        };
        // The second partial passes all of the range in which it fades.
        let levels: Vec<_> = (0..=60)
            .map(|tenth| level(119.0 + 0.1 * f64::from(tenth)))
            .collect();
        for (place, pair) in levels.windows(2).enumerate() {
            let [whole, fundamental] = [0, 1].map(|which: usize| pair[1][which] - pair[0][which]);
            assert!(whole.abs() < 2.0, "{strong}, {place}: {whole} dB");
            assert!(
                (-0.5..3.0).contains(&fundamental),
                "{strong}, {place}: {fundamental} dB"
            );
        }
        // In a bend it comes back no louder than it was meant.
        let to = NoteChange::Pitch(Pitch::new(110.0).expect("in range"));
        let bent = play(
            new(),
            0.05,
            &[(0, start(1, 122.9, 1.0)), (20, change(1, to))],
        );
        let [usual, _] = level(110.0);
        assert!(
            mean(&bent) < usual + 3.0,
            "{strong}: {} dB, {usual} dB",
            mean(&bent)
        );
    }
}

/// What nobody hears is left out also where the rate would have room for it, and after a bend.
#[test]
fn nothing_sounds_above_what_can_be_heard() {
    let to = NoteChange::Pitch(Pitch::new(150.0).expect("in range"));
    for material in materials() {
        for events in [
            vec![(0, start(1, 150.0, 1.0))],
            vec![(0, start(1, 100.0, 1.0)), (20, change(1, to))],
        ] {
            let rig = Rig::new::<Struck>(192_000, Layout::stereo())
                .with(struck::MATERIAL, material)
                .with(struck::NOISE, Decibels(f64::NEG_INFINITY));
            let sound = play(rig, 0.15, &events);
            // Long after the bend, and above 20 kHz.
            let late = &sound[8_192..][..16_384];
            let highs = crate::support::spectrum(late);
            let highest = highs[16_384 * 21 / 192..8_192]
                .iter()
                .fold(0.0, |most, one| math::max(most, *one));
            let highest = db(highest);
            assert!(highest < -80.0, "{material:?}: {highest}");
        }
    }
}

/// Not only from the next one on.
#[test]
fn changes_reach_a_note_in_their_own_control_step() {
    let new = || rig(Material::PluckedString).steps(20);
    let play = |events: &[(usize, NoteAction)]| {
        let heard = new().run_with(&[], |step, time, control| {
            for (_, action) in events.iter().filter(|(at, _)| *at == step) {
                let when = at(time, 5, rate(HZ));
                control.send_note(NODE, when, *action).expect("room");
            }
        });
        heard.sound.concat()
    };
    let glide = NoteAction::Change {
        id: NoteId(1),
        to: NoteChange::Pitch(Pitch::new(80.0).expect("in range")),
        over: Flicks::from_seconds(1),
    };
    let note = (4, start(1, 60.0, 0.7));
    let plain = play(&[note]);
    for (step, action) in [(4, glide), (10, glide), (10, end(1))] {
        let changed = play(&[note, (step, action)]);
        let first = plain
            .iter()
            .zip(&changed)
            .position(|(one, other)| one.to_bits() != other.to_bits());
        let first = first.expect("a change");
        assert!(
            (step * 32 + 5..(step + 1) * 32).contains(&first),
            "{action:?}: {first}"
        );
    }
}

#[test]
fn notes_bend_and_the_tuning_moves_and_stretches() {
    let level = |rig: Rig<f64>, events: &[(usize, NoteAction)], pitch: f64| {
        level_at(part(&play(rig, 0.6, events), 0.1, 0.4), HZ, hertz(pitch))
    };
    let new = || rig(Material::Vibraphone);
    let bend = [
        (0, start(1, 60.0, 0.7)),
        (
            30,
            change(1, NoteChange::Pitch(Pitch::new(61.5).expect("in range"))),
        ),
    ];
    assert!(level(new(), &bend, 61.5) > -40.0);
    assert!(level(new(), &bend, 60.0) < -60.0);
    let up = new().with(struck::TUNING, Semitones(-12.0));
    assert!(level(up, &[(0, start(1, 60.0, 0.7))], 48.0) > -40.0);
    // Counted from the A at 440 Hz: an octave below it goes down by as much as one above goes up.
    for (pitch, wanted) in [(57.0, 56.5), (69.0, 69.0), (93.0, 94.0)] {
        let wide = new().with(struck::STRETCH, Semitones(0.5));
        assert!(level(wide, &[(0, start(1, pitch, 0.7))], wanted) > -40.0);
    }
}

#[test]
fn the_width_spreads_notes_and_none_is_mono() {
    let play = |width: f64, pitch: f64| {
        let rig = rig(Material::PluckedString).with(struck::WIDTH, Ratio(width));
        sides(rig, 0.2, &[(0, start(1, pitch, 0.7))])
    };
    let [left, right] = play(0.0, 40.0);
    assert_eq!(left, right);
    for (pitch, low_is_left) in [(30.0, true), (95.0, false)] {
        let [left, right] = play(1.0, pitch);
        assert_eq!(mean(&left) > mean(&right) + 3.0, low_is_left);
        assert_eq!(mean(&right) > mean(&left) + 3.0, !low_is_left);
        // In mono it is as loud as without any width.
        let sum = left
            .iter()
            .zip(&right)
            .map(|(left, right)| f64::midpoint(*left, *right));
        let narrow = play(0.0, pitch)[0].clone();
        let differs = sum.zip(narrow).map(|(sum, narrow)| (sum - narrow).abs());
        assert!(differs.fold(0.0, math::max) < 1e-12);
    }
}

/// The partials of a bell begin in step, so the hit stands out from what rings. If each began anywhere in
/// its cycle, it would sink into the ring.
#[test]
fn a_clapper_starts_all_partials_at_once() {
    let mut bell = ring(rig(Material::ChurchBell), 0.1, 48.0);
    for (kind, hertz) in [
        (FilterKind::LowCut, 1_000.0),
        (FilterKind::HighCut, 4_000.0),
    ] {
        cut(&mut bell, kind, hertz);
    }
    let first = part(&bell, 0.0, 0.0015).iter().map(|one| one.abs());
    let hit = db(first.fold(0.0, math::max));
    let ring = mean(part(&bell, 0.002, 0.018));
    assert!(hit > ring + 11.0, "{hit}, {ring}");
}

/// Where a part lies between the sides is up to the mixer. So one in the usual keys of a material leans
/// to neither, and no note of it far. Bars that have hardly more than one partial are still not mono.
#[test]
fn no_part_leans_to_one_side() {
    for (material, keys) in [
        (Material::Vibraphone, [57.0, 60.0, 64.0, 69.0, 76.0, 84.0]),
        (Material::Marimba, [48.0, 52.0, 57.0, 60.0, 67.0, 76.0]),
        (
            Material::Glockenspiel,
            [81.0, 84.0, 88.0, 93.0, 98.0, 105.0],
        ),
        (Material::TubularBell, [60.0, 64.0, 67.0, 72.0, 76.0, 81.0]),
        (Material::ChurchBell, [43.0, 48.0, 55.0, 57.0, 60.0, 67.0]),
        (Material::SmallBell, [67.0, 72.0, 76.0, 81.0, 86.0, 91.0]),
        (
            Material::PluckedString,
            [40.0, 45.0, 52.0, 57.0, 64.0, 72.0],
        ),
    ] {
        let both = |keys: &[f64]| {
            let notes = keys.iter().enumerate().map(|(id, pitch)| {
                let step = id * HZ as usize / 128;
                (step, start(id as u64, *pitch, 0.7))
            });
            sides(rig(material), 3.0, &notes.collect::<Vec<_>>())
        };
        let leans = |keys: &[f64]| {
            let [left, right] = both(keys);
            mean(&right) - mean(&left)
        };
        let part = leans(&keys);
        assert!(part.abs() < 1.0, "{material:?}: {part}");
        if matches!(material, Material::Vibraphone | Material::Marimba) {
            let [left, right] = both(&keys);
            let pairs = || left.iter().zip(&right);
            let side: Vec<_> = pairs().map(|(left, right)| left - right).collect();
            let middle: Vec<_> = pairs().map(|(left, right)| left + right).collect();
            let wide = mean(&side) - mean(&middle);
            assert!(wide > -24.0, "{material:?}: {wide}");
        }
        for key in keys {
            let note = leans(&[key]);
            assert!(note.abs() < 2.0, "{material:?}, {key}: {note}");
        }
    }

    // Nor does a note of which one half builds up.
    let equal = [tone(1.0, 1.0, 6.0), tone(2.0, 1.0, 6.0)];
    for rises in [[0.0; 2], [0.0, 1.0]] {
        let [left, right] = sides(
            building_up(&equal, &rises),
            3.0,
            &[(0, start(1, 60.0, 0.7))],
        );
        let note = mean(&right) - mean(&left);
        assert!(note.abs() < 0.1, "{rises:?}: {note}");
    }
}

/// The knock comes from where the note is, and not from that half of it which begins with the first partial.
#[test]
fn the_knock_lies_where_the_note_does() {
    for material in materials() {
        let leans = |pitch: f64| {
            let events = [(0, start(1, pitch, 0.7))];
            let wide = |rig: Rig<f64>| sides(rig.with(struck::WIDTH, Ratio(1.0)), 0.05, &events);
            let with = wide(rig(material).with(struck::NOISE, Decibels(0.0)));
            let without = wide(rig(material));
            let [left, right] = [0, 1].map(|side: usize| {
                let both = with[side].iter().zip(&without[side]);
                mean(
                    &both
                        .map(|(with, without)| with - without)
                        .collect::<Vec<_>>(),
                )
            });
            right - left
        };
        let (low, high) = (leans(21.0), leans(132.0));
        assert!(low < -0.5 && high > 0.5, "{material:?}: {low}, {high}");
        assert!((low + high).abs() < 0.1, "{material:?}: {low}, {high}");
    }
}

/// The knock is short, as loud as asked, and never the same twice.
#[test]
fn a_strike_makes_a_short_noise() {
    let sound = |noise: f64, id: u64| {
        let rig = rig(Material::Marimba).with(struck::NOISE, Decibels(noise));
        play(rig, 0.7, &[(0, start(id, 60.0, 0.7))])
    };
    let only = |noise: f64, id: u64| -> Vec<f64> {
        let plain = sound(f64::NEG_INFINITY, id);
        sound(noise, id)
            .iter()
            .zip(plain)
            .map(|(all, plain)| all - plain)
            .collect()
    };
    let usual = only(0.0, 1);
    let (early, late) = (mean(part(&usual, 0.0, 0.02)), mean(part(&usual, 0.6, 0.02)));
    assert!((-50.0..-25.0).contains(&early), "{early}");
    assert!(late < early - 60.0);
    let louder = mean(part(&only(6.0, 1), 0.0, 0.02)) - early;
    assert!((louder - 6.0).abs() < 0.01);
    // The same note is the same noise, and another one is another.
    assert_eq!(sound(0.0, 1), sound(0.0, 1));
    let other = only(0.0, 2);
    let both: Vec<_> = usual
        .iter()
        .zip(&other)
        .map(|(one, other)| one + other)
        .collect();
    let together = mean(part(&both, 0.0, 0.05)) - mean(part(&usual, 0.0, 0.05));
    assert!((0.5..5.0).contains(&together), "{together}");
}

/// A material or a mallet cannot change in a note that rings. All else can.
#[test]
fn what_is_struck_changes_only_with_the_next_note() {
    let step = 60;
    let play = |material, changes: bool| {
        let own = [(1.0, 0.0), (2.0, 0.1), (3.0, 0.3)];
        let rig = building_up(
            &own.map(|(ratio, _)| tone(ratio, 1.0, 4.0)),
            &own.map(|(_, rise)| rise),
        );
        let rig = given(rig, &[tone(5.0, 0.5, 4.0)]);
        let rig = rig.with(struck::MATERIAL, material).steps(200);
        let heard = rig.run_with(&[], |number, time, control| {
            if number == 0 {
                control
                    .send_note(NODE, time, start(1, 60.0, 0.7))
                    .expect("room");
            }
            if number == step && changes {
                control
                    .send_value(NODE, struck::MATERIAL, time, Material::Marimba)
                    .expect("room");
                control
                    .send_value(NODE, struck::HARDNESS, time, Ratio(1.0))
                    .expect("room");
                control
                    .send_value(NODE, struck::PLACE, time, Ratio(0.0))
                    .expect("room");
                control
                    .send_value(NODE, struck::STRETCH, time, Semitones(0.5))
                    .expect("room");
                control
                    .send_value(NODE, struck::SWELL, time, Ratio(0.0))
                    .expect("room");
                let pitch = struck::PARTIAL_PITCH.at(0);
                let sent = control.send_value(NODE, pitch, time, Plain(1.5));
                sent.expect("room");
                let level = struck::PARTIAL_LEVEL.at(1);
                let sent = control.send_value(NODE, level, time, Decibels(0.0));
                sent.expect("room");
                let decay = struck::PARTIAL_DECAY.at(0);
                let sent = control.send_value(NODE, decay, time, Seconds(0.1));
                sent.expect("room");
                let chord = PartialTuning::Chord;
                let sent = control.send_value(NODE, struck::PARTIAL_TUNING, time, chord);
                sent.expect("room");
                let sent = control.send_note(NODE, time, chords([0.0, 3.0, 7.0], None));
                sent.expect("room");
                let sent = control.send_value(NODE, struck::DETUNE, time, Hertz(5.0));
                sent.expect("room");
                let sent = control.send_value(NODE, struck::ATTACK, time, Seconds(1.0));
                sent.expect("room");
                let sent = control.send_value(NODE, struck::KEY_TO_DECAY, time, Ratio(1.0));
                sent.expect("room");
            }
        });
        heard.sound
    };
    for material in [Material::Vibraphone, Material::Own] {
        assert_eq!(play(material, true), play(material, false), "{material:?}");
    }
}

#[test]
fn an_application_can_give_its_own_partials() {
    let bell = [
        tone(1.0, 1.0, 2.0),
        tone(1.63, 0.5, 1.0),
        tone(3.3, 0.25, 0.5),
    ];
    let with = |data: Data| {
        let id = DataId::new(1);
        Rig::<f64>::new::<Struck>(HZ, Layout::stereo())
            .data(id, data)
            .set(struck::PARTIALS, id)
            .with(struck::NOISE, Decibels(f64::NEG_INFINITY))
            // Then the levels are those of the list.
            .with(struck::VELOCITY, Ratio(0.0))
    };
    let new = |partials: &[OwnPartial]| with(OwnPartial::data(partials));
    let sound = ring(new(&bell), 0.6, 69.0);
    let early = |ratio: f64| level_at(part(&sound, 0.0, 0.2), HZ, ratio * 440.0);
    let late = |ratio: f64| level_at(part(&sound, 0.4, 0.2), HZ, ratio * 440.0);
    let louder = early(1.0) - early(1.63);
    // 6 dB at the strike, and what the second one has lost more by the middle of the part.
    assert!((louder - 6.0 - 3.0).abs() < 0.3, "{louder}");
    assert!((early(1.0) - late(1.0) - 12.0).abs() < 0.1);
    assert!((early(3.3) - late(3.3) - 48.0).abs() < 0.5);

    // A partial that never falls is as loud as one that hardly does.
    let lasts = |seconds| {
        let all = [tone(1.0, 1.0, seconds), tone(2.0, 0.5, 1.0)];
        ring(new(&all).with(struck::DECAY, Plain(4.0)), 0.5, 69.0)
    };
    let endless = lasts(f64::MAX);
    let (ever, long) = (mean(&endless), mean(&lasts(1e6)));
    assert!((ever - long).abs() < 0.01, "{ever}, {long}");
    let after = |start| level_at(part(&endless, start, 0.1), HZ, 440.0);
    let falls = after(0.1) - after(0.4);
    assert!(falls.abs() < 0.01, "{falls}");

    // One that nobody can hear changes nothing, however far away it is.
    for far in [1e4, 1e155, 1e300] {
        let more = [&bell[..], &[tone(far, 1.0, 1.0)]].concat();
        assert_eq!(
            ring(new(&more), 0.1, 69.0),
            ring(new(&bell), 0.1, 69.0),
            "{far}"
        );
    }

    // Without a list, the material has nothing to sound with.
    let silent = ring(rig(Material::Own), 0.1, 69.0);
    assert!(silent.iter().all(|sample| *sample == 0.0));

    for (numbers, reason) in [
        (&[1.0, 1.0][..], "2 numbers are not three for each"),
        (&[1.0; 3 * 81], "81 are more than 80"),
        (&[0.0, 1.0, 1.0], "partial 0 has 0, 1 and 1"),
        (
            &[1.0, 1.0, 1.0, 1.0, -1.0, 1.0],
            "partial 1 has 1, -1 and 1",
        ),
        (&[1.0, f64::NAN, 1.0], "partial 0"),
        (&[1.0, 1.0, f64::INFINITY], "partial 0"),
    ] {
        let refusal = with(Data::Numbers(numbers.into())).refusal();
        assert!(refusal.contains(reason), "{refusal}");
    }
}

/// The others are there at once, and in the end it is as loud against them as it would be.
#[test]
fn own_partials_can_build_up() {
    let bell = [tone(1.0, 1.0, 4.0), tone(3.0, 1.0, 4.0)];
    let new = |rises: &[f64]| ring(building_up(&bell, rises), 1.0, 69.0);
    let (at_once, slowly) = (new(&[]), new(&[0.0, 0.1]));
    for (time, part_there) in [(0.0, 0.181), (0.08, 0.632), (0.28, 0.950), (0.9, 1.0)] {
        let changed = |ratio: f64| {
            let level = |sound| level_at(part(sound, time, 0.04), HZ, ratio * 440.0);
            level(&slowly) - level(&at_once)
        };
        let error = changed(3.0) - changed(1.0) - db(part_there);
        assert!(error.abs() < 0.3, "{time}: {error}");
    }

    for (rises, reason) in [
        (&[0.0; 3][..], "3 are more than the 2 partials"),
        (&[0.0, -1.0], "partial 1 has -1"),
        (&[f64::INFINITY], "partial 0 has inf"),
        (&[f64::NAN], "partial 0 has NaN"),
    ] {
        let refusal = building_up(&bell, rises).refusal();
        assert!(refusal.contains(reason), "{refusal}");
    }
}

/// Without any swell, times of build-up change nothing at all. With more of it, the highs come later, and
/// the whole note stays about as loud, struck softly or hard and however long it rings.
#[test]
fn the_swell_goes_from_none_to_all_of_it() {
    let all: Vec<_> = (0..20)
        .map(|place| tone(1.0 + 0.5 * f64::from(place), 1.0, 6.0))
        .collect();
    let rises: Vec<_> = (0..20).map(|place| 0.03 * f64::from(place)).collect();
    for (velocity, decay) in [(0.7, 1.0), (0.1, 1.0), (1.0, 1.0), (0.7, 0.5)] {
        let play = |rises: &[f64], swell: f64| {
            let rig = building_up(&all, rises).with(struck::DECAY, Plain(decay));
            let rig = rig.with(struck::SWELL, Ratio(swell));
            play(rig, 3.0, &[(0, start(1, 57.0, velocity))])
        };
        let none = play(&rises, 0.0);
        assert!(none.iter().eq(&play(&[], 1.0)));

        let mut start = brightness(part(&none, 0.0, 0.05));
        for swell in [0.25, 0.5, 0.75, 1.0] {
            let sound = play(&rises, swell);
            let louder = mean(&sound) - mean(&none);
            assert!(louder.abs() < 0.5, "{velocity}, {decay}, {swell}: {louder}");
            let darker = brightness(part(&sound, 0.0, 0.05));
            assert!(
                darker < 0.9 * start,
                "{velocity}, {decay}, {swell}: {darker}, {start}"
            );
            start = darker;
        }
    }
}

/// Where hardly anything comes, the rest does not get louder without end. The knock is no part of it.
#[test]
fn a_swell_lifts_the_other_tones_only_so_far_and_never_the_noise() {
    let both = [tone(1.0, 0.1, 4.0), tone(3.0, 1.0, 4.0)];
    let play = |swell: f64, noise: f64| {
        let rig = building_up(&both, &[0.0, 1_000.0]).with(struck::SWELL, Ratio(swell));
        ring(rig.with(struck::NOISE, Decibels(noise)), 0.5, 69.0)
    };
    let there = |swell| level_at(&play(swell, f64::NEG_INFINITY), HZ, 440.0);
    let louder = there(1.0) - there(0.0);
    assert!((louder - 12.0).abs() < 0.1, "{louder}");

    let knock = |swell| {
        let (with, without) = (play(swell, 0.0), play(swell, f64::NEG_INFINITY));
        let knock = with
            .iter()
            .zip(&without)
            .map(|(with, without)| with - without);
        mean(&knock.collect::<Vec<_>>())
    };
    let louder = knock(1.0) - knock(0.0);
    assert!(louder.abs() < 0.01, "{louder}");
}

/// What holds a partial back at first is damped with it, also with as many partials as there can be.
#[test]
fn a_damper_silences_what_still_builds_up() {
    let all: Vec<_> = (0..80)
        .map(|place| tone(1.0 + 0.1 * f64::from(place), 1.0, 4.0))
        .collect();
    let rig = building_up(&all, &[0.5; 80]);
    // It ends after 0.2 s.
    let sound = play(rig, 1.5, &[(0, start(1, 60.0, 0.8)), (300, end(1))]);
    let [first, before, after] = [(0.0, 0.000_5), (0.1, 0.1), (1.3, 0.1)]
        .map(|(from, seconds)| mean(part(&sound, from, seconds)));
    assert!(first < before - 20.0, "{first}, {before}");
    assert!(after < before - 60.0, "{before}, {after}");
}

/// Nothing ticks when a note gives way, when it is damped, or when a parameter leaps. What a strike
/// itself has above 4 kHz is far below in these low notes, struck softly.
#[test]
fn nothing_clicks() {
    let soft = || rig(Material::Vibraphone).with(struck::HARDNESS, Ratio(0.0));
    let low = [(0, start(1, 40.0, 0.7))];
    let plain = tick(&play(soft(), 0.5, &low), HZ, 9_000);
    assert!(plain < -80.0, "{plain}");

    // The only voice is taken by a note that makes no sound itself.
    let taken = [low[0], (200, start(2, 40.0, 0.0))];
    let sound = play(soft().set(struck::VOICES, 1), 0.5, &taken);
    assert!(mean(&sound[200 * 32 + 260..]) < -290.0);
    assert!(tick(&sound, HZ, 5_000) < -70.0);

    // So also in a flood, in which it has no time to fade: each of these notes takes the voice, and
    // more of them fade than there are places for that.
    let flood = |voices: u32| {
        let rig = soft().set(struck::VOICES, voices).steps(400);
        let heard = rig.run_with(&[], |step, time, control| {
            let mut send = |sample: usize, action| {
                let when = at(time, sample, rate(HZ));
                control.send_note(NODE, when, action).expect("room");
            };
            match step {
                0 => send(0, low[0].1),
                200 => (0..12).for_each(|sample| send(sample, start(2 + sample as u64, 40.0, 0.7))),
                _ => {}
            }
        });
        let ticks = heard.sound.iter().map(|channel| tick(channel, HZ, 5_000));
        ticks.fold(-300.0, math::max)
    };
    let (enough, one) = (flood(24), flood(1));
    assert!(one < enough + 3.0, "{one}, {enough}");

    let firmly = soft().with(struck::DAMPING, Ratio(1.0));
    let sound = play(firmly, 0.5, &[low[0], (200, end(1))]);
    assert!(tick(&sound, HZ, 5_000) < -70.0);

    // Leaps from one end to the other, now and then.
    let leaps = |leap: &dyn Fn(bool, Flicks, &mut ControlSide<f64>)| {
        let heard = soft().steps(400).run_with(&[], |number, time, control| {
            if number == 0 {
                control.send_note(NODE, time, low[0].1).expect("room");
            }
            if number > 100 && number % 20 == 0 {
                leap(number % 40 == 0, time, control);
            }
        });
        let ticks = heard.sound.iter().map(|channel| tick(channel, HZ, 3_000));
        ticks.fold(-300.0, math::max)
    };
    let value = |key, ends: [f64; 2], most: f64| {
        let found = leaps(&|is_up, time, control| {
            let value = Ratio(ends[usize::from(is_up)]);
            control.send_value(NODE, key, time, value).expect("room");
        });
        assert!(found < most, "{key:?}: {found}");
    };
    value(struck::DAMPING, [0.0, 1.0], -80.0);
    // Within a millisecond, one side gets four times as loud.
    value(struck::WIDTH, [0.0, 1.0], -50.0);
    let found = leaps(&|is_up, time, control| {
        let decay = Plain(if is_up { 4.0 } else { 0.1 });
        let sent = control.send_value(NODE, struck::DECAY, time, decay);
        sent.expect("room");
    });
    assert!(found < -70.0, "{found}");
    let found = leaps(&|is_up, time, control| {
        let cut = Hertz(if is_up { 40_000.0 } else { 20.0 });
        let sent = control.send_value(NODE, struck::HIGH_CUT, time, cut);
        sent.expect("room");
    });
    assert!(found < -70.0, "{found}");
    let found = leaps(&|is_up, time, control| {
        let tuning = Semitones(if is_up { 12.0 } else { 0.0 });
        let sent = control.send_value(NODE, struck::TUNING, time, tuning);
        sent.expect("room");
    });
    assert!(found < -60.0, "{found}");
    let found = leaps(&|is_up, time, control| {
        let to = amount(if is_up { 1.0 } else { 0.0 });
        let (timbre, pressure) = (NoteChange::Timbre(to), NoteChange::Pressure(to.scaled(0.3)));
        for to in [timbre, pressure] {
            control.send_note(NODE, time, change(1, to)).expect("room");
        }
    });
    assert!(found < -60.0, "{found}");
}

/// Those of the parameters sound like the same ones in a list, and with both, all of them are there.
#[test]
fn partials_can_be_given_one_by_one() {
    let bell = [
        tone(1.0, 1.0, 2.0),
        tone(1.63, 0.5, 1.0),
        tone(3.3, 0.25, 0.5),
    ];
    let list = ring(building_up(&bell, &[]), 0.6, 69.0);
    let one_by_one = ring(one_by_one(&bell), 0.6, 69.0);
    let differs = list
        .iter()
        .zip(&one_by_one)
        .map(|(one, other)| (one - other).abs());
    assert!(differs.fold(0.0, math::max) < 1e-9);

    let both = given(building_up(&bell[..1], &[]), &bell[1..]);
    let sound = ring(both, 0.6, 69.0);
    let level = |sound, ratio: f64| level_at(part(sound, 0.0, 0.4), HZ, ratio * 440.0);
    for ratio in [1.0, 1.63, 3.3] {
        let louder = level(&sound, ratio) - level(&list, ratio);
        assert!(louder.abs() < 0.1, "{ratio}: {louder}");
    }

    // All that there is room for, with what they get from the other parameters.
    let list: Vec<_> = (0..80)
        .map(|place| tone(1.0 + 0.1 * f64::from(place), 1.0, 4.0))
        .collect();
    let more: Vec<_> = (0..16)
        .map(|place| tone(9.0 + 0.1 * f64::from(place), 1.0, 4.0))
        .collect();
    let at_once = rig(Material::Own)
        .data(DataId::new(1), OwnPartial::data(&list))
        .set(struck::PARTIALS, DataId::new(1));
    for rig in [building_up(&list, &[0.1; 80]), at_once] {
        let rig = given(rig, &more)
            .with(struck::DETUNE, Hertz(0.5))
            .with(struck::DETUNE_TIME, Seconds(1.0))
            .with(struck::DETUNE_WIDTH, Ratio(0.5));
        let sound = ring(rig, 0.6, 57.0);
        assert!(level_at(part(&sound, 0.2, 0.4), HZ, 220.0) > -60.0);
    }
}

/// They would be anywhere between twice as loud and silent, as chance has it.
#[test]
fn partials_at_one_pitch_add_up() {
    let all: Vec<_> = (0..16).map(|_| tone(1.0, 0.5, 4.0)).collect();
    for second in 1..16 {
        let mut two = all.clone();
        for (place, partial) in two.iter_mut().enumerate() {
            if place != 0 && place != second {
                partial.level = 0.0;
            }
        }
        let both = mean(&ring(one_by_one(&two), 0.2, 69.0));
        let one = mean(&ring(one_by_one(&all[..1]), 0.2, 69.0));
        assert!((both - one).abs() < 0.01, "{second}: {both}, {one}");
    }
}

/// The same holds beside those of a list, and for two that are only close.
#[test]
fn partials_close_to_each_other_begin_in_step() {
    for count in 1..=16 {
        let list: Vec<_> = (1..=count)
            .map(|number| tone(f64::from(number), 1.0, 4.0))
            .collect();
        let first = |rig| level_at(&ring(rig, 0.2, 69.0), HZ, 440.0);
        let list = || building_up(&list, &[]);
        let more = first(given(list(), &[tone(1.0, 1.0, 4.0)])) - first(list());
        // Twice as much of it, and the whole as loud as before.
        assert!((-0.1..6.1).contains(&more), "{count}: {more}");
    }
    let one = mean(&ring(one_by_one(&[tone(1.0, 1.0, 4.0)]), 0.1, 69.0));
    for apart in [1e-9, 1e-5, 1e-3, 5e-3] {
        let mut two = [tone(1.0, 1.0, 4.0); 4];
        two[1].level = 0.0;
        two[2].level = 0.0;
        two[3].ratio += apart;
        let both = mean(&ring(one_by_one(&two), 0.1, 69.0));
        assert!((both - one).abs() < 1.5, "{apart}: {both}, {one}");
    }
}

/// Nothing jumps between left and right when a partial comes that was silent.
#[test]
fn a_silent_partial_keeps_its_place() {
    let sides_of = |second: f64| {
        let mut partials = [1.0, 2.0, 3.0, 4.0, 5.0].map(|ratio| tone(ratio, 1.0, 4.0));
        partials[1].level = second;
        let rig = one_by_one(&partials).with(struck::WIDTH, Ratio(1.0));
        let [left, right] = sides(rig, 0.3, &[(0, start(1, 69.0, 0.7))]);
        [3.0, 4.0, 5.0].map(|ratio| {
            let level = |side| level_at(side, HZ, ratio * 440.0);
            level(&left) - level(&right)
        })
    };
    let (silent, there) = (sides_of(0.0), sides_of(1e-5));
    for (one, other) in silent.into_iter().zip(there) {
        assert!((one - other).abs() < 0.1, "{silent:?}, {there:?}");
    }
    assert!((silent[0] - silent[1]).abs() > 3.0, "{silent:?}");
}

/// The third of a bell is the one of the chord, and if it rings into the next one, a note of both.
#[test]
fn partials_settle_on_the_chord() {
    const MINOR: [f64; 3] = [0.0, 3.0, 7.0];
    const MAJOR: [f64; 3] = [0.0, 4.0, 7.0];
    // The third falls by 30 dB within two seconds.
    let bell = [
        tone(1.0, 1.0, 8.0),
        tone(1.21, 0.5, 4.0),
        tone(2.0, 0.5, 8.0),
        tone(5.4, 0.5, 8.0),
    ];
    let struck_at = |from: f64, rig: Rig<f64>, chord: Option<NoteAction>, pitch: f64| {
        let chord = chord.map(|chord| (0, chord));
        let is_before = |steps: &usize| number(steps * rig.step()) < from * f64::from(HZ);
        let steps = (0..100_000).take_while(is_before).count();
        let events: Vec<_> = chord
            .into_iter()
            .chain([(steps, start(1, pitch, 0.7))])
            .collect();
        let sound = play(rig, from + 0.8, &events);
        let sound = part(&sound, from, 0.79);
        // Whichever is there: the third as it is, all notes up to a fifth, and those that never move.
        let third = 12.0 * math::log2(1.21);
        let all = [0.0, third, 2.0, 3.0, 4.0, 5.0, 7.0, 12.0].map(|above| (above, pitch + above));
        let mut there: Vec<_> = all
            .iter()
            .filter(|(_, pitch)| level_at(sound, HZ, hertz(*pitch)) > -50.0)
            .map(|(above, _)| *above)
            .collect();
        assert!(level_at(sound, HZ, 5.4 * hertz(pitch)) > -50.0);
        assert!(there.contains(&0.0) && there.contains(&12.0), "{there:?}");
        there.retain(|above| (0.1..11.9).contains(above));
        there
    };
    let rig = |tuning| one_by_one(&bell).with(struck::PARTIAL_TUNING, tuning);
    let heard = |tuning, chord, pitch| struck_at(0.0, rig(tuning), chord, pitch);
    let (natural, tuned) = (PartialTuning::Natural, PartialTuning::Chord);
    let as_it_is = [12.0 * math::log2(1.21)];
    assert_eq!(heard(natural, Some(chords(MAJOR, None)), 72.0), as_it_is);
    assert_eq!(heard(tuned, None, 72.0), as_it_is);
    assert_eq!(heard(tuned, Some(chords(MINOR, None)), 72.0), [3.0]);
    assert_eq!(heard(tuned, Some(chords(MAJOR, None)), 72.0), [4.0]);
    // The chord has C, E and G, and this is an E.
    assert_eq!(heard(tuned, Some(chords(MAJOR, None)), 64.0), [3.0]);
    // With the next chord it shares the note itself, which is nearer than the fifth.
    for (seconds, wanted) in [(3, &[4.0][..]), (1, &[])] {
        let chord = chords(MAJOR, Some((MINOR, seconds)));
        assert_eq!(heard(tuned, Some(chord), 72.0), wanted, "{seconds}");
    }
    // What counts is how long this note still rings by then, with all that makes it shorter.
    let both = [4.0];
    for (from, decay, by_key, wanted) in [
        (0.8, 1.0, 0.0, &both[..]),
        (1.2, 1.0, 0.0, &[]),
        (1.8, 0.5, 0.0, &both),
        (2.2, 0.5, 0.0, &[]),
        (1.25, 1.0, 1.0, &both),
        (1.4, 1.0, 1.0, &[]),
    ] {
        let rig = rig(tuned)
            .with(struck::DECAY, Plain(decay))
            .with(struck::KEY_TO_DECAY, Ratio(by_key));
        let found = struck_at(from, rig, Some(chords(MAJOR, Some((MINOR, 3)))), 72.0);
        assert_eq!(found, wanted, "{from}, {decay}, {by_key}");
    }
    let chord = chords([0.0, 1.0, 2.0], None);
    assert_eq!(heard(tuned, Some(chord), 72.0), [0.0; 0]);
}

/// The chord is the one that is heard, wherever the tuning of the instrument puts a note.
#[test]
fn the_tuning_does_not_move_the_chord() {
    let bell = [tone(1.0, 1.0, 8.0), tone(1.21, 0.5, 8.0)];
    let rig = one_by_one(&bell)
        .with(struck::PARTIAL_TUNING, PartialTuning::Chord)
        .with(struck::TUNING, Semitones(4.0));
    let sound = play(
        rig,
        1.0,
        &[
            (0, chords([0.0, 4.0, 7.0], None)),
            // Until then the instrument rests, and still has to hear the chord.
            (300, start(1, 72.0, 0.7)),
        ],
    );
    // An E with a G above.
    assert!(level_at(&sound, HZ, hertz(76.0)) > -40.0);
    assert!(level_at(&sound, HZ, hertz(79.0)) > -40.0);
}

/// It takes the highs and leaves the note, also while that rings, and all comes back when it opens.
#[test]
fn the_high_cut_makes_notes_darker_and_leaves_their_pitch() {
    let bell = [
        tone(0.5, 1.0, 1_000.0),
        tone(1.0, 1.0, 1_000.0),
        tone(2.0, 1.0, 1_000.0),
        tone(8.0, 1.0, 1_000.0),
    ];
    let play = |first: f64, then: f64| {
        let rig = building_up(&bell, &[]).with(struck::HIGH_CUT, Hertz(first));
        let steps = 1_200;
        let heard = rig.steps(steps).run_with(&[], |step, time, control| {
            if step == 0 {
                let note = start(1, 69.0, 0.7);
                control.send_note(NODE, time, note).expect("room");
            }
            if step == steps / 2 {
                let sent = control.send_value(NODE, struck::HIGH_CUT, time, Hertz(then));
                sent.expect("room");
            }
        });
        let sound = mono(&heard.sound);
        [0.0, 0.41].map(|from| {
            let sound = part(&sound, from, 0.38);
            [0.5, 1.0, 2.0, 8.0].map(|ratio| level_at(sound, HZ, ratio * 440.0))
        })
    };
    let open = play(40_000.0, 40_000.0)[0];
    let [closed, opened] = play(880.0, 40_000.0);
    // As the filter has it: 1 / (1 + (f / cut)^2), against that of the note.
    let lost = [0.0, 0.0, db(1.25 / 2.0), db(1.25 / 17.0)];
    for (place, lost) in lost.into_iter().enumerate() {
        let against = |levels: [f64; 4]| levels[place] - levels[0];
        let found = against(closed) - against(open);
        assert!((found - lost).abs() < 0.1, "{place}: {found}, {lost}");
        assert!((against(opened) - against(open)).abs() < 0.1, "{place}");
    }
    assert!((opened[0] - closed[0]).abs() < 0.1);
    let [_, shut] = play(40_000.0, 20.0);
    assert!((shut[0] - open[0]).abs() < 0.1, "{shut:?}");
    assert!(shut[3] < open[3] - 30.0, "{shut:?}");
}

/// Whatever a closed cut has taken away from a note, it is as loud as any other when that opens.
#[test]
fn a_note_is_not_louder_when_the_high_cut_opens() {
    let organ: Vec<_> = (1..=8).map(|n| tone(f64::from(n), 1.0, 4.0)).collect();
    let high = [tone(16.0, 1.0, 4.0)];
    let makes: [&dyn Fn() -> Rig<f64>; 4] = [
        &|| building_up(&organ, &[]),
        &|| building_up(&high, &[]),
        &|| rig(Material::TubularBell),
        &|| rig(Material::Glockenspiel),
    ];
    for (number, make) in makes.into_iter().enumerate() {
        let play = |first: f64| {
            let steps = 600;
            let rig = make().with(struck::HIGH_CUT, Hertz(first)).steps(steps);
            let heard = rig.run_with(&[], |step, time, control| {
                if step == 0 {
                    let sent = control.send_note(NODE, time, start(1, 60.0, 0.7));
                    sent.expect("room");
                }
                if step == steps / 2 {
                    let open = Hertz(40_000.0);
                    let sent = control.send_value(NODE, struck::HIGH_CUT, time, open);
                    sent.expect("room");
                }
            });
            let sound = mono(&heard.sound);
            [0.02, 0.22].map(|from| mean(part(&sound, from, 0.15)))
        };
        let open = play(40_000.0);
        for hertz in [20.0, 200.0, 2_000.0] {
            let [closed, opened] = play(hertz);
            assert!(
                closed < open[0] + 0.1,
                "{number}, {hertz}: {closed}, {open:?}"
            );
            let louder = opened - open[1];
            assert!(louder.abs() < 0.1, "{number}, {hertz}: {louder}");
        }
    }
}

#[test]
fn the_high_cut_reaches_the_knock() {
    let play = |hertz: f64, noise: f64| {
        let rig = rig(Material::Marimba).with(struck::HIGH_CUT, Hertz(hertz));
        ring(rig.with(struck::NOISE, Decibels(noise)), 0.1, 45.0)
    };
    let knock = |hertz| {
        let (with, without) = (play(hertz, 0.0), play(hertz, f64::NEG_INFINITY));
        let knock = with.iter().zip(&without).map(|(one, other)| one - other);
        mean(&knock.collect::<Vec<_>>())
    };
    let softer = knock(40_000.0) - knock(200.0);
    assert!(softer > 6.0, "{softer}");
}

/// The tone comes in this time, whatever it is made of, and the knock does not wait for it.
#[test]
fn the_attack_lets_the_tone_come_slowly() {
    for material in [Material::Vibraphone, Material::SmallBell] {
        let play = |attack: f64, noise: f64| {
            let rig = rig(material).with(struck::ATTACK, Seconds(attack));
            ring(rig.with(struck::NOISE, Decibels(noise)), 0.8, 72.0)
        };
        let none = f64::NEG_INFINITY;
        let (at_once, slowly) = (play(0.0, none), play(0.4, none));
        let softer = |from| mean(part(&at_once, from, 0.05)) - mean(part(&slowly, from, 0.05));
        // Halfway, half of it is there.
        for (from, wanted) in [(0.175, 6.0), (0.45, 0.0), (0.7, 0.0)] {
            let softer = softer(from);
            assert!(
                (softer - wanted).abs() < 0.3,
                "{material:?}, {from}: {softer}"
            );
        }
        assert!(softer(0.0) > 30.0);
        let knock = |attack| {
            let (with, without) = (play(attack, 0.0), play(attack, none));
            let knock = with.iter().zip(&without).map(|(one, other)| one - other);
            mean(part(&knock.collect::<Vec<_>>(), 0.0, 0.02))
        };
        let later = knock(0.0) - knock(0.4);
        assert!(later.abs() < 0.01, "{material:?}: {later}");
    }
}

/// How often it sways does not depend on the pitch, and both sides never do so at the same time.
#[test]
fn a_detuned_note_sways() {
    let play = |detune: f64, pitch: f64| {
        let rig = building_up(&[tone(1.0, 1.0, 1_000.0)], &[])
            .with(struck::DETUNE, Hertz(detune))
            .with(struck::WIDTH, Ratio(0.0));
        ring(rig, 4.0, pitch)
    };
    for pitch in [48.0, 72.0] {
        // The first partial has 0.7 of the usual distance, so it sways once in two seconds.
        let sound = play(0.5 / 0.7, pitch);
        let levels: Vec<_> = (0..20)
            .map(|place| mean(part(&sound, 0.2 * f64::from(place), 0.2)))
            .collect();
        let most = levels.iter().copied().fold(-300.0, math::max);
        let least = levels.iter().copied().fold(300.0, math::min);
        assert!((2.0..3.0).contains(&(most - least)), "{pitch}: {levels:?}");
        for place in 0..10 {
            let differs = levels[place] - levels[place + 10];
            assert!(differs.abs() < 0.3, "{pitch}: {levels:?}");
        }
    }
    let plain = play(0.0, 60.0);
    let sways = mean(part(&plain, 0.0, 0.5)) - mean(part(&plain, 1.0, 0.5));
    assert!(sways.abs() < 0.1, "{sways}");
}

/// The first swing is no more than a hint, and later ones are as wide as those that begin at once.
#[test]
fn the_detune_can_come_later() {
    let swings = |seconds: f64| {
        let rig = building_up(&[tone(1.0, 1.0, 1_000.0)], &[])
            .with(struck::DETUNE, Hertz(0.5 / 0.7))
            .with(struck::DETUNE_TIME, Seconds(seconds))
            .with(struck::WIDTH, Ratio(0.0));
        let sound = ring(rig, 22.0, 60.0);
        [0.0, 2.0, 20.0].map(|from| {
            let levels =
                (0..10).map(|place| mean(part(&sound, from + 0.2 * f64::from(place), 0.2)));
            let (least, most) = levels.fold((300.0, -300.0), |(least, most), level| {
                (math::min(least, level), math::max(most, level))
            });
            most - least
        })
    };
    let (at_once, later) = (swings(0.0), swings(4.0));
    assert!(later[0] < 0.4 * at_once[0], "{later:?}, {at_once:?}");
    assert!(later[0] < later[1] && later[1] < later[2], "{later:?}");
    assert!(
        (later[2] - at_once[2]).abs() < 0.1,
        "{later:?}, {at_once:?}"
    );
}

/// What each side gets comes as slowly as what it takes from the other, so the middle stays as loud.
#[test]
fn the_sway_from_side_to_side_can_come_later_too() {
    // How far the sides differ at most, and how far the middle goes up and down, from a moment on.
    let sways = |seconds: f64| {
        let rig = building_up(&[tone(1.0, 1.0, 1_000.0)], &[])
            .with(struck::DETUNE, Hertz(0.5 / 0.7))
            .with(struck::DETUNE_TIME, Seconds(seconds))
            .with(struck::DETUNE_WIDTH, Ratio(1.0));
        let [left, right] = sides(rig, 22.0, &[(0, start(1, 60.0, 0.7))]);
        let pairs = left.iter().zip(&right);
        let middle: Vec<_> = pairs.map(|(one, other)| 0.5 * (one + other)).collect();
        [0.0, 2.0, 20.0].map(|from| {
            let levels = |sound: &[f64]| -> Vec<f64> {
                let parts = (0..10).map(|place| from + 0.2 * f64::from(place));
                parts.map(|from| mean(part(sound, from, 0.2))).collect()
            };
            let [left, right, middle] = [&left, &right, &middle].map(|sound| levels(sound));
            let leans = left.iter().zip(&right);
            let leans = leans.map(|(left, right)| (left - right).abs());
            let ends = middle.iter().fold([300.0, -300.0], |[least, most], level| {
                [math::min(least, *level), math::max(most, *level)]
            });
            [leans.fold(0.0, math::max), ends[1] - ends[0]]
        })
    };
    let (at_once, later) = (sways(0.0), sways(8.0));
    assert!(later[0][0] < 0.4 * at_once[0][0], "{later:?}, {at_once:?}");
    let differs = (later[2][0] - at_once[2][0]).abs();
    assert!(differs < 0.4, "{later:?}, {at_once:?}");
    assert!(later.iter().all(|[_, middle]| *middle < 0.3), "{later:?}");
}

/// The more it sways from side to side, the less it does in its level.
#[test]
fn the_detune_can_sway_from_side_to_side() {
    let swings = |width: f64| {
        let rig = building_up(&[tone(1.0, 1.0, 1_000.0)], &[])
            .with(struck::DETUNE, Hertz(0.5 / 0.7))
            .with(struck::DETUNE_WIDTH, Ratio(width));
        let [left, right] = sides(rig, 4.0, &[(0, start(1, 60.0, 0.7))]);
        let pairs = left.iter().zip(&right);
        let middle: Vec<_> = pairs.map(|(one, other)| 0.5 * (one + other)).collect();
        let [left, right, middle] = [left, right, middle].map(|sound| -> Vec<f64> {
            let parts = (0..20).map(|place| mean(part(&sound, 0.2 * f64::from(place), 0.2)));
            parts.collect()
        });
        let leans = left.iter().zip(&right).map(|(left, right)| left - right);
        [middle, leans.collect()]
    };
    let swing = |levels: &[f64]| {
        let most = levels.iter().copied().fold(f64::NEG_INFINITY, math::max);
        most - levels.iter().copied().fold(f64::INFINITY, math::min)
    };
    let all = [0.0, 0.25, 0.4, 0.75, 1.0].map(swings);
    for two in all.windows(2) {
        let [middle, leans] = [0, 1].map(|which| [&two[0], &two[1]].map(|all| swing(&all[which])));
        assert!(middle[1] < middle[0] - 0.1, "{middle:?}");
        assert!(leans[1] > leans[0] + 0.1, "{leans:?}");
    }
    let [middle, leans] = &all[4];
    assert!(swing(middle) < 0.3, "{middle:?}");
    // In a second it goes over to the other side.
    for place in 0..15 {
        assert!((leans[place] + leans[place + 5]).abs() < 0.5, "{leans:?}");
    }
    assert!(leans.iter().any(|lean| *lean > 2.0), "{leans:?}");
}

#[test]
fn high_notes_can_fade_sooner() {
    let bell = [tone(1.0, 1.0, 4.0)];
    let falls = |share: f64, pitch: f64| {
        let rig = building_up(&bell, &[]).with(struck::KEY_TO_DECAY, Ratio(share));
        let sound = ring(rig, 1.2, pitch);
        mean(part(&sound, 0.0, 0.2)) - mean(part(&sound, 1.0, 0.2))
    };
    for (share, pitch, wanted) in [
        (0.0, 93.0, 15.0),
        (1.0, 69.0, 15.0),
        (1.0, 81.0, 30.0),
        (1.0, 57.0, 7.5),
        (0.5, 93.0, 30.0),
    ] {
        let found = falls(share, pitch);
        assert!(
            (found - wanted).abs() < 0.1,
            "{share}, {pitch}: {found}, {wanted}"
        );
    }
}
