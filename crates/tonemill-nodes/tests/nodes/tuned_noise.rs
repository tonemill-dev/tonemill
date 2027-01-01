//! Tuned noise: where its bands lie and how wide they are, that nothing but the level is a volume, and
//! which bands give way.

use tonemill_core::parameter::{Key, ParameterType};
use tonemill_core::unit::{Decibels, Hertz, Octaves, Ratio, Seconds, Semitones};
use tonemill_core::{Layout, NoteAction, NoteChange, Pitch, math};
use tonemill_nodes::tuned_noise::{
    ATTACK, BAND_LEVEL, BAND_TUNING, BANDWIDTH, GUSTS, HIGH_CUT, HISS, LEVEL, MOVEMENT,
    MOVEMENT_TIME, PRESSURE_TO_LEVEL, RELEASE, RINGING, TIMBRE_TO_HIGH_CUT, TunedNoise,
    VELOCITY_TO_LEVEL, VOICES, WIDTH,
};

use crate::every_instrument::{amount, change, end, start};
use crate::measure::{Powers, likeness, lines, tick};
use crate::rig::{NODE, Rig};
use crate::support::{db, number};

const HZ: u32 = 48_000;
const SILENCE: Decibels = Decibels(f64::NEG_INFINITY);

/// Four bands of air that stand still.
fn still(hz: u32) -> Rig<f64> {
    Rig::new::<TunedNoise>(hz, Layout::stereo())
        .with(MOVEMENT, Ratio(0.0))
        .with(HIGH_CUT, Hertz(40_000.0))
        .with(ATTACK, Seconds(0.001))
}

/// The same with a single band, which lies on the note.
fn plain(hz: u32) -> Rig<f64> {
    (1..4).fold(still(hz), |rig, band| {
        rig.with(BAND_LEVEL.at(band), SILENCE)
    })
}

fn held(notes: &[(f64, f64)]) -> Vec<(usize, NoteAction)> {
    let notes = notes.iter().zip(1..);
    notes
        .map(|((pitch, velocity), id)| (0, start(id, *pitch, *velocity)))
        .collect()
}

/// Left and right for so many seconds, after one in which everything comes.
fn heard(rig: Rig<f64>, seconds: usize) -> [Vec<f64>; 2] {
    let second = rig.hz() as usize;
    let steps = ((1 + seconds) * second).div_ceil(rig.step());
    let sound = rig.steps(steps).run(&[]).sound;
    let sound = sound.into_iter();
    let sides = sound.map(|channel| channel[second..(1 + seconds) * second].to_vec());
    let sides = sides.collect::<Vec<_>>().try_into();
    sides.expect("stereo")
}

fn left(rig: Rig<f64>, seconds: usize) -> Vec<f64> {
    let [left, _] = heard(rig, seconds);
    left
}

/// The mean level in decibels.
fn mean(sound: &[f64]) -> f64 {
    db((sound.iter().map(|one| one * one).sum::<f64>() / number(sound.len())).sqrt())
}

fn hertz(pitch: f64) -> f64 {
    Pitch::new(pitch).expect("in range").hertz()
}

/// By how many decibels a band that is so wide falls so far from its middle.
fn falls(wide: f64, away: f64) -> f64 {
    let part = 2.0 * away / wide;
    -db(1.0 + part * part)
}

#[test]
fn a_band_lies_on_its_pitch_and_is_as_wide_as_asked_at_every_rate() {
    for hz in [8_000, 44_100, 48_000, 192_000] {
        for (tuning, wide) in [(0.0, 100.0), (0.0, 300.0), (12.0, 150.0)] {
            let rig = plain(hz)
                .with(BAND_TUNING.at(0), Semitones(tuning))
                .with(BANDWIDTH, Hertz(wide))
                .play(held(&[(88.0, 1.0)]));
            let sound = left(rig, 20);
            let middle = hertz(88.0 + tuning);
            let around = |away: f64| {
                let lines = lines(&sound, hz, [middle + away - 8.0, middle + away + 8.0]);
                0.5 * db(lines.iter().sum::<f64>() / number(lines.len()))
            };
            for part in [-2.0, -1.0, -0.5, 0.5, 1.0, 2.0] {
                let away = part * wide;
                let wrong = around(away) - around(0.0) - falls(wide, away);
                assert!(
                    wrong.abs() < 2.0,
                    "{tuning}, {wide} wide at {hz}, {away} Hz away: {wrong} dB"
                );
            }
        }
    }
}

