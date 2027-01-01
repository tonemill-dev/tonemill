//! Every preset can be used as it is, does what its category says, and has an id that stays.

use std::collections::BTreeSet;
use std::fmt::Write;
use std::ops::Range;

use tonemill_core::node::{MakeNode, NodeType, Session};
use tonemill_core::parameter::Key;
use tonemill_core::preset::Preset;
use tonemill_core::profile::Profile;
use tonemill_core::unit::Ratio;
use tonemill_core::{Layout, Sample, SampleRate, math};
use tonemill_nodes::additive::Additive;
use tonemill_nodes::compressor::Compressor;
use tonemill_nodes::delay::{self, Delay};
use tonemill_nodes::drums::Drums;
use tonemill_nodes::equalizer::Equalizer;
use tonemill_nodes::limiter::Limiter;
use tonemill_nodes::noise::Noise;
use tonemill_nodes::piano::{DAMPING, PAIRS, Piano, SUSTAIN_PEDAL};
use tonemill_nodes::reverb::{self, Reverb};
use tonemill_nodes::saturation::Saturation;
use tonemill_nodes::stream::Stream;
use tonemill_nodes::struck::{MATERIAL, Material, PARTIAL_LEVEL, PARTIALS, Struck};
use tonemill_nodes::surf::Surf;
use tonemill_nodes::synthesizer::{OWN_WAVE, START_PHASE, StartPhase, Synthesizer, WAVE, Waveform};
use tonemill_nodes::tuned_noise::TunedNoise;

use crate::every_instrument::{end, start};
use crate::measure::pad;
use crate::names::check_sentence;
use crate::rig::Rig;
use crate::support::{db, number};

const HZ: u32 = 48_000;

/// Each preset of a type with its name, and a node that has its values.
fn rigs<S: Sample, T: MakeNode<S> + Default>() -> Vec<(String, Rig<S>)> {
    let presets = T::default().presets();
    let rig = |preset: &Preset| {
        let rig = Rig::new::<T>(HZ, Layout::stereo()).preset(preset);
        (format!("{}, {}", T::default().name(), preset.name), rig)
    };
    presets.iter().map(rig).collect()
}

/// The highest peak, and the mean level of the loudest 0.4 s, in decibels.
fn levels(sound: &[Vec<f32>]) -> (f64, f64) {
    let samples = sound.iter().flatten().copied().map(f64::from);
    let peak = samples.map(f64::abs).fold(0.0, math::max);
    let power = |from: usize| {
        let parts = sound.iter().map(|channel| &channel[from..from + 19_200]);
        let samples = parts.flatten().map(|one| f64::from(*one));
        samples.map(|one| one * one).sum::<f64>() / number(19_200 * sound.len())
    };
    let froms = (0..=sound[0].len() - 19_200).step_by(4_800);
    let loudest = froms.map(power).fold(0.0, math::max);
    (db(peak), db(loudest.sqrt()))
}

/// The mean level of the loudest 10 ms of a channel, in decibels, where a sine at full scale has 0 dB.
fn loudest_moment(sound: &[Vec<f32>]) -> f64 {
    let pieces = sound.iter().flat_map(|channel| channel.chunks(480));
    let power = |piece: &[f32]| {
        let squares = piece.iter().map(|one| f64::from(one * one));
        squares.sum::<f64>() / number(piece.len())
    };
    db((2.0 * pieces.map(power).fold(0.0, math::max)).sqrt())
}

/// Lists of favourites, links and tables of translations hold the ids, so an id stays. What people read
/// may change, so `presets.txt` has nothing of it.
#[test]
fn ids_stay() {
    let mut list = String::new();
    let types = tonemill_nodes::registry::<f32>();
    for type_name in types.names() {
        let presets = types.presets(type_name).expect("a type that is there");
        if !presets.is_empty() {
            writeln!(list, "{type_name}").expect("text");
        }
        let mut ids = BTreeSet::new();
        for one in presets {
            let is_letter = |letter: char| letter.is_ascii_lowercase() || letter.is_ascii_digit();
            let is_word = |word: &str| !word.is_empty() && word.chars().all(is_letter);
            assert!(one.id.split('-').all(is_word), "{type_name}: {:?}", one.id);
            let is_free = ids.insert(one.id.clone());
            assert!(is_free, "{type_name}: {} is there twice", one.id);
        }
        // Sorted, as the order in which a type lists them may change.
        for id in ids {
            writeln!(list, "  {id}").expect("text");
        }
    }
    // By lines, as Git may change their ends.
    let known = include_str!("presets.txt").lines();
    assert!(list.lines().eq(known), "not as in presets.txt:\n{list}");
}

