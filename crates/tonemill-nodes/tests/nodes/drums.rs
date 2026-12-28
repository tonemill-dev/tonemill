//! The drum kit: what each sound is made of, how sounds stop each other, and each parameter.

use std::f64::consts::TAU;

use tonemill_core::parameter::Choice;
use tonemill_core::unit::{Decibels, Plain, Ratio, Semitones};
use tonemill_core::{Layout, NoteAction, NoteChange, Pitch, math};
use tonemill_nodes::drums::{self, Drums, Sound};

use crate::every_instrument::{amount, at, change, end, start};
use crate::measure::tick;
use crate::rig::{NODE, Rig};
use crate::struck::{brightness, level_at, mean, part};
use crate::support::{db, number, rate};

const HZ: u32 = 48_000;
const SILENT: Decibels = Decibels(f64::NEG_INFINITY);

/// The key of a sound in General MIDI, and its place in the kit.
fn key(sound: Sound) -> (f64, u32) {
    let place = (0..).zip(Sound::ALL).find(|(_, one)| **one == sound);
    let (place, _) = place.expect("one of them");
    (f64::from(35 + place), place)
}

/// A kit whose strikes are all the same.
fn kit(hz: u32) -> Rig<f64> {
    Rig::new::<Drums>(hz, Layout::stereo()).with(drums::VARIATION, Ratio(0.0))
}

/// Both sides when these things happen, each at a sample of a control step.
fn sides(rig: Rig<f64>, seconds: f64, events: &[(usize, usize, NoteAction)]) -> [Vec<f64>; 2] {
    let mut steps = 0;
    while number(steps * rig.step()) < seconds * f64::from(rig.hz()) {
        steps += 1;
    }
    let rate = rate(rig.hz());
    let heard = rig.steps(steps).run_with(&[], |step, time, control| {
        for (_, sample, action) in events.iter().filter(|(at, ..)| *at == step) {
            let when = at(time, *sample, rate);
            control.send_note(NODE, when, *action).expect("room");
        }
    });
    heard.sound.try_into().expect("two channels")
}

/// What is heard on both sides together.
fn play(rig: Rig<f64>, seconds: f64, events: &[(usize, usize, NoteAction)]) -> Vec<f64> {
    let [left, right] = sides(rig, seconds, events);
    let pairs = left.iter().zip(&right);
    pairs
        .map(|(left, right)| f64::midpoint(*left, *right))
        .collect()
}

/// One strike.
fn strike(rig: Rig<f64>, seconds: f64, sound: Sound) -> Vec<f64> {
    play(rig, seconds, &[(0, 0, start(1, key(sound).0, 0.8))])
}

/// The first sample at which two sounds differ.
fn differ(one: &[f64], other: &[f64]) -> Option<usize> {
    let mut pairs = one.iter().zip(other);
    pairs.position(|(one, other)| one.to_bits() != other.to_bits())
}

/// The highest level of any hundredth of a second, which is about how loud a drum seems.
fn loudest(sound: &[f64]) -> f64 {
    sound.chunks(480).map(mean).fold(-300.0, math::max)
}

#[test]
fn every_key_of_general_midi_has_a_sound_and_no_other_has() {
    let mut known: Vec<Vec<f64>> = Vec::new();
    for pitch in 0..=127 {
        let sound = play(kit(HZ), 0.3, &[(0, 0, start(1, f64::from(pitch), 0.8))]);
        let level = loudest(&sound);
        if (35..=81).contains(&pitch) {
            // None is lost beside the others.
            assert!((-39.0..-8.0).contains(&level), "{pitch}: {level}");
            assert!(known.iter().all(|other| *other != sound), "{pitch}");
            known.push(sound);
        } else {
            assert!(sound.iter().all(|sample| *sample == 0.0), "{pitch}");
        }
    }
    // A key without a sound takes no voice either.
    let ride = (0, 0, start(1, key(Sound::RideCymbal).0, 0.8));
    let one = || kit(HZ).set(drums::VOICES, 1);
    let other = (100, 3, start(2, 20.0, 1.0));
    assert_eq!(
        differ(
            &play(one(), 0.5, &[ride]),
            &play(one(), 0.5, &[ride, other])
        ),
        None
    );
}

#[test]
fn a_kit_can_be_put_together() {
    let rig = || {
        kit(HZ)
            .set(drums::PLACES, 3)
            .set(drums::PITCH.at(0), 60)
            .set(drums::SOUND.at(0), Sound::Cowbell)
            .set(drums::PITCH.at(1), 60)
            .set(drums::PITCH.at(2), 62)
            .set(drums::SOUND.at(2), Sound::Claves)
    };
    let hit = |pitch| play(rig(), 0.2, &[(0, 0, start(1, pitch, 0.8))]);
    let (cowbell, claves) = (hit(60.0), hit(62.0));
    // The first place with a pitch is the one that plays.
    assert!(level_at(&cowbell, HZ, 560.0) > -45.0);
    assert!(level_at(&claves, HZ, 2_500.0) > level_at(&claves, HZ, 560.0) + 30.0);
    assert!(hit(36.0).iter().all(|sample| *sample == 0.0));
}

