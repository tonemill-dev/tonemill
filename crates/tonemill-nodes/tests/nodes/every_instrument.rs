//! What holds for every node that plays notes, whatever its settings: the same samples however it is
//! called, notes that begin at their own sample, no memory taken, and exact silence before and after.

use std::sync::LazyLock;

use tonemill_core::control::ControlSide;
use tonemill_core::data::{Data, DataId};
use tonemill_core::node::Session;
use tonemill_core::profile::Profile;
use tonemill_core::unit::{Decibels, Ratio, Seconds};
use tonemill_core::{
    Amount, Chord, Flicks, Layout, NoteAction, NoteChange, NoteId, Pitch, PitchClass, Sample,
    SampleRate, math,
};
use tonemill_nodes::additive::{self, Additive};
use tonemill_nodes::drums::{self, Drums};
use tonemill_nodes::piano::{self, ComputingRate, Kind, Panels, Piano};
use tonemill_nodes::resonators::{self, Resonators};
use tonemill_nodes::struck::{self, Material, Struck};
use tonemill_nodes::synthesizer::{self, Synthesizer};
use tonemill_nodes::tuned_noise::{self, TunedNoise};

use crate::every_node::{bits, differs, digest, sessions, slices, sounds};
use crate::rig::{NODE, Rig, Way, chance, measure_memory};
use crate::support::noise;