/// Where lines between the values of the noise would show, if it had too few of them.
#[test]
fn far_from_a_band_there_is_no_more_than_belongs_to_it() {
    for hz in [44_100, 192_000] {
        let sound = left(plain(hz).play(held(&[(69.0, 1.0)])), 20);
        let powers = Powers::new(&sound, hz);
        let middle = powers.density([430.0, 450.0]);
        for low in [1_000.0, 1_700.0, 3_000.0, 10_000.0] {
            let away = powers.density([low, 1.3 * low]) - middle;
            let most = math::max(falls(70.0, low - 440.0) + 1.0, -90.0);
            assert!(away < most, "{low} Hz at {hz}: {away} dB");
        }
    }
}

/// The share of the power that lies within so many hertz of a pitch.
fn within(sound: &[f64], middle: f64, away: f64) -> f64 {
    let power = |ends| -> f64 { lines(sound, HZ, ends).iter().sum() };
    power([middle - away, middle + away]) / power([20.0, 20_000.0])
}

#[test]
fn ringing_makes_a_tone_of_a_band_and_stays_in_tune() {
    let share = |ringing| {
        let rig = plain(HZ)
            .with(RINGING, Ratio(ringing))
            .play(held(&[(69.0, 1.0)]));
        within(&left(rig, 22), 440.0, 1.0)
    };
    let [air, half, rings] = [0.0, 0.5, 1.0].map(share);
    assert!(rings > 0.95, "{rings}");
    // Both have the same power there.
    assert!((0.35..0.65).contains(&half), "{half}");
    assert!(air < 0.05, "{air}");
}

/// Most of the power of what rings lies within its width of 0.3 Hz.
#[test]
fn what_rings_is_as_narrow_at_every_rate() {
    for hz in [8_000, 48_000, 96_000] {
        let share = |seed| {
            let rig = plain(hz).with(RINGING, Ratio(1.0)).seed(seed);
            let sound = left(rig.play(held(&[(69.0, 1.0)])), 40);
            let power = |away: f64| -> f64 {
                let ends = [440.0 - away, 440.0 + away];
                lines(&sound, hz, ends).iter().sum()
            };
            power(0.15) / power(20.0)
        };
        let share = (0..8).map(share).sum::<f64>() / 8.0;
        assert!((0.5..0.88).contains(&share), "{share} at {hz}");
    }
}

/// Each of these would be a volume as well, if nothing made up for it.
#[test]
fn only_the_level_and_the_player_change_how_loud_a_note_is() {
    type Change = fn(Rig<f64>) -> Rig<f64>;
    let changes: [(&str, Change); 10] = [
        ("one band", |rig| {
            (1..4).fold(rig, |rig, band| rig.with(BAND_LEVEL.at(band), SILENCE))
        }),
        ("quiet bands", |rig| {
            (0..4).fold(rig, |rig, band| {
                rig.with(BAND_LEVEL.at(band), Decibels(-40.0))
            })
        }),
        ("dark", |rig| rig.with(HIGH_CUT, Hertz(100.0))),
        ("wide bands", |rig| rig.with(BANDWIDTH, Hertz(500.0))),
        ("half ringing", |rig| rig.with(RINGING, Ratio(0.5))),
        ("ringing", |rig| rig.with(RINGING, Ratio(1.0))),
        ("movement", |rig| {
            rig.with(MOVEMENT, Ratio(1.0))
                .with(MOVEMENT_TIME, Seconds(1.0))
        }),
        ("gusts", |rig| {
            rig.with(GUSTS, Ratio(1.0))
                .with(MOVEMENT_TIME, Seconds(1.0))
        }),
        ("in the middle", |rig| rig.with(WIDTH, Ratio(0.0))),
        ("all around", |rig| rig.with(WIDTH, Ratio(1.0))),
    ];
    // Between 200 Hz and 3 kHz the ear hears all pitches about equally well, so the power says how loud it
    // is.
    let level = |rig: Rig<f64>| mean(&heard(rig.play(held(&[(64.0, 1.0)])), 120).concat());
    let usual = level(still(HZ));
    for (name, change) in changes {
        let away = level(change(still(HZ))) - usual;
        assert!(away.abs() < 1.5, "{name}: {away} dB");
    }
    let softer = level(still(HZ).with(LEVEL, Decibels(-20.0))) - usual;
    assert!((softer + 20.0).abs() < 1e-6, "{softer} dB");
}