/// The whole attack, whatever the control steps are and whatever sounded before.
#[test]
fn an_attack_is_the_same_at_every_sample() {
    for (sound, pitch) in Sound::ALL.iter().zip(35_u8..) {
        let hit = |sample| {
            let sound = play(
                kit(HZ),
                0.12,
                &[(2, sample, start(1, f64::from(pitch), 0.9))],
            );
            sound[2 * 32 + sample..][..4_800].to_vec()
        };
        let first = hit(0);
        for sample in [1, 13, 31] {
            let other = hit(sample);
            let mut pairs = first.iter().zip(&other);
            // What is quieter than -180 dB is left out at the ends of control steps.
            assert!(
                pairs.all(|(one, other)| (one - other).abs() < 1e-8),
                "{sound:?} at {sample}"
            );
            if matches!(sound, Sound::AcousticBassDrum | Sound::BassDrum) {
                assert_eq!(differ(&first[..960], &other[..960]), None, "{sound:?}");
            }
        }
    }
}

#[test]
fn a_kick_has_weight_and_ends_without_a_click() {
    for sound in [Sound::AcousticBassDrum, Sound::BassDrum] {
        let kick = strike(kit(HZ), 6.0, sound);
        // It is loud at once, and falls to its pitch.
        let peak = |part: &[f64]| {
            db(part
                .iter()
                .fold(0.0, |most, one| math::max(most, one.abs())))
        };
        assert!(peak(&kick[..480]) > peak(&kick) - 3.0, "{sound:?}");
        let late = part(&kick, 0.1, 0.25);
        let lows = (40..=70).map(|hertz| level_at(late, HZ, f64::from(hertz)));
        let weight = lows.fold(-300.0, math::max);
        assert!(weight > mean(late) - 6.0, "{sound:?}: {weight}");
        // Of its attack nothing is left then, and it ends in silence.
        let highs = tick(&kick, HZ, 9_600);
        assert!(highs < -60.0, "{sound:?}: {highs}");
        let last = kick.iter().rposition(|sample| *sample != 0.0);
        let last = last.expect("it sounds");
        assert!(last + 1 < kick.len() && kick[last].abs() < 1e-8);
        let levels: Vec<_> = kick.chunks(2_400).skip(1).map(mean).collect();
        assert!(
            levels
                .windows(2)
                .all(|two| two[1] < two[0] || two[0] < -290.0)
        );
    }
}

#[test]
fn a_snare_has_a_body_and_wires() {
    let (_, place) = key(Sound::AcousticSnare);
    let snare = strike(kit(HZ), 0.3, Sound::AcousticSnare);
    let body = strike(
        kit(HZ).with(drums::NOISE.at(place), SILENT),
        0.3,
        Sound::AcousticSnare,
    );
    let wires: Vec<_> = snare
        .iter()
        .zip(&body)
        .map(|(all, body)| all - body)
        .collect();
    // Neither hides the other.
    let (body, wires) = (part(&body, 0.0, 0.1), part(&wires, 0.0, 0.1));
    assert!((mean(body) - mean(wires)).abs() < 6.0);
    assert!(level_at(body, HZ, 180.0) > level_at(wires, HZ, 180.0) + 15.0);
    assert!(brightness(body) < 700.0 && brightness(wires) > 3_000.0);
}

/// The energy from 1 to 4 kHz in the ten strongest lines of a sound, as a share of all in that band,
/// the share that the same lines have in a later part, and that of the strongest one alone.
fn lines(sound: &[f64], later: &[f64]) -> [f64; 3] {
    let power = |sound: &[f64]| {
        let samples = number(sound.len());
        let windowed = sound.iter().enumerate().map(|(place, sample)| {
            let window = 0.5 - 0.5 * math::cos(TAU * (number(place) + 0.5) / samples);
            sample * window
        });
        let levels = crate::support::spectrum(&windowed.collect::<Vec<_>>());
        let bin = |hertz: usize| hertz * sound.len() / 48_000;
        let band = levels[bin(1_000)..bin(4_000)].iter();
        band.map(|level| level * level).collect::<Vec<_>>()
    };
    let (mut left, later) = (power(sound), power(later));
    let all = [&left, &later].map(|power| power.iter().sum::<f64>());
    let (mut held, mut alone) = ([0.0; 2], 0.0);
    for _ in 0..10 {
        let strongest = (0..left.len()).max_by(|a, b| left[*a].total_cmp(&left[*b]));
        let strongest = strongest.expect("a bin");
        for bin in strongest.saturating_sub(2)..(strongest + 3).min(left.len()) {
            held[0] += std::mem::take(&mut left[bin]);
            held[1] += later[bin];
        }
        if alone == 0.0 {
            alone = held[0];
        }
    }
    [held[0] / all[0], held[1] / all[1], alone / all[0]]
}

/// Metal rings on many tones that stay. In recorded crashes, rides, their bells and open hi-hats, the
/// ten strongest lines hold 22 to 74% of the energy, and seldom less than 15% a while later. Of noise
/// they hold about a tenth, and later next to nothing. Of a bell they hold nearly all. No line whines
/// alone: the strongest one has 3 to 29%.
#[test]
fn hi_hats_and_cymbals_ring_on_many_tones_that_stay() {
    const PART: usize = 32_768;

    for sound in [
        Sound::OpenHiHat,
        Sound::CrashCymbal,
        Sound::SecondCrashCymbal,
        Sound::RideCymbal,
        Sound::SecondRideCymbal,
        Sound::ChineseCymbal,
        Sound::SplashCymbal,
        Sound::RideBell,
    ] {
        let ringing = strike(kit(HZ), 1.6, sound);
        let ringing = &ringing[9_600..];
        let [now, later, alone] = lines(&ringing[..PART], &ringing[PART..2 * PART]);
        assert!((0.22..0.74).contains(&now), "{sound:?}: {now}");
        assert!(later > 0.3, "{sound:?}: {later}");
        assert!(alone < 0.2, "{sound:?}: {alone}");
    }
}