type Case<S> = (&'static str, fn(Session) -> Rig<S>);

/// A piano whose strings all tests share, as it takes a while to make them. Its hammers arrive with the notes,
/// and as strong as they say.
fn piano<S: Sample>(session: Session) -> Rig<S> {
    loose_piano(session, 0.0).still(piano::LOOSE_STRENGTH)
}

/// One whose hammers can be late by so many seconds, and uneven.
fn loose_piano<S: Sample>(session: Session, late: f64) -> Rig<S> {
    static PIANO: LazyLock<Piano> = LazyLock::new(Piano::default);
    let rig = Rig::in_session::<Piano>(session, Layout::stereo()).sharing(&*PIANO);
    rig.with(piano::LOOSE_TIMING, Seconds(late))
        .still(piano::LOOSE_TIMING)
}

/// Every one of them, with settings that take other ways through it.
fn instruments<S: Sample>() -> Vec<Case<S>> {
    vec![
        ("piano", piano),
        ("piano with two voices", |session| {
            piano(session).set(piano::VOICES, 2)
        }),
        ("piano at half the rate", |session| {
            piano(session).set(piano::COMPUTING_RATE, ComputingRate::Half)
        }),
        ("piano as a small upright with felt", |session| {
            let upright = piano(session).set(piano::KIND, Kind::SmallUpright);
            upright.with(piano::FELT, Ratio(0.5))
        }),
        ("piano with loose timing", |session| {
            loose_piano(session, 0.02)
        }),
        ("piano with loose timing at half the rate", |session| {
            loose_piano(session, 0.02).set(piano::COMPUTING_RATE, ComputingRate::Half)
        }),
        ("piano with two pairs of microphones", |session| {
            piano(session).set(piano::PAIRS, 2)
        }),
        (
            "piano as an upright without panels, with two pairs of microphones",
            |session| {
                let upright = piano(session).set(piano::KIND, Kind::SmallUpright);
                upright.set(piano::PANELS, Panels::Off).set(piano::PAIRS, 2)
            },
        ),
        ("struck", |session| {
            Rig::in_session::<Struck>(session, Layout::stereo())
        }),
        // So few that notes give way all the time, also those that fade.
        ("struck with two voices", |session| {
            Rig::in_session::<Struck>(session, Layout::stereo())
                .set(struck::VOICES, 2)
                .with(struck::MATERIAL, Material::PluckedString)
        }),
        // Any other material would hide them.
        ("struck with partials that build up", |session| {
            let tones = (0..20).flat_map(|place| [1.0 + 0.7 * f64::from(place), 1.0, 2.0]);
            let times = (0..20).map(|place| 0.02 * f64::from(place));
            let [partials, rises] = [1, 2].map(DataId::new);
            Rig::in_session::<Struck>(session, Layout::stereo())
                .data(partials, Data::Numbers(tones.collect()))
                .data(rises, Data::Numbers(times.collect()))
                .set(struck::PARTIALS, partials)
                .set(struck::RISES, rises)
                .still(struck::MATERIAL)
        }),
        ("struck with partials of the parameters", |session| {
            (0..16)
                .fold(
                    Rig::in_session::<Struck>(session, Layout::stereo()),
                    |rig, place| rig.with(struck::PARTIAL_LEVEL.at(place), Decibels(-6.0)),
                )
                .with(struck::MATERIAL, Material::Own)
                .still(struck::MATERIAL)
        }),
        ("drums", |session| {
            Rig::in_session::<Drums>(session, Layout::stereo())
        }),
        ("drums with two voices", |session| {
            Rig::in_session::<Drums>(session, Layout::stereo()).set(drums::VOICES, 2)
        }),
        // Long attacks would leave most notes unheard.
        ("synthesizer with two voices", |session| {
            Rig::in_session::<Synthesizer>(session, Layout::stereo())
                .set(synthesizer::VOICES, 2)
                .still(synthesizer::ATTACK)
        }),
        // Drive would hide the rate at which voices are computed while something modulates them.
        ("synthesizer without drive", |session| {
            Rig::in_session::<Synthesizer>(session, Layout::stereo()).still(synthesizer::DRIVE)
        }),
        ("resonators with two voices", |session| {
            Rig::in_session::<Resonators>(session, Layout::stereo()).set(resonators::VOICES, 2)
        }),
        ("tuned noise", |session| {
            Rig::in_session::<TunedNoise>(session, Layout::stereo()).still(tuned_noise::ATTACK)
        }),
        ("tuned noise with two voices", |session| {
            Rig::in_session::<TunedNoise>(session, Layout::stereo())
                .set(tuned_noise::VOICES, 2)
                .still(tuned_noise::ATTACK)
        }),
        ("additive", |session| {
            Rig::in_session::<Additive>(session, Layout::stereo())
                .with(additive::BREATH, Ratio(0.5))
                .still(additive::ATTACK)
        }),
        ("additive with two voices", |session| {
            Rig::in_session::<Additive>(session, Layout::stereo())
                .set(additive::VOICES, 2)
                .still(additive::ATTACK)
        }),
    ]
}

/// What a node hears that plays notes out of a sound: noise for so many control steps. All others need
/// none.
fn beside<S: Sample>(name: &str, rig: &Rig<S>, steps: usize, most: usize) -> Vec<Vec<Vec<S>>> {
    if !name.starts_with("resonators") {
        return Vec::new();
    }
    let mut sound = noise::<S>(steps * rig.step());
    sound.resize(most * rig.step(), S::ZERO);
    vec![vec![sound; 2]]
}

pub(crate) fn amount(share: f64) -> Amount {
    Amount::new(share).expect("a share")
}

/// A sample of the control step that begins at this time.
pub(crate) fn at(time: Flicks, sample: usize, rate: SampleRate) -> Flicks {
    let first = time.sample(rate);
    Flicks::from_sample(first + sample as u64, rate)
}

pub(crate) fn start(id: u64, pitch: f64, velocity: f64) -> NoteAction {
    NoteAction::Start {
        id: NoteId(id),
        pitch: Pitch::new(pitch).expect("in range"),
        velocity: amount(velocity),
    }
}

pub(crate) fn end(id: u64) -> NoteAction {
    NoteAction::End {
        id: NoteId(id),
        velocity: Amount::HALF,
    }
}

pub(crate) fn change(id: u64, to: NoteChange) -> NoteAction {
    NoteAction::Change {
        id: NoteId(id),
        to,
        over: Flicks::ZERO,
    }
}

/// A chord of pitches above C, and the next one with the seconds until it begins.
pub(crate) fn chords(now: [f64; 3], next: Option<([f64; 3], u64)>) -> NoteAction {
    let class = |pitch| PitchClass::from(Pitch::new(pitch).expect("in range"));
    let chord = |tones: [f64; 3]| Chord::new(class(0.0), tones.map(class)).expect("a chord");
    NoteAction::Chord {
        present: chord(now),
        next: next.map(|(tones, seconds)| (chord(tones), Flicks::from_seconds(seconds))),
    }
}

/// Notes by chance: chords, ends and changes, all at any sample. From step 150 on all notes have
/// ended. The harmony changes now and then.
fn play<S: Sample>(session: &Session) -> impl FnMut(usize, Flicks, &mut ControlSide<S>) + use<S> {
    let (rate, samples) = (session.rate(), session.step().samples());
    move |step, time, control| {
        let mut send = |sample: usize, action| {
            let sent = control.send_note(NODE, at(time, sample, rate), action);
            sent.expect("room");
        };
        let chance = |what| chance(step, 500 + what);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "few"
        )]
        let pick = |what, count: f64| (chance(what) * count) as u64;
        let sample = usize::try_from(pick(0, 32.0)).expect("few") % samples;
        match step {
            2..150 => {}
            150 => return send(sample, NoteAction::AllEnd),
            _ => return,
        }
        match step % 40 {
            10 => send(sample, chords([0.0, 3.0, 7.0], Some(([0.0, 4.0, 7.0], 1)))),
            30 => send(sample, chords([2.0, 6.0, 9.0], None)),
            _ => {}
        }
        // At first single notes, so that something is heard of each.
        let is_early = step < 40;
        if chance(1) < if is_early { 0.1 } else { 0.4 } {
            for note in 0..=pick(2, 4.0) {
                // From below what can be heard to above it.
                let pitch = 10.0 + 125.0 * chance(10 + usize::try_from(note).expect("few"));
                send(sample, start((step as u64 + note) % 13, pitch, chance(3)));
            }
        }
        let id = pick(4, 13.0);
        let to = match pick(5, 9.0) {
            0 => NoteChange::Pitch(Pitch::new(30.0 + 60.0 * chance(6)).expect("in range")),
            1 => NoteChange::Pressure(amount(chance(6))),
            2 | 3 => NoteChange::Timbre(amount(chance(6))),
            4 => return send(sample, end(id)),
            _ => return,
        };
        send(sample, change(id, to));
    }
}