#[test]
fn a_chord_is_as_loud_as_one_note() {
    let level = |notes: &[(f64, f64)]| mean(&left(still(HZ).play(held(notes)), 30));
    let one = level(&[(60.0, 1.0)]);
    let chord = level(&[(60.0, 1.0), (64.0, 1.0), (67.0, 1.0), (70.0, 1.0)]);
    assert!((chord - one).abs() < 1.0, "{} dB", chord - one);
    // A soft note beside a loud one takes next to nothing from it.
    let beside = level(&[(60.0, 1.0), (67.0, 0.0)]);
    assert!((beside - one).abs() < 1.0, "{} dB", beside - one);
}

/// How strong a sound is around a pitch, in decibels.
fn around(sound: &[f64], pitch: f64) -> f64 {
    let middle = hertz(pitch);
    let lines = lines(sound, HZ, [middle - 3.0, middle + 3.0]);
    0.5 * db(lines.iter().sum())
}

/// Two tones a semitone apart in the middle of the keys beat about 15 times in a second.
#[test]
fn the_weaker_of_two_ringing_bands_that_would_beat_gives_way() {
    let step = plain(HZ).step();
    let sound = |ringing, notes: Vec<(usize, NoteAction)>| {
        let rig = plain(HZ)
            .with(RINGING, Ratio(ringing))
            .with(RELEASE, Seconds(0.1));
        left(rig.play(notes), 30)
    };
    let apart = |sound: &[f64]| around(sound, 58.0) - around(sound, 57.0);

    let equal = apart(&sound(1.0, held(&[(57.0, 0.8), (58.0, 0.8)])));
    assert!(equal < -30.0, "the lower one stays: {equal} dB");
    let softer = apart(&sound(1.0, held(&[(57.0, 0.7), (58.0, 0.8)])));
    assert!(softer > 30.0, "the stronger one stays: {softer} dB");
    let third = around(&sound(1.0, held(&[(57.0, 0.8), (60.0, 0.8)])), 60.0)
        - around(&sound(1.0, held(&[(60.0, 0.8)])), 60.0);
    assert!(third > -8.0, "a third leaves both: {third} dB");
    let air = apart(&sound(0.0, held(&[(57.0, 0.8), (58.0, 0.8)])));
    assert!(air.abs() < 6.0, "air trembles anyway: {air} dB");

    let mut notes = held(&[(57.0, 0.8), (58.0, 0.8)]);
    notes.push((3_000 * step, end(1)));
    let after = sound(1.0, notes);
    let later = around(&after[7 * HZ as usize..], 58.0) - around(&after[..HZ as usize], 58.0);
    assert!(
        later > 20.0,
        "it comes back once it is alone: {later} dB more"
    );
}

/// The mean level of so many samples of a sound that differs by chance.
fn usual(sound: impl Fn(u64) -> Vec<f64>, samples: std::ops::Range<usize>) -> f64 {
    mean(
        &(0..40)
            .flat_map(|seed| sound(seed)[samples.clone()].to_vec())
            .collect::<Vec<_>>(),
    )
}

/// The one that it takes the place of is gone long before anything could beat.
#[test]
fn a_note_has_all_of_its_bands_when_it_takes_the_place_of_another_one() {
    let level = |notes: Vec<(usize, NoteAction)>| {
        let sound = |seed| {
            let rig = plain(HZ)
                .set(VOICES, 1)
                .with(RINGING, Ratio(1.0))
                .seed(seed)
                .steps(300);
            rig.play(notes.clone()).run(&[]).sound.swap_remove(0)
        };
        usual(sound, 5_600..9_600)
    };
    let alone = level(vec![(3_200, start(2, 58.0, 0.8))]);
    let after = level(vec![(0, start(1, 57.0, 0.8)), (3_200, start(2, 58.0, 0.8))]);
    assert!((after - alone).abs() < 2.0, "{after} dB, alone {alone}");
}

/// A stronger one that takes seconds to come leaves the one that sounds alone at first.
/// So many that not each of them leads to a look for bands that would beat.
#[test]
fn bands_also_give_way_among_many_notes_that_start_close_together() {
    let pitches = [40.0, 45.0, 50.0, 64.0, 69.0, 74.0, 57.0, 58.0];
    let notes = (0..).zip(pitches).map(|(place, pitch)| {
        let sample = usize::try_from(place).expect("few");
        (sample, start(place, pitch, 0.8))
    });
    let rig = plain(HZ).with(RINGING, Ratio(1.0)).play(notes);
    let sound = &left(rig, 30)[8 * HZ as usize..];
    let apart = around(sound, 58.0) - around(sound, 57.0);
    assert!(apart < -30.0, "{apart} dB");
}