#[test]
fn people_can_tell_presets_apart() {
    let types = tonemill_nodes::registry::<f32>();
    for type_name in types.names() {
        let mut names = BTreeSet::new();
        let mut categories = Vec::new();
        for one in types.presets(type_name).expect("a type that is there") {
            if categories.last() != Some(&one.category) {
                let is_back = categories.contains(&one.category);
                assert!(!is_back, "{}: its category is not in one piece", one.id);
                categories.push(one.category.clone());
            }
            let is_label = |text: &str| !text.is_empty() && text.trim() == text;
            let is_name = is_label(&one.name) && one.name.starts_with(char::is_uppercase);
            assert!(is_name, "{type_name}, {}: {:?}", one.id, one.name);
            let is_category = is_label(&one.category) && !one.category.contains(char::is_uppercase);
            assert!(is_category, "{}: {:?}", one.id, one.category);
            check_sentence(&one.id, &one.text);
            let is_free = names.insert(one.name.clone());
            assert!(is_free, "{type_name}: two are called {}", one.name);
        }
    }
}

/// A value that is the default says nothing, and hides which ones make the sound.
#[test]
fn a_preset_says_only_how_it_differs() {
    let types = tonemill_nodes::registry::<f32>();
    let session = Session::new(SampleRate::new(HZ).expect("a valid rate"));
    for type_name in types.names() {
        let settings = types.settings(type_name).expect("a type that is there");
        let presets = types.presets(type_name).expect("a type that is there");
        for (place, one) in presets.iter().enumerate() {
            let node = types.describe(type_name, &one.settings, &session);
            let node = node.expect("settings that fit");
            for (known, values) in [(settings, &one.settings), (node.parameters(), &one.values)] {
                for (name, number, value) in values.iter() {
                    let default = known.get(name).expect("a name that is there");
                    let default = default.default_value(number);
                    assert_ne!(default, Some(value), "{type_name}, {}: {name}", one.name);
                }
            }
            let same =
                |other: &&Preset| (&other.settings, &other.values) == (&one.settings, &one.values);
            assert_eq!(presets[..place].iter().find(same), None, "{}", one.name);
        }
    }
}

/// So that one can be tried after the other without reaching for the volume. A single note stays far
/// below full scale. A chord that is played hard can still go beyond it.
#[test]
fn sounds_of_the_synthesizer_are_about_equally_loud() {
    let session = Session::new(SampleRate::new(HZ).expect("a valid rate"));
    // It is as loud as in *render*, and much faster.
    let session = session.with_profile(Profile::draft());
    for preset in Synthesizer::default().presets() {
        let name = &preset.name;
        // Where the waves begin follows from the id, unless it is fixed.
        let phase = preset.values.get(START_PHASE);
        let ids = if phase.is_ok_and(|phase| phase == StartPhase::Fixed) {
            1..=1
        } else {
            1..=8
        };
        let means = ids.map(|id| {
            let session = session.clone();
            let rig = Rig::<f32>::in_session::<Synthesizer>(session, Layout::stereo());
            // The slowest ones take some seconds to open.
            let rig = rig.play([(0, start(id, 48.0, 1.0))]).steps(5 * 1_500);
            let rig = rig.preset(&preset);
            let (peak, mean) = levels(&rig.run(&[]).sound);
            assert!(peak < -6.0, "{name}, note {id} has a peak of {peak} dB");
            let is_near = (-32.0..-18.0).contains(&mean);
            assert!(is_near, "{name}, note {id} has {mean} dB");
            mean
        });
        let means: Vec<_> = means.collect();
        let mean = means.iter().sum::<f64>() / number(means.len());
        assert!((-29.0..-20.0).contains(&mean), "{name} has {mean} dB");
    }
}

/// A note of the struck instrument as well, and as loud as in the synthesizer.
#[test]
fn sounds_of_the_struck_instrument_are_about_equally_loud() {
    for (name, rig) in rigs::<f32, Struck>() {
        let rig = rig.play([(0, start(1, 60.0, 1.0))]).steps(750);
        let (peak, mean) = levels(&rig.run(&[]).sound);
        assert!(peak < -6.0, "{name} has a peak of {peak} dB");
        assert!((-29.0..-20.0).contains(&mean), "{name} has {mean} dB");
    }
}