fn check_ways<S: Sample>(sessions: &[(Session, Layout)]) {
    for (name, make) in instruments::<S>() {
        for (session, _) in sessions {
            let what = format!("{name} at {} Hz", session.rate().hz());
            let rig = |way| make(session.clone()).moved().way(way).steps(192);
            let sounds = sounds(&rig(Way::Whole), 192);
            let run = |way| rig(way).run_with(&slices(&sounds), play(session));
            let whole = run(Way::Whole);
            for channel in &whole.sound {
                let loudest = channel.iter().map(|one| one.abs()).fold(S::ZERO, math::max);
                // With two voices, most notes of tuned noise lose their place before they have come.
                let is_soft = name == "tuned noise with two voices";
                let least = if is_soft { 0.003 } else { 0.01 };
                assert!(loudest > S::from_f64(least), "{what}: {loudest:?}");
            }
            let whole = bits(&whole);
            let other = bits(&run(Way::CutAndSkipped));
            let first = differs(&whole, &other);
            assert_eq!(first, None, "{what}: the first sample that differs");
        }
    }
}

#[test]
fn cuts_and_rest_change_nothing_while_all_parameters_move() {
    check_ways::<f32>(&sessions()[1..]);
}

#[test]
fn the_same_holds_in_f64() {
    check_ways::<f64>(&sessions()[..1]);
}