#[test]
fn a_slow_note_takes_no_band_away_before_it_is_heard() {
    let level = |notes: Vec<(usize, NoteAction)>| {
        let sound = |seed| {
            let rig = plain(HZ)
                .with(ATTACK, Seconds(20.0))
                .with(RINGING, Ratio(1.0))
                .seed(seed);
            left(rig.play(notes.clone()), 24)
        };
        let sounds: Vec<_> = (0..6)
            .map(|seed| around(&sound(seed)[20 * HZ as usize..], 57.0))
            .collect();
        sounds.iter().sum::<f64>() / number(sounds.len())
    };
    let first = start(1, 57.0, 0.8);
    let alone = level(vec![(0, first)]);
    let beside = level(vec![(0, first), (20 * HZ as usize, start(2, 58.0, 0.9))]);
    assert!((beside - alone).abs() < 1.0, "{beside} dB, alone {alone}");
}

/// How strong both of these notes are, each between two moments in seconds, on average over many seeds.
fn both(
    make: impl Fn() -> Rig<f64>,
    notes: &[(usize, NoteAction)],
    pitches: [f64; 2],
    [from, to]: [usize; 2],
) -> [f64; 2] {
    let seeds = 0..12;
    let count = number(seeds.end);
    let sums = seeds.fold([0.0; 2], |sums, seed| {
        let sound = left(make().seed(seed as u64).play(notes.to_vec()), to);
        let part = &sound[from * HZ as usize..];
        std::array::from_fn(|at| sums[at] + around(part, pitches[at]))
    });
    sums.map(|sum| sum / count)
}

/// Its neighbour below is as strong at that moment, but goes.
#[test]
fn a_note_does_not_give_way_to_one_that_has_ended() {
    let ringing = || {
        plain(HZ)
            .with(RINGING, Ratio(1.0))
            .with(RELEASE, Seconds(40.0))
    };
    let at = HZ as usize;
    let level = |notes: &[(usize, NoteAction)]| both(ringing, notes, [57.0, 58.0], [0, 2]);
    let [_, alone] = level(&[(at, start(2, 58.0, 0.8))]);
    let [_, after] = level(&[
        (0, start(1, 57.0, 0.8)),
        (at, end(1)),
        (at, start(2, 58.0, 0.8)),
    ]);
    assert!((after - alone).abs() < 2.0, "{after} dB, alone {alone}");
}

/// Otherwise both would tremble at the end after all. What is heard is the stronger note and nothing else, although the
/// other one alone would still sound.
#[test]
fn a_band_that_has_given_way_stays_away_while_its_note_fades() {
    let notes = [
        (0, start(1, 57.0, 1.0)),
        (0, start(2, 58.0, 0.8)),
        (HZ as usize, end(2)),
    ];
    for seed in 0..3 {
        let late = |notes: &[(usize, NoteAction)]| {
            let rig = plain(HZ)
                .with(RINGING, Ratio(1.0))
                .with(RELEASE, Seconds(60.0))
                .seed(seed);
            left(rig.play(notes.to_vec()), 40).split_off(36 * HZ as usize)
        };
        let [both, stronger, weaker] = [&notes[..], &notes[..1], &notes[1..]].map(late);
        let added: Vec<_> = both.iter().zip(&stronger).map(|(a, b)| a - b).collect();
        let (added, alone) = (mean(&added), mean(&weaker));
        assert!(alone > -80.0, "seed {seed}: {alone} dB alone");
        assert!(
            added < alone - 60.0,
            "seed {seed}: {added} dB, alone {alone}"
        );
    }
}

/// The high cut makes the upper note the weaker one, though its band has the higher level.
#[test]
fn what_is_heard_decides_which_band_gives_way() {
    let dark = || {
        plain(HZ)
            .with(RINGING, Ratio(1.0))
            .with(HIGH_CUT, Hertz(100.0))
            .with(BAND_LEVEL.at(0), Decibels(-6.0))
            .with(BAND_LEVEL.at(1), Decibels(0.0))
    };
    // The octave of the lower note lies a semitone above the upper one.
    let notes = held(&[(57.0, 1.0), (46.0, 1.0)]);
    let [note, octave] = both(dark, &notes, [57.0, 58.0], [4, 14]);
    assert!(note > octave + 30.0, "{note} dB, {octave} dB");
}

#[test]
fn notes_whose_bands_give_way_take_nothing_from_the_others() {
    let level = |notes: &[(f64, f64)]| {
        let sound = |seed| {
            let rig = plain(HZ).with(RINGING, Ratio(1.0)).seed(seed);
            left(rig.play(held(notes)), 12)
        };
        usual(sound, 4 * HZ as usize..12 * HZ as usize)
    };
    let one = level(&[(57.0, 1.0)]);
    let cluster = level(&[
        (57.0, 1.0),
        (57.3, 1.0),
        (57.6, 1.0),
        (57.9, 1.0),
        (58.2, 1.0),
    ]);
    assert!((cluster - one).abs() < 1.5, "{cluster} dB, one {one}");
}