/// Long low tones that follow each other pile up, which a single note does not show.
#[test]
fn a_bass_line_of_the_struck_instrument_leaves_headroom() {
    let line = [
        33.0, 45.0, 43.0, 40.0, 36.0, 38.0, 41.0, 41.0, 45.0, 48.0, 45.0, 43.0, 36.0, 48.0, 43.0,
        40.0,
    ];
    // Each note is held until the next one.
    let note = |((from, key), id)| {
        let begin = (15_000 * from, start(id, key, 0.8));
        [begin, (15_000 * (from + 1), end(id))]
    };
    let notes: Vec<_> = (0_usize..).zip(line).zip(1..).flat_map(note).collect();
    for (name, rig) in rigs::<f32, Struck>() {
        let rig = rig.play(notes.clone()).steps(4_000);
        let loudest = loudest_moment(&rig.run(&[]).sound);
        assert!(loudest < -8.5, "{name} has {loudest} dB");
    }
}

#[test]
fn sounds_of_the_additive_instrument_are_about_equally_loud() {
    for (name, rig) in rigs::<f32, Additive>() {
        let seconds = 10;
        let rig = rig.play([(0, start(1, 60.0, 1.0))]).steps(seconds * 1_500);
        let (peak, mean) = levels(&rig.run(&[]).sound);
        assert!(peak < -3.0, "{name} has a peak of {peak} dB");
        assert!((-29.0..-20.0).contains(&mean), "{name} has {mean} dB");
    }
}

/// As loud as the others in the middle of what moves in them.
#[test]
fn sounds_of_tuned_noise_are_about_equally_loud() {
    for (name, rig) in rigs::<f32, TunedNoise>() {
        let rig = rig.play([(0, start(1, 60.0, 1.0))]).steps(60 * 1_500);
        let sound = rig.run(&[]).sound;
        // The slowest ones take some seconds to open.
        let late = sound.iter().flat_map(|channel| &channel[10 * 48_000..]);
        let power: f64 = late.map(|one| f64::from(one * one)).sum();
        let mean = db((power / number(2 * 50 * 48_000)).sqrt());
        let (peak, _) = levels(&sound);
        // Noise has rare peaks far above its level, and more so in gusts.
        assert!(peak < -3.0, "{name} has a peak of {peak} dB");
        assert!((-29.0..-20.0).contains(&mean), "{name} has {mean} dB");
    }
}

/// Checks the presets of a node that lasts, against how loud a [`Noise`] is by default, by the mean over so
/// many seconds with each of some seeds.
fn check_lasting<T: MakeNode<f32> + Default>(seconds: usize, range: Range<f64>) {
    let loud = |sound: &[Vec<f32>]| {
        let power: f64 = sound.iter().flatten().map(|one| f64::from(one * one)).sum();
        db((power / number(2 * sound[0].len())).sqrt())
    };
    let usual = loud(
        &Rig::<f32>::new::<Noise>(HZ, Layout::stereo())
            .steps(1_500)
            .run(&[])
            .sound,
    );
    let mut powers = [0.0; 3].map(|_| Vec::new());
    for (seed, powers) in (0..).zip(&mut powers) {
        for (name, rig) in rigs::<f32, T>() {
            let sound = rig.seed(seed).steps(seconds * 1_500).run(&[]).sound;
            let (peak, _) = levels(&sound);
            assert!(peak < 0.0, "{name} has a peak of {peak} dB");
            let course = sound[0].chunks_exact(12_000).map(|part| {
                let power: f64 = part.iter().map(|one| f64::from(one * one)).sum();
                0.5 * db(power / 12_000.0)
            });
            let course: Vec<_> = course.collect();
            let rises = course.windows(5).map(|second| second[4] - second[0]);
            let rise = rises.fold(0.0, math::max);
            assert!(rise < 25.0, "{name} startles by {rise} dB in a second");
            let gain = math::db_to_gain(loud(&sound));
            powers.push((name, gain * gain));
        }
    }
    for which in 0..powers[0].len() {
        let name = &powers[0][which].0;
        let mean = powers.iter().map(|powers| powers[which].1).sum::<f64>() / 3.0;
        let differs = 0.5 * db(mean) - usual;
        assert!(range.contains(&differs), "{name}: {differs} dB");
    }
}

