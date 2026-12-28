//! Short loops to listen to. The instruments of the engine play them, so nothing is a recording.
//!
//! What they sound like changes with the instruments, so no number in a text may depend on it.

use tonemill_core::math;
use tonemill_nodes::drums::{self, Drums};
use tonemill_nodes::struck::{self, Material, Struck};
use tonemill_nodes::synthesizer::{self, Synthesizer};
use tonemill_nodes::tools::VoiceMode;

use crate::rig::{Amount, Hertz, Layout, NoteAction, NoteId, Pitch, Ratio, Rig, Seconds, Sound};
use crate::signal::{loudness, number, whole};

/// All that is listened to has this rate.
pub(crate) const RATE: u32 = 48_000;
/// An eighth note at 100 beats in a minute, in samples.
const EIGHTH: usize = 14_400;
/// Two bars.
pub(crate) const LOOP: usize = 16 * EIGHTH;

/// How loud a loop is by itself, in LUFS. That leaves room for a band that raises it.
const LOUDNESS: f64 = -24.0;

/// Something that plays two bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Drums,
    Bass,
    Vibraphone,
    Pad,
}

/// A note: the eighth in which it begins, how many it lasts, its MIDI pitch and its velocity.
type Played = (f64, f64, f64, f64);

/// The names for a control, and what each plays: parts with their levels against each other.
pub(crate) const NAMES: &[&str] = &["all together", "drums", "bass", "vibraphone", "pad"];

pub(crate) fn named(name: &str) -> Sound<f32> {
    match name {
        "drums" => mix(&[(Part::Drums, 0.0)]),
        "bass" => mix(&[(Part::Bass, 0.0)]),
        "vibraphone" => mix(&[(Part::Vibraphone, 0.0)]),
        "pad" => mix(&[(Part::Pad, 0.0)]),
        _ => mix(&[
            (Part::Drums, 0.0),
            (Part::Bass, -2.0),
            (Part::Vibraphone, -5.0),
            (Part::Pad, -8.0),
        ]),
    }
}

/// Parts at levels in decibels against each other, together as loud as every other loop.
pub(crate) fn mix(parts: &[(Part, f64)]) -> Sound<f32> {
    let mut mixed = vec![vec![0.0; LOOP]; 2];
    for (part, level) in parts {
        add(&mut mixed, &leveled(&part.play(), *level));
    }
    leveled(&mixed, 0.0)
}

fn add(to: &mut Sound<f32>, from: &Sound<f32>) {
    for (to, from) in to.iter_mut().zip(from) {
        for (to, from) in to.iter_mut().zip(from) {
            *to += from;
        }
    }
}

fn leveled(sound: &Sound<f32>, level: f64) -> Sound<f32> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a gain needs no more digits"
    )]
    let gain = math::db_to_gain(LOUDNESS + level - loudness(sound)) as f32;
    let channels = sound.iter();
    channels
        .map(|channel| channel.iter().map(|sample| gain * sample).collect())
        .collect()
}

impl Part {
    fn play(self) -> Sound<f32> {
        match self {
            Self::Drums => ring(
                &Rig::new::<Drums>(RATE, Layout::stereo(), &[], drums::OUT),
                &beat(),
            ),
            Self::Bass => {
                let rig = synthesizer()
                    .with(synthesizer::MODE, VoiceMode::Mono)
                    .with(synthesizer::CUTOFF, Hertz(260.0))
                    .with(synthesizer::DECAY, Seconds(0.5))
                    .with(synthesizer::SUSTAIN, Ratio(0.6));
                ring(&rig, &BASS)
            }
            Self::Vibraphone => {
                let rig = Rig::new::<Struck>(RATE, Layout::stereo(), &[], struck::OUT)
                    .with(struck::MATERIAL, Material::Vibraphone);
                ring(&rig, &MALLETS)
            }
            Self::Pad => {
                let rig = synthesizer()
                    .with(synthesizer::CUTOFF, Hertz(1_800.0))
                    .with(synthesizer::ATTACK, Seconds(0.25))
                    .with(synthesizer::RELEASE, Seconds(0.6));
                ring(&rig, &CHORDS)
            }
        }
    }
}

fn synthesizer() -> Rig<f32> {
    Rig::new::<Synthesizer>(RATE, Layout::stereo(), &[], synthesizer::OUT)
}