#[test]
fn a_chord_begins_no_louder_than_it_goes_on() {
    let notes: Vec<_> = (0..8)
        .map(|note| (f64::from(note).mul_add(5.0, 40.0), 1.0))
        .collect();
    let sound = |seed| {
        let rig = still(HZ).seed(seed).steps(600).play(held(&notes));
        rig.run(&[]).sound.swap_remove(0)
    };
    let begin = usual(sound, 48..240) - usual(sound, 9_600..19_200);
    assert!(begin.abs() < 1.5, "{begin} dB more");
}

#[test]
fn nothing_of_a_chord_is_left_after_a_silence() {
    let sound = |chord: Vec<(usize, NoteAction)>| {
        let rig = still(HZ)
            .with(RELEASE, Seconds(0.05))
            .with(HISS, Decibels(-6.0))
            .with(MOVEMENT, Ratio(1.0))
            .with(MOVEMENT_TIME, Seconds(1.0));
        let last = 9_600;
        let notes = chord.into_iter().chain([(last, start(9, 64.0, 1.0))]);
        let sound = rig.steps(600).play(notes).run(&[]).sound;
        sound[0][last..].to_vec()
    };
    let chord = (1..9).flat_map(|id| {
        let note = start(
            id,
            40.0 + 4.0 * number(usize::try_from(id).expect("small")),
            1.0,
        );
        [(0, note), (2_400, end(id))]
    });
    assert_eq!(sound(chord.collect()), sound(Vec::new()));
}

#[test]
fn a_hiss_begins_after_a_silence_with_the_values_of_that_moment() {
    let last = 9_600;
    let hissing = |hiss, cut, width| {
        plain(HZ)
            .with(RELEASE, Seconds(0.05))
            .with(HISS, Decibels(hiss))
            .with(HIGH_CUT, Hertz(cut))
            .with(WIDTH, Ratio(width))
            .steps(600)
    };
    let note = start(9, 64.0, 1.0);
    let moved =
        hissing(0.0, 300.0, 0.0).play([(0, start(1, 45.0, 1.0)), (2_400, end(1)), (last, note)]);
    let step = last / moved.step() - 50;
    let moved = moved.run_with(&[], |at, time, control| {
        if at == step {
            control
                .send_value(NODE, HISS, time, Decibels(-12.0))
                .expect("room");
            control
                .send_value(NODE, HIGH_CUT, time, Hertz(8_000.0))
                .expect("room");
            control
                .send_value(NODE, WIDTH, time, Ratio(1.0))
                .expect("room");
        }
    });
    let usual = hissing(-12.0, 8_000.0, 1.0).play([(last, note)]).run(&[]);
    for (moved, usual) in moved.sound.iter().zip(&usual.sound) {
        assert_eq!(moved[last..], usual[last..]);
    }
}

#[test]
fn the_hiss_is_the_same_for_all_notes_and_falls_above_the_high_cut() {
    for hz in [44_100, 192_000] {
        for (pitch, cut) in [(45.0, 1_000.0), (69.0, 1_000.0), (45.0, 4_000.0)] {
            let sound = left(
                plain(hz)
                    .with(HIGH_CUT, Hertz(cut))
                    .with(HISS, Decibels(-20.0))
                    .play(held(&[(pitch, 1.0), (pitch - 12.0, 0.8)])),
                10,
            );
            let powers = Powers::new(&sound, hz);
            // White noise behind such a cut is as loud as a wall that is 1.11 times as high lets through.
            let even = -20.0 + db(0.06) - 0.5 * db(1.11 * cut);
            for octaves in [0.0, 1.0, 2.0] {
                let middle = cut * math::exp2(octaves);
                let level = powers.density([0.95 * middle, 1.05 * middle]);
                let wrong = level - (even - 0.5 * db(1.0 + math::exp2(4.0 * octaves)));
                assert!(wrong.abs() < 1.5, "{pitch}, {cut} Hz at {hz}: {wrong} dB");
            }
        }
    }
}