/// How often a sound gets louder again by more than 6 dB, in parts of a few milliseconds.
fn beats(sound: &[f64], samples: usize) -> usize {
    let (mut low, mut high, mut beats) = (300.0, -300.0, 0);
    for level in sound.chunks_exact(samples).map(mean) {
        if level > low + 6.0 {
            beats += 1;
            (low, high) = (300.0, level);
        } else if level > high {
            high = level;
        } else if level < high - 6.0 {
            low = math::min(low, level);
        }
    }
    beats
}

/// Several hands, teeth that rattle or that a stick is drawn over, and the ball in a whistle.
#[test]
fn some_sounds_are_many_quick_ones() {
    let heard = |sound, seconds| beats(&strike(kit(HZ), seconds, sound), 96);
    assert!((2..=4).contains(&heard(Sound::HandClap, 0.06)));
    assert!((10..=30).contains(&heard(Sound::Vibraslap, 1.0)));
    assert!((5..=9).contains(&heard(Sound::ShortGuiro, 0.2)));
    assert!((20..=35).contains(&heard(Sound::LongGuiro, 0.5)));
    assert!(heard(Sound::AcousticSnare, 0.06) <= 1);

    let whistle = strike(kit(HZ), 0.5, Sound::LongWhistle);
    let levels: Vec<_> = whistle[4_800..].chunks_exact(240).map(mean).collect();
    let turns = levels
        .windows(3)
        .filter(|three| three[1] > math::max(three[0], three[2]));
    // 38 times in a second, for 0.4 s.
    assert!((12..=18).contains(&turns.count()));
}

/// The pitch of a sound with one strong tone, by how often it crosses zero.
fn pitch(sound: &[f64]) -> f64 {
    let crossings = sound.windows(2).filter(|two| two[0] < 0.0 && two[1] >= 0.0);
    number(crossings.count()) * f64::from(HZ) / number(sound.len())
}

/// A blow stretches a skin, the more so the harder it is.
#[test]
fn the_pitch_of_a_skin_falls_further_after_a_hard_blow() {
    for sound in [Sound::LowFloorTom, Sound::HighTom, Sound::BassDrum] {
        let (key, place) = key(sound);
        let falls = |velocity: f64| {
            let rig = kit(HZ).with(drums::NOISE.at(place), SILENT);
            let sound = play(rig, 0.5, &[(0, 0, start(1, key, velocity))]);
            // How many cycles there are more at first than later in the same time.
            let cycles = |from: f64| pitch(part(&sound, from, 0.06));
            cycles(0.0) / cycles(0.25)
        };
        let (soft, hard) = (falls(0.3), falls(1.0));
        assert!(hard > 1.12, "{sound:?}: {hard}");
        assert!(soft < 1.0 + 0.4 * (hard - 1.0), "{sound:?}: {soft}, {hard}");
    }
}

/// A sound of nothing but noise is as loud as it is heard, and does not give way as if it were
/// silent.
#[test]
fn noise_counts_when_the_quietest_gives_way() {
    let hit = |step, id, sound: Sound, velocity| (step, 0, start(id, key(sound).0, velocity));
    let clap = hit(0, 1, Sound::HandClap, 1.0);
    let two = || kit(HZ).set(drums::VOICES, 2);
    let events = [
        clap,
        hit(0, 2, Sound::Claves, 0.1),
        hit(15, 3, Sound::OpenTriangle, 0.1),
    ];
    let alone = play(two(), 0.1, &[clap]);
    let sound = play(two(), 0.1, &events);
    // The clap goes on: what there is beside it is much quieter.
    let rest = sound.iter().zip(&alone).map(|(all, clap)| all - clap);
    let rest: Vec<_> = rest.collect();
    let (rest, clap) = (part(&rest, 0.02, 0.05), part(&alone, 0.02, 0.05));
    assert!(mean(rest) < mean(clap) - 15.0);
}

/// A pitch between two keys plays the closer one, bent as far as it is away.
#[test]
fn a_pitch_between_two_keys_plays_the_closer_one() {
    let (snare, _) = key(Sound::AcousticSnare);
    let one = |pitch| play(kit(HZ), 0.3, &[(0, 0, start(1, pitch, 0.8))]);
    let (whole, above, below) = (one(snare), one(snare + 0.4), one(snare - 0.4));
    let tone = |sound: &[f64], semitones: f64| {
        level_at(
            part(sound, 0.03, 0.15),
            HZ,
            180.0 * math::semitones_to_ratio(semitones),
        )
    };
    for (sound, semitones) in [(&whole, 0.0), (&above, 0.4), (&below, -0.4)] {
        assert!(
            (loudest(sound) - loudest(&whole)).abs() < 1.5,
            "{semitones}"
        );
        assert!(tone(sound, semitones) > tone(sound, semitones + 3.0) + 6.0);
    }
}