/// In the mean over many gusts. The deeper they are, the lower it has to be for the strongest ones to stay
/// below full scale. Chance can leave out the strong ones for two minutes, but hardly in all three.
#[test]
fn sounds_of_noise_are_about_equally_loud() {
    check_lasting::<Noise>(120, -10.0..2.0);
}

/// Between two waves there is a pause, so the mean is far below the crests.
#[test]
fn sounds_of_the_surf_are_about_equally_loud() {
    check_lasting::<Surf>(120, -13.0..-6.0);
}

#[test]
fn sounds_of_running_water_are_about_equally_loud() {
    check_lasting::<Stream>(120, -10.0..-3.0);
}

/// What an application hears that mixes all pairs of microphones.
fn all_pairs(sound: &[Vec<f32>]) -> Vec<Vec<f32>> {
    let mut mix = sound[..2].to_vec();
    for pair in sound[2..].chunks(2) {
        for (mix, more) in mix.iter_mut().zip(pair) {
            mix.iter_mut()
                .zip(more)
                .for_each(|(mix, more)| *mix += more);
        }
    }
    mix
}

/// Low, middle and high keys count alike, as how long they ring differs most between them.
#[test]
fn sounds_of_the_piano_are_about_equally_loud() {
    let piano = Piano::default();
    let mean = |preset: &Preset| {
        let level = |lowest: f64| {
            let keys = [0.0, 7.0, 4.0, 12.0].map(|above| lowest + above);
            // Each is held until the next one.
            let note = |((from, key), id)| {
                let begin = (12_000 * from, start(id, key, 0.7));
                [begin, (12_000 * (from + 1), end(id))]
            };
            let notes = (0_usize..).zip(keys).zip(1..).flat_map(note);
            let rig = Rig::<f32>::new::<Piano>(HZ, Layout::stereo()).sharing(&piano);
            let rig = rig.preset(preset).play(notes).steps(2_000);
            levels(&all_pairs(&rig.run(&[]).sound)).1
        };
        [36.0, 60.0, 84.0].map(level).iter().sum::<f64>() / 3.0
    };
    let usual = mean(&Preset::new("", ""));
    for preset in piano.presets() {
        let differs = mean(&preset) - usual;
        // Lower than the usual one, for the room that hard chords need.
        assert!(
            (-3.8..-1.3).contains(&differs),
            "{}: {differs} dB",
            preset.name
        );
    }
}

/// As hard as it goes, again and again, while every string is free to ring along.
///
/// How late each hammer is depends on the number of its note, and so does how high the peak gets. So each sound is played
/// with several chances, among them some of the loudest, and with two chords, as each sound has others that are loud. A
/// rarer chance or another chord can still go slightly over.
#[test]
fn hard_chords_of_the_piano_stay_below_full_scale() {
    const LOW: [f64; 8] = [33.0, 45.0, 52.0, 57.0, 60.0, 64.0, 69.0, 76.0];
    const HIGH: [f64; 8] = [48.0, 57.0, 60.0, 64.0, 69.0, 72.0, 76.0, 81.0];
    let piano = Piano::default();
    for preset in piano.presets() {
        for (chord, first) in [(LOW, 12_345_u64), (HIGH, 886_941), (HIGH, 1_868_897)] {
            let strikes = (0..).zip((0..4).flat_map(|_| chord)).zip(first..);
            let strikes =
                strikes.map(|((place, key), id)| (24_000 * (place / 8), start(id, key, 1.0)));
            let rig = Rig::<f32>::new::<Piano>(HZ, Layout::stereo()).sharing(&piano);
            let rig = rig.preset(&preset).with(SUSTAIN_PEDAL, Ratio(1.0));
            let rig = rig.play(strikes.collect::<Vec<_>>());
            let (peak, _) = levels(&all_pairs(&rig.steps(3_600).run(&[]).sound));
            assert!(
                peak < 0.0,
                "{} has a peak of {peak} dB with notes from {first}",
                preset.name
            );
        }
    }
}