#[test]
fn the_hiss_comes_and_goes_with_the_notes_and_leaves_them_as_loud() {
    let loud = |hiss: Decibels, width: f64| {
        let rig = plain(HZ)
            .with(HISS, hiss)
            .with(HIGH_CUT, Hertz(10_000.0))
            .with(WIDTH, Ratio(width));
        mean(&left(rig.play(held(&[(81.0, 1.0)])), 10))
    };
    for width in [0.0, 1.0] {
        let louder = loud(Decibels(0.0), width) - loud(SILENCE, width);
        assert!(louder.abs() < 0.5, "{width}: {louder} dB");
    }

    // The bands lie far below what is measured here.
    let rig = plain(HZ)
        .with(HISS, Decibels(0.0))
        .with(RELEASE, Seconds(1.0))
        .with(HIGH_CUT, Hertz(10_000.0))
        .play(vec![(0, start(1, 45.0, 1.0)), (96_000, end(1))]);
    let sound = left(rig, 5);
    let level = |from: usize| {
        let powers = Powers::new(&sound[from..from + 16_384], HZ);
        powers.density([5_000.0, 8_000.0])
    };
    // The note ends after a second.
    let [held, soon, later] = [24_000, 52_800, 72_000].map(level);
    assert!((soon - later - 24.0).abs() < 2.0, "{soon}, {later}");
    assert!(held - soon > 6.0, "{held}, {soon}");
    assert!(sound[200_000..].iter().all(|one| *one == 0.0));
}

#[test]
fn the_width_sets_left_and_right_apart() {
    let like = |width| {
        let rig = plain(HZ)
            .with(WIDTH, Ratio(width))
            .play(held(&[(69.0, 1.0)]));
        let [left, right] = heard(rig, 60);
        likeness(&left, &right)
    };
    assert!(like(0.0) > 0.999_999);
    let half = like(0.5);
    assert!((half - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.05);
    assert!(like(1.0).abs() < 0.08);
}

/// How far the level of half seconds goes up and down, in decibels.
fn range(sound: &[f64]) -> f64 {
    let levels = sound.chunks_exact(HZ as usize / 2).map(mean);
    let ends = levels.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], level| {
        [math::min(low, level), math::max(high, level)]
    });
    ends[1] - ends[0]
}

#[test]
fn bands_swell_by_themselves_and_gusts_go_through_all_notes() {
    let moved = |key: Key<Ratio>, depth, notes: &[(f64, f64)]| {
        let rig = plain(HZ)
            // Wide noise is steady enough for the swells to stand out.
            .with(BANDWIDTH, Hertz(500.0))
            .with(key, Ratio(depth))
            .with(MOVEMENT_TIME, Seconds(8.0));
        left(rig.play(held(notes)), 30)
    };
    let one = [(76.0, 1.0)];
    let usual = range(&moved(MOVEMENT, 0.0, &one));
    assert!(usual < 3.0, "{usual}");
    for key in [MOVEMENT, GUSTS] {
        let far = range(&moved(key, 1.0, &one));
        assert!(far > usual + 6.0, "{}: {far} after {usual}", key.name());
    }
    // How the levels of two notes go up and down together.
    let together = |key| {
        let sound = moved(key, 1.0, &[(76.0, 1.0), (100.0, 1.0)]);
        let course = |ends: [f64; 2]| -> Vec<f64> {
            let parts = sound.chunks_exact(1 << 15);
            let levels = parts.map(|part| {
                let power: f64 = lines(part, HZ, ends).iter().sum();
                power.sqrt()
            });
            let levels: Vec<_> = levels.collect();
            let mean = levels.iter().sum::<f64>() / number(levels.len());
            levels.iter().map(|level| level - mean).collect()
        };
        likeness(&course([400.0, 1_000.0]), &course([2_300.0, 3_000.0]))
    };
    let [movement, gusts] = [MOVEMENT, GUSTS].map(together);
    assert!(gusts > 0.8, "{gusts}");
    assert!(movement < 0.6, "{movement}");
}

/// The levels of two bands of one note.
#[test]
fn a_gust_takes_each_band_at_its_own_time() {
    let sound = left(
        still(HZ)
            .with(BANDWIDTH, Hertz(300.0))
            .with(GUSTS, Ratio(1.0))
            .with(MOVEMENT_TIME, Seconds(8.0))
            .play(held(&[(76.0, 1.0)])),
        30,
    );
    let course = |ends| {
        let parts = sound.chunks_exact(1 << 15);
        let levels: Vec<f64> = parts
            .map(|part| lines(part, HZ, ends).iter().sum::<f64>().sqrt())
            .collect();
        let mean = levels.iter().sum::<f64>() / number(levels.len());
        levels.iter().map(|level| level - mean).collect::<Vec<_>>()
    };
    let like = likeness(&course([500.0, 800.0]), &course([1_100.0, 1_500.0]));
    assert!(like < 0.7, "{like}");
}