/// The skins of a snare are more than two tones, and its wires come after them.
#[test]
fn the_wires_of_a_snare_come_after_its_skins() {
    let (_, place) = key(Sound::AcousticSnare);
    let snare = strike(kit(HZ), 0.3, Sound::AcousticSnare);
    let skins = strike(
        kit(HZ).with(drums::NOISE.at(place), SILENT),
        0.3,
        Sound::AcousticSnare,
    );
    let upper = level_at(part(&skins, 0.0, 0.1), HZ, 520.0);
    assert!(upper > level_at(part(&skins, 0.0, 0.1), HZ, 180.0) - 30.0);
    assert!(upper > level_at(part(&skins, 0.0, 0.1), HZ, 900.0) + 10.0);

    let noise = snare.iter().zip(&skins).map(|(all, skins)| all - skins);
    let noise: Vec<_> = noise.collect();
    let highs = |from| tick(part(&noise, from, 0.01), HZ, 0);
    assert!(highs(0.02) > highs(0.0) - 3.0 && highs(0.02) > highs(0.1) + 6.0);
    let peak = |sound: &[f64]| {
        let levels: Vec<_> = sound.chunks(240).map(mean).collect();
        let highest = levels.iter().copied().fold(-300.0, math::max);
        levels
            .iter()
            .position(|level| *level >= highest)
            .expect("one")
    };
    assert!(
        peak(&skins) <= 2 && peak(&noise) >= 2,
        "{}, {}",
        peak(&skins),
        peak(&noise)
    );
}

/// The stick on a ride is heard first, and what rings after it is much quieter. A crash swells.
#[test]
fn a_ride_begins_with_the_stick() {
    let after = |sound| {
        let sound = strike(kit(HZ), 0.3, sound);
        mean(part(&sound, 0.0, 0.004)) - mean(part(&sound, 0.05, 0.05))
    };
    assert!(after(Sound::RideCymbal) > 5.0 && after(Sound::RideBell) > 5.0);
    assert!(after(Sound::CrashCymbal) < 0.0);
}

/// The tones of its dome stand out of a ride if it is struck there, and soft strikes make them darker.
#[test]
fn a_ride_has_a_bell() {
    let tone = |sound, velocity, hertz| {
        let sound = play(kit(HZ), 0.5, &[(0, 0, start(1, key(sound).0, velocity))]);
        level_at(part(&sound, 0.05, 0.4), HZ, hertz)
    };
    for hertz in [1_810.0, 2_670.0, 3_620.0] {
        let more = tone(Sound::RideBell, 0.8, hertz) - tone(Sound::RideCymbal, 0.8, hertz);
        assert!(more > 6.0, "{hertz}: {more}");
    }
    let darker = |velocity| {
        tone(Sound::RideBell, velocity, 690.0) - tone(Sound::RideBell, velocity, 6_300.0)
    };
    assert!(darker(0.2) > darker(1.0) + 3.0);
}

/// None hides the others in a beat: with the same velocity, no drum is far from the rest.
#[test]
fn the_kit_is_balanced() {
    let loud = |sound| mean(&strike(kit(HZ), 0.4, sound));
    let drums = [
        Sound::AcousticBassDrum,
        Sound::BassDrum,
        Sound::AcousticSnare,
        Sound::ElectricSnare,
        Sound::LowFloorTom,
        Sound::HighTom,
        Sound::CrashCymbal,
    ];
    let levels = drums.map(loud);
    let (low, high) = levels.iter().fold((0.0, -300.0), |(low, high), level| {
        (math::min(low, *level), math::max(high, *level))
    });
    assert!(high - low < 8.0, "{levels:?}");
    for sound in [Sound::ClosedHiHat, Sound::OpenHiHat, Sound::RideCymbal] {
        let level = loud(sound);
        assert!(
            (low - 12.0..high).contains(&level),
            "{sound:?}: {level}, {levels:?}"
        );
    }
}

/// A beat with many drums at once, at a usual velocity, has room without turning anything down.
#[test]
fn a_dense_beat_stays_below_full_scale() {
    // An eighth at 120 beats in a minute.
    let eighth = 375;
    let beat = [
        (0, Sound::CrashCymbal),
        (0, Sound::BassDrum),
        (2, Sound::AcousticSnare),
        (3, Sound::BassDrum),
        (4, Sound::BassDrum),
        (4, Sound::RideCymbal),
        (5, Sound::HighTom),
        (6, Sound::AcousticSnare),
        (6, Sound::LowFloorTom),
        (7, Sound::OpenHiHat),
        (7, Sound::BassDrum),
    ];
    let closed = (0..8).map(|at| (at, Sound::ClosedHiHat));
    let hits = (0..2).flat_map(|bar| {
        let bars = beat.into_iter().chain(closed.clone());
        bars.map(move |(at, sound)| ((8 * bar + at) * eighth, sound))
    });
    let hits: Vec<_> = (1..)
        .zip(hits)
        .map(|(id, (step, sound))| (step, 0, start(id, key(sound).0, 0.8)))
        .collect();
    let rig = Rig::new::<Drums>(HZ, Layout::stereo());
    let peak = sides(rig, 4.5, &hits).concat();
    let peak = db(peak
        .iter()
        .fold(0.0, |most, one| math::max(most, one.abs())));
    assert!((-6.0..0.0).contains(&peak), "{peak}");
}

