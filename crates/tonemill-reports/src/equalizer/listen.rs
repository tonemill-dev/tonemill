//! What a reader can listen to: two versions of a sound each.

use tonemill_core::math;
use tonemill_nodes::equalizer;

use super::measure::{Band, Reaction, five_bands, in_a_row};
use crate::music::{self, LOOP, Part, RATE, looped};
use crate::report::Settings;
use crate::rig::{Decibels, Layout, Rig, Sound};
use crate::signal::{number, samples, sine, whole_cycles};

/// Five bands on a whole mix.
pub(crate) fn mix(settings: &Settings<'_>) -> [Sound<f32>; 2] {
    let sound = music::named("all together");
    let bands = five_bands(settings).map(|(_, band)| band);
    let rig = in_a_row(&bands, RATE, Layout::stereo());
    let heard = looped(&[&sound], 1, |sound| rig.play(sound[0]));
    [sound, heard]
}

/// Any band on any part of the mix.
pub(crate) fn one_band(settings: &Settings<'_>) -> [Sound<f32>; 2] {
    let sound = music::named(settings.choice("sound"));
    let rig: Rig<f32> = Band::of(settings).alone(RATE, Layout::stereo());
    let heard = looped(&[&sound], 1, |sound| rig.play(sound[0]));
    [sound, heard]
}

/// A bass and a pad whose low end gives way to the drums, which play beside them.
pub(crate) fn making_room(settings: &Settings<'_>) -> [Sound<f32>; 2] {
    let drums = music::mix(&[(Part::Drums, 0.0)]);
    let rest = music::mix(&[(Part::Bass, 0.0), (Part::Pad, -8.0)]);
    let reaction = Reaction {
        threshold: settings.number("threshold"),
        ratio: settings.number("ratio"),
        attack: settings.number("attack"),
        release: settings.number("release"),
    };
    let shelf = Band::new(equalizer::Kind::LowShelf, 150.0, 0.0, 0.707);
    let rig: Rig<f32> = reaction.put(shelf.alone(RATE, Layout::stereo()));
    let rig = rig.with(equalizer::EXTERNAL.at(0), true);
    let heard = looped(&[&rest, &drums], 1, |sounds| {
        rig.play_moving(sounds, |_, _| {})
    });
    [
        music::together(rest, &drums),
        music::together(heard, &drums),
    ]
}

/// A soft low sound whose bass is raised and lowered again and again, in a line and at once.
pub(crate) fn leap(settings: &Settings<'_>) -> [Sound<f32>; 2] {
    // Whole cycles fit into the loop, so that it has no seam.
    let sine = |hertz: f64| sine(whole_cycles(hertz, RATE, LOOP), RATE, LOOP);
    let tones = sine(110.0).into_iter().zip(sine(331.0));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "sound needs no more digits"
    )]
    let tones: Vec<_> = tones
        .map(|(low, high)| (0.03 * low + 0.015 * high) as f32)
        .collect();
    let sound = vec![tones.clone(), tones];
    let gain = settings.number("gain");
    let shelf = Band::new(equalizer::Kind::LowShelf, 300.0, 0.0, 0.707);
    let rig: Rig<f32> = shelf.alone(RATE, Layout::stereo());
    let step = rig.step();
    let play = |length: usize| {
        looped(&[&sound], 1, |sound| {
            rig.play_moving(sound, |place, hand| {
                // Up and down four times.
                let half = LOOP / 8;
                let sample = place * step;
                let way = number(sample % half + step) / number(length.max(1));
                let way = math::min(way, 1.0);
                let share = if sample / half % 2 == 0 {
                    way
                } else {
                    1.0 - way
                };
                hand.turn(equalizer::GAIN.at(0), Decibels(share * gain));
            })
        })
    };
    [play(samples(settings.number("time"), RATE)), play(0)]
}