/// Each pair alone hears high keys about equally loud. Two that are mixed must not take one away from each other.
#[test]
fn two_pairs_of_a_piano_keep_every_key() {
    const EVERY: usize = 12_000;
    let piano = Piano::default();
    let has_two = |preset: &Preset| preset.settings.get(PAIRS) == Ok(2);
    for preset in piano.presets().into_iter().filter(has_two) {
        let notes = (0..38_usize).flat_map(|index| {
            let id = index as u64;
            let from = EVERY * index;
            [
                (from, start(id, 71.0 + number(index), 0.7)),
                (from + 9_600, end(id)),
            ]
        });
        let rig = Rig::<f32>::new::<Piano>(HZ, Layout::stereo()).sharing(&piano);
        let rig = rig.preset(&preset).with(DAMPING, Ratio(1.0));
        let mix = all_pairs(&rig.play(notes).steps(38 * EVERY / 32).run(&[]).sound);
        for (side, sound) in ["left", "right"].into_iter().zip(&mix) {
            let level = |index: usize| {
                let samples = sound[EVERY * index..].iter().take(9_600);
                let power = samples.map(|one| f64::from(one * one)).sum::<f64>();
                db(power.sqrt())
            };
            let heard: Vec<_> = (0..38).map(level).collect();
            for (key, near) in (72..).zip(heard.windows(3)) {
                let sticks_out = near[1] - f64::midpoint(near[0], near[2]);
                assert!(
                    sticks_out.abs() < 3.2,
                    "{}, {side}, key {key}: {sticks_out}",
                    preset.name
                );
            }
        }
    }
}

/// What is called mono is the same on both sides, to the bit.
#[test]
fn sounds_of_a_piano_in_mono_are_mono() {
    let piano = Piano::default();
    let in_mono = |preset: &Preset| preset.category == "mono";
    let presets: Vec<_> = piano.presets().into_iter().filter(in_mono).collect();
    assert_eq!(presets.len(), 2, "sounds in mono");
    for preset in presets {
        let keys = [33.0, 45.0, 60.0, 64.0, 69.0, 88.0, 101.0];
        let notes = (0_usize..)
            .zip(keys)
            .zip(1..)
            .flat_map(|((place, key), id)| {
                let from = 3_000 * place;
                [(from, start(id, key, 0.8)), (from + 9_000, end(id))]
            });
        let rig = Rig::<f32>::new::<Piano>(HZ, Layout::stereo()).sharing(&piano);
        let rig = rig.preset(&preset).with(SUSTAIN_PEDAL, Ratio(1.0));
        let sound = rig.play(notes).steps(1_500).run(&[]).sound;
        let [left, right] = [0, 1].map(|side| sound[side].iter().map(|one| one.to_bits()));
        assert!(left.eq(right), "{}", preset.name);
        assert!(levels(&sound).0 > -40.0, "{} is silent", preset.name);
    }
}

/// In one beat for all, with a drum on every eighth and room below full scale.
#[test]
fn kits_are_about_equally_loud() {
    // Each with the eighth at which it is struck.
    let beat = [
        (0, 49.0),
        (0, 36.0),
        (2, 38.0),
        (3, 36.0),
        (4, 36.0),
        (4, 51.0),
        (5, 50.0),
        (6, 38.0),
        (6, 41.0),
        (7, 46.0),
    ];
    let hits = beat
        .into_iter()
        .chain((0..8).map(|eighth| (eighth, 42.0)))
        .zip(1..)
        .map(|((eighth, key), id)| (12_000 * eighth, start(id, key, 0.8)));
    let hits: Vec<_> = hits.collect();
    for (name, rig) in rigs::<f32, Drums>() {
        let rig = rig.play(hits.clone()).steps(3_000);
        let (peak, mean) = levels(&rig.run(&[]).sound);
        assert!(peak < 0.0, "{name} has a peak of {peak} dB");
        assert!((-28.0..-19.0).contains(&mean), "{name} has {mean} dB");
    }
}

/// A second of these keys, each with the sample at which it is struck.
fn strike(kit: &Preset, notes: &[(usize, f64)]) -> Vec<Vec<f32>> {
    let hits = notes.iter().zip(1..);
    let hits = hits.map(|((from, key), id)| (*from, start(id, *key, 0.8)));
    let rig = Rig::<f32>::new::<Drums>(HZ, Layout::stereo()).preset(kit);
    rig.play(hits).steps(750).run(&[]).sound
}

/// Among 47 keys, nobody would miss one that is silent by mistake.
#[test]
fn every_key_of_a_kit_is_heard() {
    for kit in Drums.presets() {
        let is_silent = |key: &u32| levels(&strike(&kit, &[(0, f64::from(*key))])).1 < -60.0;
        let silent: Vec<_> = (35..=81).filter(is_silent).collect();
        // It has nothing but the cymbals of a set, and says so.
        let first = if kit.id == "only-cymbals" { 60 } else { 82 };
        let expected: Vec<_> = (first..=81).collect();
        assert_eq!(silent, expected, "{}", kit.name);
    }
}