/// The energy of a blow goes from the low tones of a cymbal to the high ones.
#[test]
fn the_highs_of_a_crash_build_up() {
    let (_, place) = key(Sound::CrashCymbal);
    let rig = kit(HZ).with(drums::NOISE.at(place), SILENT);
    let crash = strike(rig, 0.3, Sound::CrashCymbal);
    let bright = |from| brightness(part(&crash, from, 0.01));
    let level = |from| tick(part(&crash, from, 0.01), HZ, 0);
    assert!(level(0.05) > level(0.0) + 3.0);
    assert!(bright(0.05) > 1.3 * bright(0.002));
}

#[test]
fn sounds_of_a_group_stop_each_other() {
    let hit = |step, id, sound| (step, 7, start(id, key(sound).0, 0.8));
    let open = hit(0, 1, Sound::OpenHiHat);
    let late = |rig, events: &[_]| mean(part(&play(rig, 0.6, events), 0.45, 0.1));
    let rings = late(kit(HZ), &[open]);
    let after = |sound| late(kit(HZ), &[open, hit(300, 2, sound)]);
    assert!(rings > -60.0, "{rings}");
    assert!(after(Sound::ClosedHiHat) < rings - 40.0);
    assert!(after(Sound::PedalHiHat) < rings - 40.0);
    // Others do not.
    assert!((after(Sound::SideStick) - rings).abs() < 1.0);

    // An own group, and none.
    let (_, stick) = key(Sound::SideStick);
    let (_, closed) = key(Sound::ClosedHiHat);
    let group = |place, group: u32| kit(HZ).with(drums::CHOKE_GROUP.at(place), group);
    let events = [open, hit(300, 2, Sound::SideStick)];
    assert!(late(group(stick, 1), &events) < rings - 40.0);
    let events = [open, hit(300, 2, Sound::ClosedHiHat)];
    assert!((late(group(closed, 0), &events) - rings).abs() < 1.0);

    // In a kit of one's own they go with the sound, and not with its place.
    let own = || {
        let sounds = [
            Sound::BassDrum,
            Sound::Cowbell,
            Sound::OpenHiHat,
            Sound::ClosedHiHat,
        ];
        let own = kit(HZ).set(drums::PLACES, 4);
        (0..).zip(sounds).fold(own, |own, (place, sound)| {
            own.set(drums::SOUND.at(place), sound)
        })
    };
    let hit_own = |step, id, pitch| (step, 7, start(id, pitch, 0.8));
    let open = hit_own(0, 1, 37.0);
    let rings = late(own(), &[open]);
    assert!(late(own(), &[open, hit_own(300, 2, 38.0)]) < rings - 40.0);
    assert!(late(own(), &[open, hit_own(300, 2, 36.0)]) > rings - 6.0);
    let open = hit(0, 1, Sound::OpenHiHat);
    let rings = late(kit(HZ), &[open]);

    // What begins at the same sample rings together, in whatever order it comes.
    for order in [
        [Sound::OpenHiHat, Sound::ClosedHiHat],
        [Sound::ClosedHiHat, Sound::OpenHiHat],
    ] {
        let events = [hit(0, 1, order[0]), hit(0, 2, order[1])];
        assert!((late(kit(HZ), &events) - rings).abs() < 1.0);
    }

    // It begins with the other sound, and not at the next control step.
    let silent = |events: &[_]| {
        let level = drums::LEVEL.at(closed);
        play(kit(HZ).with(level, SILENT), 0.6, events)
    };
    let first = differ(
        &silent(&[open]),
        &silent(&[open, hit(300, 2, Sound::ClosedHiHat)]),
    );
    let first = first.expect("an end");
    assert!((300 * 32 + 7..301 * 32).contains(&first), "{first}");

    // It is a hand on metal, and no click.
    let sound = play(kit(HZ), 0.6, &[open, hit(300, 2, Sound::ClosedHiHat)]);
    let fading = [0.21, 0.22, 0.23].map(|from| mean(part(&sound, from, 0.01)));
    assert!(fading[0] > fading[1] && fading[1] > fading[2] && fading[1] > -75.0);
}

/// Those that are blown or rubbed stop at once, and the long ones much later than the short ones.
#[test]
fn what_is_blown_ends() {
    let lasts = |sound| {
        let sound = strike(kit(HZ), 0.8, sound);
        let levels: Vec<_> = sound.chunks(480).map(mean).collect();
        let last = |below: f64| {
            let loud = levels.iter().rposition(|level| *level > levels[2] - below);
            loud.expect("it sounds")
        };
        // From loud to nothing in less than 60 ms.
        assert!(last(50.0) < last(15.0) + 6);
        last(15.0)
    };
    for (short, long) in [
        (Sound::ShortWhistle, Sound::LongWhistle),
        (Sound::MuteCuica, Sound::OpenCuica),
    ] {
        let (short, long) = (lasts(short), lasts(long));
        assert!(
            short >= 5 && long > 2 * short && long < 70,
            "{short}, {long}"
        );
    }
}