#[test]
fn a_note_comes_and_goes_in_the_times_that_are_asked_for() {
    let at = |samples: usize| {
        let sound = |seed| {
            let rig = plain(HZ)
                .with(BANDWIDTH, Hertz(500.0))
                .with(ATTACK, Seconds(1.0))
                .with(RELEASE, Seconds(2.0))
                .seed(seed)
                .steps(4_600);
            let notes = [(0, start(1, 81.0, 1.0)), (96_000, end(1))];
            rig.play(notes).run(&[]).sound.swap_remove(0)
        };
        usual(sound, samples - 480..samples + 480)
    };
    let full = at(72_000);
    let early = at(4_800) - full;
    assert!((-17.0..-13.0).contains(&early), "{early} dB after a tenth");
    let almost = at(43_200) - full;
    assert!(almost > -1.5, "{almost} dB after nine tenths");
    let half = at(96_000 + 48_000) - full;
    assert!(
        (half + 30.0).abs() < 1.5,
        "{half} dB after half of the release"
    );
}

/// How often it goes through its middle tells how fast it is.
#[test]
fn movement_takes_its_time() {
    let turns = |time| {
        let rig = plain(HZ)
            .with(BANDWIDTH, Hertz(500.0))
            .with(MOVEMENT, Ratio(1.0))
            .with(MOVEMENT_TIME, Seconds(time));
        let sound = left(rig.play(held(&[(88.0, 1.0)])), 60);
        let levels: Vec<_> = sound.chunks_exact(HZ as usize / 2).map(mean).collect();
        let middle = mean(&sound) - 1.0;
        let sides = levels.windows(2);
        sides
            .filter(|ends| (ends[0] > middle) != (ends[1] > middle))
            .count()
    };
    let [slow, fast] = [30.0, 5.0].map(turns);
    assert!((2..8).contains(&slow), "{slow}");
    assert!((16..36).contains(&fast), "{fast}");
}

/// Around a low note, a wide one would rumble.
#[test]
fn no_band_is_wider_than_its_pitch() {
    let rig = plain(HZ)
        .with(BANDWIDTH, Hertz(500.0))
        .play(held(&[(45.0, 1.0)]));
    let powers = Powers::new(&left(rig, 60), HZ);
    let away = powers.density([200.0, 240.0]) - powers.density([100.0, 120.0]);
    let wanted = falls(110.0, 110.0);
    assert!((away - wanted).abs() < 1.5, "{away} dB, not {wanted}");
}

#[test]
fn the_player_changes_level_colour_and_pitch() {
    let play = |rig: Rig<f64>, velocity, to: Option<NoteChange>| {
        let mut notes = held(&[(69.0, velocity)]);
        notes.extend(to.map(|to| (1, change(1, to))));
        left(rig.play(notes), 30)
    };
    let usual = mean(&play(plain(HZ), 1.0, None));
    let away = |rig, velocity, to| mean(&play(rig, velocity, to)) - usual;

    let soft = away(plain(HZ).with(VELOCITY_TO_LEVEL, Decibels(12.0)), 0.5, None);
    assert!((soft + 6.0).abs() < 1e-6, "{soft} dB");
    let pressed = NoteChange::Pressure(amount(0.5));
    let pressed = away(
        plain(HZ).with(PRESSURE_TO_LEVEL, Decibels(12.0)),
        1.0,
        Some(pressed),
    );
    assert!((pressed - 6.0).abs() < 0.01, "{pressed} dB");

    let bright = |timbre| {
        let rig = still(HZ)
            .with(HIGH_CUT, Hertz(1_000.0))
            .with(TIMBRE_TO_HIGH_CUT, Octaves(2.0));
        let sound = play(rig, 1.0, Some(NoteChange::Timbre(amount(timbre))));
        let powers = Powers::new(&sound, HZ);
        powers.density([1_700.0, 1_820.0]) - powers.density([400.0, 480.0])
    };
    let [dark, middle, light] = [0.0, 0.5, 1.0].map(bright);
    assert!(dark < middle - 10.0, "{dark}, {middle}");
    assert!(light > middle + 6.0, "{light}, {middle}");

    let bent = NoteChange::Pitch(Pitch::new(74.0).expect("in range"));
    let ringing = plain(HZ).with(RINGING, Ratio(1.0));
    let share = within(&play(ringing, 1.0, Some(bent)), hertz(74.0), 1.0);
    assert!(share > 0.95, "{share}");
}