/// The same as for all other nodes: a change that is meant to change the sound changes them too.
const DIGESTS: [&str; 21] = [
    "piano: 8F1227F775A51304",
    "piano with two voices: BF6ED56E343C4FB1",
    "piano at half the rate: 25A22C62F4F1CEA4",
    "piano as a small upright with felt: B8B94895F01EC9A1",
    "piano with loose timing: DB3DA7D6C61AB0A2",
    "piano with loose timing at half the rate: 1F02AC9CD18CC949",
    "piano with two pairs of microphones: 40A3D7E8168E51DE",
    "piano as an upright without panels, with two pairs of microphones: C9AD8D603CF72A10",
    "struck: 0234BEEF4F2DE0AD",
    "struck with two voices: 85450C3B0E5B3056",
    "struck with partials that build up: B62531BB695BD821",
    "struck with partials of the parameters: 4CEAF17FB9061FA4",
    "drums: E7F74F0395E4FBD6",
    "drums with two voices: 55C14423D7829B42",
    "synthesizer with two voices: 574BC30837CFA37D",
    "synthesizer without drive: F20D70D84E62CADF",
    "resonators with two voices: 1A9F7F19FF2F4143",
    "tuned noise: 2E660F6D08D3B24D",
    "tuned noise with two voices: EEB389EAA0ECB5BD",
    "additive: 94DFA8780EEA2AF2",
    "additive with two voices: 7E5BB48CD0AA5416",
];

#[test]
fn every_platform_gives_the_same_bits() {
    let [(session, _), ..] = sessions();
    let digests = instruments::<f32>().into_iter().map(|(name, make)| {
        let rig = make(session.clone()).moved().steps(192);
        let sounds = sounds(&rig, 192);
        let digest = digest(&rig.run_with(&slices(&sounds), play(&session)));
        format!("{name}: {digest:016X}")
    });
    let digests: Vec<_> = digests.collect();
    assert_eq!(digests, DIGESTS, "{digests:#?}");
}

#[test]
fn nothing_takes_memory() {
    let [(session, _), ..] = sessions();
    for (name, make) in instruments::<f32>() {
        let mut taken = (0, 0);
        let measure = |compute: &mut dyn FnMut()| {
            let info = measure_memory(compute);
            taken = (taken.0 + info.count_total, taken.1 + info.count_current);
        };
        let rig = make(session.clone()).moved().steps(192);
        let sounds = sounds(&rig, 192);
        rig.run_measured(&slices(&sounds), play(&session), measure);
        assert_eq!(taken, (0, 0), "{name}");
    }
}

/// The largest samples there are, beside the notes. The rig looks whether all that comes out are
/// numbers.
fn check_largest<S: Sample>(largest: S) {
    let [_, (session, _), ..] = sessions();
    for (_, make) in instruments::<S>() {
        let rig = make(session.clone()).moved();
        let mut sounds = sounds(&rig, 192);
        for sample in sounds.iter_mut().flatten().flatten() {
            *sample = match *sample {
                zero if zero == S::ZERO => zero,
                sample if sample < S::ZERO => -largest,
                _ => largest,
            };
        }
        if !sounds.is_empty() {
            rig.run_with(&slices(&sounds), play(&session));
        }
    }
}

#[test]
fn the_largest_samples_leave_numbers() {
    check_largest(f32::MAX);
    check_largest(f64::MAX);
}