/// Whatever the pitch was for a moment, no strike is louder than one that is not bent.
#[test]
fn no_bend_makes_a_strike_louder() {
    let peak = |sound: &[f64]| {
        sound
            .iter()
            .fold(0.0, |most, one| math::max(most, one.abs()))
    };
    for sound in Sound::ALL {
        let (pitch, _) = key(*sound);
        let to = |pitch| {
            let pitch = math::clamp(pitch, -1_000.0, 1_000.0);
            NoteChange::Pitch(Pitch::new(pitch).expect("in range"))
        };
        let hit = (1, 0, start(1, pitch, 1.0));
        let plain = peak(&play(kit(HZ), 0.2, &[hit]));
        for away in [-1_000.0, -48.0, -24.0, 24.0, 48.0, 1_000.0] {
            let away = (1, 0, change(1, to(pitch + away)));
            let back = (2, 0, change(1, to(pitch)));
            let bent = peak(&play(kit(HZ), 0.2, &[hit, away, back]));
            assert!(bent < 1.4 * plain, "{sound:?}, {away:?}: {bent} of {plain}");
        }
    }
}

/// What nobody hears is left out also where the rate would have room for it, and after a bend.
#[test]
fn nothing_sounds_above_what_can_be_heard() {
    let (pitch, place) = key(Sound::CrashCymbal);
    let rig = || kit(192_000).with(drums::NOISE.at(place), SILENT);
    let up = NoteChange::Pitch(Pitch::new(pitch + 30.0).expect("in range"));
    for step in [0, 20] {
        let events = [(0, 0, start(1, pitch, 1.0)), (step, 0, change(1, up))];
        let sound = play(rig(), 0.15, &events);
        let highs = crate::support::spectrum(&sound[8_192..][..16_384]);
        let highs = highs[16_384 * 21 / 192..8_192].iter();
        let highest = db(highs.fold(0.0, |most, one| math::max(most, *one)));
        assert!(highest < -80.0, "{highest}");
    }
}

/// A key without a sound is a note like others: it ends the one with its id, whose changes are those
/// of the new one from then on.
#[test]
fn a_key_without_a_sound_takes_the_changes_of_its_note() {
    let agogo = (0, 0, start(1, key(Sound::LowAgogo).0, 0.8));
    let other = (50, 0, start(1, 20.0, 0.8));
    let up = NoteChange::Pitch(Pitch::new(30.0).expect("in range"));
    let plain = play(kit(HZ), 0.3, &[agogo]);
    let bent = play(kit(HZ), 0.3, &[agogo, other, (60, 0, change(1, up))]);
    assert_eq!(differ(&plain, &bent), None);
}

/// The end of a note means nothing.
#[test]
fn a_drum_rings_until_it_has_decayed() {
    let crash = (0, 0, start(1, key(Sound::CrashCymbal).0, 0.8));
    let held = play(kit(HZ), 1.0, &[crash]);
    assert_eq!(
        differ(&held, &play(kit(HZ), 1.0, &[crash, (9, 3, end(1))])),
        None
    );
}

#[test]
fn strikes_differ_by_chance_as_much_as_asked() {
    let four = |variation: f64, sound| {
        let hits: Vec<_> = (0..4)
            .map(|hit| (hit * 1_500, 0, start(hit as u64, key(sound).0, 0.8)))
            .collect();
        let sound = play(kit(HZ).with(drums::VARIATION, Ratio(variation)), 4.0, &hits);
        let hits: Vec<_> = sound
            .chunks(1_500 * 32)
            .take(4)
            .map(<[f64]>::to_vec)
            .collect();
        hits
    };
    let levels = |hits: &[Vec<f64>]| {
        let levels = hits.iter().map(|hit| loudest(hit));
        let (low, high) = levels.fold((0.0, -300.0), |(low, high), level| {
            (math::min(low, level), math::max(high, level))
        });
        high - low
    };
    for sound in [Sound::AcousticSnare, Sound::ClosedHiHat, Sound::BassDrum] {
        let same = four(0.0, sound);
        for hit in &same {
            // But for what is left of the one before.
            let mut pairs = hit.iter().zip(&same[0]);
            assert!(
                pairs.all(|(one, other)| (one - other).abs() < 1e-5),
                "{sound:?}"
            );
        }
        let usual = four(0.5, sound);
        for (place, hit) in usual.iter().enumerate() {
            let differs = |other: &Vec<f64>| {
                hit.iter()
                    .zip(other)
                    .any(|(one, other)| (one - other).abs() > 0.01)
            };
            assert!(usual[..place].iter().all(differs), "{sound:?}");
        }
        // A listener hears that it is not a machine, and still counts on each strike.
        let (little, much) = (levels(&usual), levels(&four(1.0, sound)));
        assert!(little < 2.0 && much < 4.0, "{sound:?}: {little}, {much}");
        assert!(little > 0.05, "{sound:?}: {little}");
    }
}

/// The tones exactly, and noise as far as chance allows.
#[test]
fn every_rate_gives_the_same_kit() {
    let rates = [44_100, 48_000, 96_000, 192_000];
    for (sound, place) in Sound::ALL.iter().zip(0..) {
        let levels = rates.map(|hz| {
            let level = |rig| {
                let sound = strike(rig, 0.12, *sound);
                let rate = usize::try_from(hz).expect("fits");
                // A tenth of a second, from which all of them end at the same place.
                mean(&sound[..rate / 10])
            };
            [
                level(kit(hz)),
                level(kit(hz).with(drums::NOISE.at(place), SILENT)),
            ]
        });
        for [whole, ringing] in levels {
            let [known, known_ringing] = levels[1];
            assert!((whole - known).abs() < 1.5, "{sound:?}: {levels:?}");
            assert!(
                (ringing - known_ringing).abs() < 0.2,
                "{sound:?}: {levels:?}"
            );
        }
    }
}