const BASS: [Played; 6] = [
    (0.0, 2.5, 33.0, 0.9),
    (3.0, 1.0, 33.0, 0.7),
    (6.0, 1.5, 40.0, 0.7),
    (8.0, 2.5, 29.0, 0.9),
    (11.0, 1.0, 29.0, 0.7),
    (14.0, 1.5, 31.0, 0.7),
];

/// Every other note is struck hard.
const MALLETS: [Played; 10] = [
    (0.0, 3.0, 76.0, 0.9),
    (1.0, 3.0, 72.0, 0.4),
    (2.5, 3.0, 79.0, 0.9),
    (4.0, 3.0, 71.0, 0.4),
    (5.5, 2.5, 74.0, 0.9),
    (8.0, 3.0, 72.0, 0.9),
    (9.0, 3.0, 69.0, 0.4),
    (10.5, 3.0, 76.0, 0.9),
    (12.0, 3.0, 67.0, 0.4),
    (13.5, 2.5, 71.0, 0.9),
];

const CHORDS: [Played; 8] = [
    (0.0, 7.5, 57.0, 0.6),
    (0.0, 7.5, 60.0, 0.6),
    (0.0, 7.5, 64.0, 0.6),
    (0.0, 7.5, 67.0, 0.6),
    (8.0, 7.5, 53.0, 0.6),
    (8.0, 7.5, 57.0, 0.6),
    (8.0, 7.5, 60.0, 0.6),
    (8.0, 7.5, 64.0, 0.6),
];

fn beat() -> Vec<Played> {
    const KICK: f64 = 36.0;
    const SNARE: f64 = 38.0;
    const HAT: f64 = 42.0;
    let kicks = [0.0, 5.0, 8.0, 10.0].map(|at| (at, 1.0, KICK, 0.95));
    let snares = [4.0, 12.0].map(|at| (at, 1.0, SNARE, 0.85));
    let hats = (0..16).map(|at| (f64::from(at), 0.5, HAT, if at % 2 == 0 { 0.7 } else { 0.4 }));
    kicks.into_iter().chain(snares).chain(hats).collect()
}

/// Plays two bars and lets them ring. What rings on beyond the end is added to the beginning, so
/// that the loop has no seam.
fn ring(rig: &Rig<f32>, notes: &[Played]) -> Sound<f32> {
    let mut events = Vec::new();
    for (id, (at, length, pitch, velocity)) in (0..).map(NoteId).zip(notes) {
        let place = |eighths: f64| whole(eighths * number(EIGHTH));
        let pitch = Pitch::new(*pitch).expect("a pitch");
        let velocity = Amount::clamped(*velocity);
        events.push((
            place(*at),
            NoteAction::Start {
                id,
                pitch,
                velocity,
            },
        ));
        let velocity = Amount::HALF;
        events.push((place(at + length), NoteAction::End { id, velocity }));
    }
    events.sort_by_key(|(sample, _)| *sample);
    let mut heard = rig.perform(&events, 2 * LOOP);
    for channel in &mut heard {
        let rest = channel.split_off(LOOP);
        for (to, from) in channel.iter_mut().zip(rest) {
            *to += from;
        }
    }
    heard
}

/// What a node makes of a loop that has run for some time: it hears the loop so many times `before`,
/// and then once more, which counts. Once is enough for a node whose memory is shorter than the loop.
/// One with a long echo needs more. `play` gets the whole sound of each input.
pub(crate) fn looped(
    sounds: &[&Sound<f32>],
    before: usize,
    play: impl FnOnce(&[&[Vec<f32>]]) -> Sound<f32>,
) -> Sound<f32> {
    /// The loop begins once more after that, for a node that hears a little ahead.
    const AHEAD: usize = 4_800;
    let samples = (before + 1) * LOOP + AHEAD;
    let longer = |channel: &Vec<f32>| channel.iter().copied().cycle().take(samples).collect();
    let longer: Vec<Sound<f32>> = sounds
        .iter()
        .map(|sound| sound.iter().map(longer).collect())
        .collect();
    let longer: Vec<_> = longer.iter().map(Vec::as_slice).collect();
    let mut heard = play(&longer);
    for channel in &mut heard {
        channel.drain(..before * LOOP);
        channel.truncate(LOOP);
    }
    heard
}

/// Both sounds at once.
pub(crate) fn together(mut one: Sound<f32>, other: &Sound<f32>) -> Sound<f32> {
    add(&mut one, other);
    one
}