/// Before a note and after it there is nothing at all, and once it is silent, the core may leave the
/// instrument out. A note takes long to ring out, so each session follows only one of them to its end.
#[test]
fn a_note_begins_at_its_own_sample_and_silence_is_exact() {
    let sessions = sessions();
    for (turn, (session, _)) in sessions.into_iter().enumerate() {
        for (name, make) in instruments::<f64>() {
            let step = session.step().samples();
            let samples = [0, step / 2 + 1, step - 1].into_iter().enumerate();
            for (place, sample) in samples {
                let rings_out = place == turn % 3;
                let steps = if rings_out { 20_000 } else { 250 };
                let rig = make(session.clone()).steps(steps);
                let rate = session.rate();
                let sounds = beside(name, &rig, 200, steps);
                let heard = rig.run_with(&slices(&sounds), |number, time, control| {
                    let mut send = |action| {
                        let sent = control.send_note(NODE, at(time, sample, rate), action);
                        sent.expect("room");
                    };
                    match number {
                        3 => send(start(1, 60.0, 0.8)),
                        200 => send(end(1)),
                        _ => {}
                    }
                });
                let first = 3 * step + sample;
                // By chance its hammers are up to 20 ms late.
                let is_loose = name.contains("loose");
                let late = if is_loose { rate.hz() as usize / 50 } else { 0 };
                let what = format!("{name} at {} Hz, {sample}", rate.hz());
                let begins = |channel: &Vec<f64>| channel.iter().position(|one| *one != 0.0);
                let begins: Vec<_> = heard.sound.iter().map(begins).collect();
                // A sine begins at 0, and its second sample is the first that is heard. At half the rate, a note
                // begins at the next sample that is computed.
                let is_there = |sounds: &Option<usize>| {
                    sounds.is_some_and(|sounds| (first..=first + 1 + late).contains(&sounds))
                };
                // The other microphones of a piano hear it later, up to a few milliseconds.
                let is_right = if name.starts_with("piano") {
                    let most = first + late + rate.hz() as usize / 200;
                    begins.iter().any(is_there)
                        && begins.iter().all(|sounds| {
                            sounds.is_some_and(|sounds| (first..=most).contains(&sounds))
                        })
                } else {
                    begins.iter().all(is_there)
                };
                assert!(is_right, "{what}: {begins:?} instead of {first}");
                for channel in &heard.sound {
                    if rings_out {
                        assert!(heard.awake < steps * step, "{what}: it never rests");
                        let mut after = channel[heard.awake..].iter();
                        assert!(after.all(|one| *one == 0.0), "{what}");
                    }
                }
            }
        }
    }
}

/// Where control steps have 8 samples, and most of the highs are above Nyquist.
#[test]
fn every_instrument_works_at_8_khz() {
    let rate = SampleRate::new(8_000).expect("a valid rate");
    for profile in [Profile::render(), Profile::draft()] {
        let session = Session::new(rate).with_profile(profile);
        for (name, make) in instruments::<f32>() {
            let rig = make(session.clone()).moved().steps(300);
            let sounds = beside(name, &rig, 300, 300);
            let heard = rig.run_with(&slices(&sounds), play(&session));
            let samples = heard.sound.iter().flatten();
            let loudest = samples.fold(0.0, |loudest, one| math::max(loudest, one.abs()));
            assert!((0.01..12.0).contains(&loudest), "{name}: {loudest}");
        }
    }
}

/// A thousand notes at one sample, and again while those of the first ones fade.
#[test]
fn a_thousand_notes_at_once_stay_in_bounds() {
    let [_, (session, _), ..] = sessions();
    for (name, make) in instruments::<f32>() {
        let rig = make(session.clone()).steps(100);
        let sounds = beside(name, &rig, 100, 100);
        let heard = rig.run_with(&slices(&sounds), |number, time, control| {
            let floods = [(3, 0), (20, 5), (20, 6), (21, 0)];
            for (_, sample) in floods.iter().filter(|(step, _)| *step == number) {
                for id in 0..250 {
                    let when = at(time, *sample, session.rate());
                    let id = id + 1_000 * (number + sample) as u64;
                    let pitch = 36.0 + f64::from(u32::try_from(id % 60).expect("few"));
                    control
                        .send_note(NODE, when, start(id, pitch, 0.7))
                        .expect("room");
                }
            }
        });
        for channel in &heard.sound {
            let highest = channel
                .iter()
                .fold(0.0, |most, one| math::max(most, one.abs()));
            // The resonators ring out of white noise, of which only a small part is near a pitch, and
            // tuned noise and the additive instrument take longer to come.
            let least = match name {
                name if name.starts_with("resonators") => 0.02,
                name if name.starts_with("tuned noise") => 0.01,
                name if name.starts_with("additive") => 0.02,
                _ => 0.05,
            };
            assert!((least..8.0).contains(&highest), "{name}: {highest}");
        }
    }
}