/// Each acts on its own sound, and on no other.
#[test]
fn each_place_has_its_own_parameters() {
    let (pitch, place) = key(Sound::HighAgogo);
    let hit = |rig| play(rig, 0.5, &[(0, 0, start(1, pitch, 0.8))]);
    let quiet = || kit(HZ).with(drums::NOISE.at(place), SILENT);
    let plain = hit(quiet());

    let higher = hit(quiet().with(drums::TUNING.at(place), Semitones(12.0)));
    assert!(level_at(&plain, HZ, 1_175.0) > level_at(&plain, HZ, 2_350.0) + 30.0);
    assert!(level_at(&higher, HZ, 2_350.0) > level_at(&higher, HZ, 1_175.0) + 30.0);

    let falls = |sound: &[f64]| mean(part(sound, 0.0, 0.1)) - mean(part(sound, 0.2, 0.1));
    let longer = hit(quiet().with(drums::DECAY.at(place), Plain(4.0)));
    let shorter = hit(quiet().with(drums::DECAY.at(place), Plain(0.5)));
    assert!(falls(&longer) < 0.4 * falls(&plain));
    assert!(falls(&shorter) > 1.7 * falls(&plain));

    let toned = |tone| brightness(&hit(quiet().with(drums::TONE.at(place), Plain(tone))));
    assert!(toned(1.0) > 1.3 * toned(0.0) && toned(0.0) > 1.2 * toned(-1.0));

    let louder = hit(quiet().with(drums::LEVEL.at(place), Decibels(6.0)));
    assert!((mean(&louder) - mean(&plain) - 6.0).abs() < 0.01);
    let silent = hit(quiet().with(drums::LEVEL.at(place), SILENT));
    assert!(silent.iter().all(|sample| *sample == 0.0));

    for (pan, silent) in [(-1.0, 1), (1.0, 0)] {
        // What is spread around the middle ends at the side.
        let rig = quiet().with(drums::PAN.at(place), Plain(pan));
        let both = sides(rig, 0.2, &[(0, 0, start(1, pitch, 0.8))]);
        assert!(
            mean(&both[silent]) < mean(&both[1 - silent]) - 18.0,
            "{pan}"
        );
    }

    let cowbell = (0, 0, start(1, key(Sound::Cowbell).0, 0.8));
    let changed = kit(HZ)
        .with(drums::TUNING.at(place), Semitones(5.0))
        .with(drums::DECAY.at(place), Plain(2.0))
        .with(drums::TONE.at(place), Plain(1.0))
        .with(drums::NOISE.at(place), Decibels(6.0))
        .with(drums::LEVEL.at(place), Decibels(6.0))
        .with(drums::PAN.at(place), Plain(1.0));
    let same = differ(
        &play(kit(HZ), 0.2, &[cowbell]),
        &play(changed, 0.2, &[cowbell]),
    );
    assert_eq!(same, None);
}

#[test]
fn velocity_changes_level_and_tone_evenly() {
    for sound in [Sound::AcousticSnare, Sound::BassDrum, Sound::CrashCymbal] {
        let hit = |velocity, depth: f64| {
            let rig = kit(HZ).with(drums::VELOCITY, Ratio(depth));
            play(rig, 0.3, &[(0, 0, start(1, key(sound).0, velocity))])
        };
        let velocities = [0.2, 0.4, 0.6, 0.8, 1.0];
        let hits = velocities.map(|velocity| hit(velocity, 1.0));
        for (pair, velocities) in hits.windows(2).zip(velocities.windows(2)) {
            // About 10 dB from half the velocity to the whole.
            let rise = loudest(&pair[1]) - loudest(&pair[0]);
            let doublings = math::log2(velocities[1] / velocities[0]);
            assert!(
                (7.0..14.0).contains(&(rise / doublings)),
                "{sound:?}: {rise}"
            );
        }
        assert!(
            brightness(&hits[4]) > 1.1 * brightness(&hits[0]),
            "{sound:?}"
        );
        assert_eq!(hit(0.2, 0.0), hit(1.0, 0.0));
    }
}

#[test]
fn pressure_chokes_and_timbre_moves_the_tone() {
    let crash = (0, 0, start(1, key(Sound::CrashCymbal).0, 0.8));
    let press = (300, 9, change(1, NoteChange::Pressure(amount(1.0))));
    let late = |depth: f64, events: &[_]| {
        let sound = play(kit(HZ).with(drums::PRESSURE, Ratio(depth)), 0.6, events);
        mean(part(&sound, 0.4, 0.1))
    };
    let rings = late(1.0, &[crash]);
    assert!(late(1.0, &[crash, press]) < rings - 60.0);
    assert!((late(0.0, &[crash, press]) - rings).abs() < 0.01);

    let bright = |timbre, depth: f64| {
        let timbre = (0, 0, change(1, NoteChange::Timbre(amount(timbre))));
        brightness(&play(
            kit(HZ).with(drums::TIMBRE, Ratio(depth)),
            0.3,
            &[crash, timbre],
        ))
    };
    assert!(bright(1.0, 1.0) > 1.1 * bright(0.5, 1.0));
    assert!(bright(0.5, 1.0) > 1.1 * bright(0.0, 1.0));
    assert!((bright(1.0, 0.0) - bright(0.0, 0.0)).abs() < 1.0);
}