/// Sounds bring their choke groups along, so the two could come to stop each other.
#[test]
fn a_crash_rings_on_under_the_hi_hat() {
    let power = |sound: &[Vec<f32>]| -> f64 {
        let late = sound.iter().flat_map(|channel| &channel[14_400..]);
        late.map(|one| f64::from(one * one)).sum()
    };
    for kit in Drums.presets() {
        for crash in [49.0, 57.0] {
            let alone = power(&strike(&kit, &[(0, crash)]));
            let both = power(&strike(&kit, &[(0, crash), (4_800, 42.0)]));
            assert!(both > 0.8 * alone, "{}: {both} of {alone}", kit.name);
        }
    }
}

/// Without the numbers it would be a sine, and nothing would say so.
#[test]
fn an_own_wave_comes_with_its_numbers() {
    for preset in Synthesizer::default().presets() {
        let wave = |which| preset.values.get(WAVE.at(which));
        let has_own = (0..2).any(|which| wave(which).is_ok_and(|wave| wave == Waveform::Own));
        assert_eq!(
            has_own,
            preset.settings.get(OWN_WAVE).is_ok(),
            "{}",
            preset.name
        );
    }
}

/// Without partials an own material would be silent. With those of the setting it is the default, and another
/// one would leave any of them unused.
#[test]
fn own_partials_come_with_their_numbers() {
    for preset in Struck.presets() {
        let material = preset.values.get(MATERIAL).ok();
        let has_moving = preset.values.get(PARTIAL_LEVEL).is_ok();
        let is_right = if preset.settings.get(PARTIALS).is_ok() {
            material.is_none()
        } else {
            has_moving == (material == Some(Material::Own))
        };
        assert!(is_right, "{}: {material:?}", preset.name);
    }
}

/// Else it would follow the sound itself.
#[test]
fn a_preset_for_a_sidechain_does_nothing_while_that_is_silent() {
    fn check<T: MakeNode<f32> + Default>() -> usize {
        let sound = vec![
            pad(HZ, 48_000)
                .iter()
                .map(|one| f32::from_f64(*one))
                .collect();
            2
        ];
        let silence = vec![vec![0.0; 48_000]; 2];
        let presets = T::default().presets().into_iter();
        let presets = presets.filter(|preset| preset.category == "sidechain");
        let check = |preset: Preset| {
            let rig = Rig::new::<T>(HZ, Layout::stereo()).preset(&preset);
            let heard = rig.run(&[&sound, &silence]);
            assert!(heard.sound == sound, "{} changes it", preset.name);
        };
        presets.map(check).count()
    }
    assert_eq!(check::<Equalizer>() + check::<Compressor>(), 2);
}

/// Behind a send, the sound as it came would be there twice. In its place, it would be gone.
#[test]
fn only_inserts_give_the_sound_itself() {
    fn check<T: NodeType + Default>(mix: Key<Ratio>) {
        for preset in T::default().presets() {
            let has_mix = preset.values.get(mix).is_ok();
            assert_eq!(has_mix, preset.category == "insert", "{}", preset.name);
        }
    }
    check::<Reverb>(reverb::MIX);
    check::<Delay>(delay::MIX);
}

/// For a sound with peaks of 10 dB below full scale, at the sidechain as well.
#[test]
fn effects_give_a_sound_on_below_full_scale() {
    fn check<T: MakeNode<f32> + Default>() {
        // The slowest echo comes after two seconds.
        let sound = pad(HZ, 3 * 48_000);
        let channel: Vec<_> = sound.iter().map(|one| f32::from_f64(0.5 * one)).collect();
        let sound = vec![channel.clone(), channel];
        let (_, before) = levels(&sound);
        for (name, rig) in rigs::<f32, T>() {
            let inputs = vec![&sound[..]; rig.inputs().len()];
            let (peak, mean) = levels(&rig.run(&inputs).sound);
            assert!(peak < 0.0, "{name} has a peak of {peak} dB");
            // The most is a room that rings at a held tone, and the least a telephone without lows.
            let change = mean - before;
            assert!((-20.0..10.0).contains(&change), "{name}: {change} dB");
        }
    }
    check::<Reverb>();
    check::<Delay>();
    check::<Equalizer>();
    check::<Compressor>();
    check::<Saturation>();
    check::<Limiter>();
}