/// A held note of ringing bands, none of which is as high as a tick.
fn dark() -> Rig<f64> {
    still(HZ)
        .with(RINGING, Ratio(1.0))
        .with(BAND_LEVEL.at(3), SILENCE)
        .play(held(&[(57.0, 1.0)]))
        .steps(6_000)
}

/// The left side while a parameter leaps again and again, from step 300 on after so many steps.
fn leaping<T: ParameterType>(rig: &Rig<f64>, every: usize, key: Key<T>, ends: [T; 2]) -> Vec<f64> {
    let sound = rig.run_with(&[], |step, time, control| {
        if step >= 300 && step % every == 0 {
            let value = ends[step / every % 2];
            control.send_value(NODE, key, time, value).expect("room");
        }
    });
    sound.sound.into_iter().next().expect("a side")
}

/// How loud the highest octaves are at most in a short part, while a parameter leaps.
fn highs<T: ParameterType>(rig: &Rig<f64>, key: Key<T>, ends: [T; 2]) -> f64 {
    tick(&leaping(rig, 50, key, ends), HZ, 12_000)
}

#[test]
fn no_parameter_ticks_when_it_leaps() {
    let ticks = [
        highs(&dark(), BAND_LEVEL.at(1), [Decibels(0.0), SILENCE]),
        highs(&dark(), RINGING, [Ratio(1.0), Ratio(0.0)]),
        highs(&dark(), HIGH_CUT, [Hertz(40_000.0), Hertz(100.0)]),
        highs(&dark(), MOVEMENT, [Ratio(0.0), Ratio(1.0)]),
        highs(&dark(), GUSTS, [Ratio(0.0), Ratio(1.0)]),
        highs(&dark(), WIDTH, [Ratio(0.0), Ratio(1.0)]),
        highs(&dark(), BANDWIDTH, [Hertz(50.0), Hertz(500.0)]),
    ];
    assert!(ticks.iter().all(|tick| *tick < -65.0), "{ticks:?}");
    // It goes in a line within a control step, as in every node.
    let level = highs(&dark(), LEVEL, [Decibels(0.0), SILENCE]);
    assert!(level < -45.0, "{level}");

    // The hiss is as dark as it can be, and still in the highs a little.
    let hiss = || {
        let one = (1..3).fold(dark(), |rig, band| rig.with(BAND_LEVEL.at(band), SILENCE));
        one.with(HIGH_CUT, Hertz(100.0)).with(HISS, Decibels(0.0))
    };
    let still = highs(&hiss(), WIDTH, [Ratio(1.0); 2]);
    let ticks = [
        highs(&hiss(), HISS, [Decibels(0.0), SILENCE]),
        highs(&hiss(), WIDTH, [Ratio(0.0), Ratio(1.0)]),
        highs(&hiss(), BAND_LEVEL.at(0), [Decibels(0.0), SILENCE]),
    ];
    assert!(
        ticks.iter().all(|tick| *tick < still + 2.0),
        "{ticks:?}, {still}"
    );
}

/// A gain for a narrow band would make a wide one far too loud.
#[test]
fn no_leap_of_the_high_cut_makes_the_hiss_louder() {
    for hiss in [0.0, -12.0] {
        for ends in [[40_000.0, 100.0], [10_000.0, 1_000.0]] {
            let rig = still(HZ).with(HISS, Decibels(hiss));
            let rig = rig.play(held(&[(57.0, 1.0)])).steps(12_000);
            let sound = leaping(&rig, 150, HIGH_CUT, ends.map(Hertz));
            // The level of parts of 5 ms at so many samples from the leaps down, or up.
            let level = |down: bool, from: usize| {
                let leaps = (3..79).filter(|leap| (leap % 2 == 1) == down);
                let parts = leaps.flat_map(|leap| &sound[leap * 4_800 + from..][..240]);
                mean(&parts.copied().collect::<Vec<_>>())
            };
            for down in [false, true] {
                let usual = level(down, 4_000);
                for from in [0, 240, 480, 960, 1_920] {
                    let louder = level(down, from) - usual;
                    assert!(
                        louder < 2.0,
                        "{hiss}, {ends:?}, {down}, {from}: {louder} dB"
                    );
                }
            }
        }
    }
}

#[test]
fn each_note_and_each_seed_has_a_noise_of_its_own() {
    let sound = |seed, id| {
        let rig = plain(HZ).seed(seed).play([(0, start(id, 69.0, 1.0))]);
        left(rig, 20)
    };
    let first = sound(1, 1);
    assert_eq!(first, sound(1, 1));
    for other in [sound(2, 1), sound(1, 2)] {
        assert!(likeness(&first, &other).abs() < 0.08);
    }
}