/// Also in their own control step, and not from the next one on.
#[test]
fn a_note_can_bend() {
    let (pitch, place) = key(Sound::LowAgogo);
    let rig = || kit(HZ).with(drums::NOISE.at(place), SILENT);
    let agogo = (0, 0, start(1, pitch, 0.8));
    let up = NoteChange::Pitch(Pitch::new(pitch + 7.0).expect("in range"));
    let plain = play(rig(), 0.6, &[agogo]);
    let bent = play(rig(), 0.6, &[agogo, (150, 5, change(1, up))]);
    let first = differ(&plain, &bent).expect("a bend");
    assert!((150 * 32 + 5..151 * 32).contains(&first), "{first}");
    let late = part(&bent, 0.2, 0.3);
    let higher = 784.0 * math::semitones_to_ratio(7.0);
    assert!(level_at(late, HZ, higher) > level_at(late, HZ, 784.0) + 30.0);
}

/// Loudness alone decides, not age and not whether a key is held.
#[test]
fn the_quietest_sound_gives_way() {
    let hit = |step, id, sound: Sound| (step, 0, start(id, key(sound).0, 0.8));
    let two = || kit(HZ).set(drums::VOICES, 2);
    let crash = hit(0, 1, Sound::CrashCymbal);
    let events = [crash, (10, 0, end(1)), hit(100, 2, Sound::SideStick)];
    let sound = play(
        two(),
        0.8,
        &[&events[..], &[hit(300, 3, Sound::Claves)]].concat(),
    );
    let alone = play(two(), 0.8, &[crash]);
    // The crash goes on to the bit, once the others are gone.
    let late = 0.6;
    let (rest, crash) = (part(&sound, late, 0.1), part(&alone, late, 0.1));
    assert!(
        rest.iter()
            .zip(crash)
            .all(|(one, other)| (one - other).abs() < 1e-9)
    );
}

/// Nothing ticks when a sound gives way, or when a parameter leaps.
#[test]
fn nothing_clicks() {
    let (pitch, place) = key(Sound::LowFloorTom);
    let rig = || kit(HZ).with(drums::NOISE.at(place), SILENT);
    let tom = (0, 0, start(1, pitch, 0.8));
    // Its own attack is over by then.
    let ticks = |sound: &[f64]| tick(sound, HZ, 5_000);
    assert!(ticks(&play(rig(), 0.5, &[tom])) < -100.0);

    let one = rig().set(drums::VOICES, 1);
    let taken = play(one, 0.5, &[tom, (200, 9, start(2, pitch, 0.0))]);
    assert!(mean(&taken[200 * 32 + 300..]) < -200.0);
    assert!(ticks(&taken) < -65.0, "{}", ticks(&taken));

    // In a flood, more of them fade than there are places for that.
    let flood = |voices| {
        let mut events = vec![tom];
        events.extend((0..12).map(|sample| (200, sample, start(2 + sample as u64, pitch, 0.5))));
        ticks(&play(rig().set(drums::VOICES, voices), 0.5, &events))
    };
    let (enough, one) = (flood(24), flood(1));
    assert!(one < enough + 3.0, "{one}, {enough}");

    let leaps = |low: Leap, high: Leap| {
        let heard = rig().steps(400).run_with(&[], |number, time, control| {
            if number == 0 {
                control.send_note(NODE, time, tom.2).expect("room");
            }
            if number > 100 && number % 20 == 0 {
                let sent = match if number % 40 == 0 { high } else { low } {
                    Leap::Level(to) => control.send_value(NODE, drums::LEVEL.at(place), time, to),
                    Leap::Pan(to) => control.send_value(NODE, drums::PAN.at(place), time, to),
                    Leap::Tuning(to) => control.send_value(NODE, drums::TUNING.at(place), time, to),
                    Leap::Tone(to) => control.send_value(NODE, drums::TONE.at(place), time, to),
                };
                sent.expect("room");
            }
        });
        let ticks = heard.sound.iter().map(|channel| tick(channel, HZ, 3_300));
        ticks.fold(-300.0, math::max)
    };
    let found = [
        leaps(Leap::Level(Decibels(-12.0)), Leap::Level(Decibels(0.0))),
        leaps(Leap::Pan(Plain(-1.0)), Leap::Pan(Plain(1.0))),
        leaps(Leap::Tuning(Semitones(-7.0)), Leap::Tuning(Semitones(7.0))),
        leaps(Leap::Tone(Plain(-1.0)), Leap::Tone(Plain(1.0))),
    ];
    assert!(found.iter().all(|found| *found < -50.0), "{found:?}");
}

/// A value of a parameter that leaps.
#[derive(Debug, Clone, Copy)]
enum Leap {
    Level(Decibels),
    Pan(Plain),
    Tuning(Semitones),
    Tone(Plain),
}
