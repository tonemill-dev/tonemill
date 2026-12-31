//! What a listener hears of an effect.

use super::tests::{RATE, engine, falls_silent, opened, peak, run, select, steepest};
use super::*;
use crate::midi::written::{control, key};

fn put(engine: &mut Engine, effect: &str, preset: &str) {
    let effect = effects::find(effect).expect("it is there");
    let put = engine.select_effect(Some(effect), preset);
    put.expect("a preset that is there");
}

fn set(engine: &mut Engine, key: &str, value: &str) {
    let lost = engine.set(Part::Effect, key, value);
    assert_eq!(lost.expect("a valid value"), [""; 0]);
}

/// How loud a sound is, in LUFS.
fn loud(sound: &Computed) -> f64 {
    let mut loudness = Loudness::new(f64::from(RATE));
    let level = 0.001;
    let steady: Vec<_> = (0..sound.channels[0].len())
        .map(|at| if at % 48 < 24 { level } else { -level })
        .collect();
    let steady = [steady.clone(), steady];
    loudness.hear([&steady, &sound.channels], [0.0, 1.0]);
    loudness.difference().expect("enough was heard")
}

/// How many samples of a sound are not those of another one.
fn unlike(one: &[Vec<f32>; 2], other: &[Vec<f32>; 2]) -> usize {
    assert_eq!(one[0].len(), other[0].len());
    let pairs = one.iter().flatten().zip(other.iter().flatten());
    pairs
        .filter(|(one, other)| (*one - *other).abs() > 0.0)
        .count()
}

/// Whoever wants no effect hears the instrument bit for bit, and so does whoever listens without it, at
/// the same place in the music.
#[test]
fn without_an_effect_the_sound_is_what_the_instrument_gives() {
    let mut plain = engine("round-bass", "Bass line");
    // The first graph of a core fades in.
    run(&mut plain, 100);
    plain.play().expect("a valid melody");
    let mut output = Output::default();
    let rate = plain.session().rate();
    let end = Flicks::from_sample(plain.audio.time().sample(rate) + u64::from(RATE), rate);
    plain.play_until(end).expect("a valid melody");
    plain.audio.compute(RATE as usize, &mut output);
    assert!(peak(&output.speakers[0]) > 0.01);
    assert_eq!(unlike(&output.speakers, &output.dry), 0);

    let mut compared = engine("round-bass", "Bass line");
    put(&mut compared, "reverb", "hall");
    compared.set_with(false).expect("it can be left out");
    let mut plain = engine("round-bass", "Bass line");
    plain.select_effect(None, "").expect("nothing");
    let heard = [&mut plain, &mut compared].map(|engine| {
        run(engine, 100);
        engine.play().expect("a valid melody");
        run(engine, 2_000).channels
    });
    assert_eq!(unlike(&heard[0], &heard[1]), 0);
    // What is heard next is not the beginning of a room, as the effect has always run.
    compared.set_with(true).expect("it is there");
    let _ = [&mut plain, &mut compared].map(|engine| run(engine, 20));
    let [dry, wet] = [&mut plain, &mut compared].map(|engine| run(engine, 100).channels);
    let room = dry[0].iter().zip(&wet[0]).map(|(dry, wet)| wet - dry);
    let room = peak(&room.collect::<Vec<_>>());
    assert!(room > 0.02 * peak(&dry[0]), "{room}");
    // It is gone as soon as a fade of 10 ms and what waits before it are over.
    compared.set_with(false).expect("it can be left out");
    let _ = [&mut plain, &mut compared].map(|engine| run(engine, 20));
    let heard = [&mut plain, &mut compared].map(|engine| run(engine, 50).channels);
    assert_eq!(unlike(&heard[0], &heard[1]), 0);
}

#[test]
fn every_effect_is_heard_and_stays_below_the_guard() {
    for effect in EFFECTS {
        let mut presets = types().presets(effect.name).expect("it is there");
        presets.push(Preset::new("", ""));
        for preset in presets {
            let mut engine = engine("", "Chords");
            put(&mut engine, effect.name, &preset.id);
            engine.play().expect("a valid melody");
            let sound = run(&mut engine, 6_000);
            let name = format!("{}, {}", effect.name, preset.id);
            assert!(!sound.is_held_down, "{name}: too loud");
            assert!(peak(&sound.channels[0]) < 1.0, "{name}: too high");
            let louder = engine.loudness.difference().expect("enough was heard");
            assert!((-20.0..10.0).contains(&louder), "{name}: {louder} dB");
            // Beside the sound, it is an addition, and not another sound.
            let [dry, _] = effects::shares(&effect.way(&preset));
            assert!(
                dry == 0.0 || (0.2..3.0).contains(&louder),
                "{name}: {louder} dB"
            );
        }
    }
}

/// Something that a listener does.
type Action = (&'static str, fn(&mut Engine));

/// The bass is so soft that a click would be steeper than anything in it.
#[test]
fn nothing_about_an_effect_makes_a_click() {
    let mut engine = engine("sub-bass", "Long note");
    engine.play().expect("a valid melody");
    run(&mut engine, 500);
    let mut steady = steepest(&run(&mut engine, 500).channels[0]);
    let changes: [Action; 14] = [
        ("hall", |engine| put(engine, "reverb", "hall")),
        // Here nothing of one is in the other, so a step would be as high as the sound.
        ("through", |engine| set(engine, "way", "through")),
        ("without", |engine| engine.set_with(false).expect("it goes")),
        ("with", |engine| engine.set_with(true).expect("it goes")),
        ("again", |engine| engine.set_with(false).expect("it goes")),
        ("and back", |engine| engine.set_with(true).expect("it goes")),
        ("beside", |engine| set(engine, "way", "beside")),
        ("level", |engine| set(engine, "send level", "0")),
        ("equal", |engine| engine.set_equal(true).expect("it goes")),
        ("glue", |engine| put(engine, "compressor", "mix-glue")),
        ("limiter", |engine| put(engine, "limiter", "loud-master")),
        ("ahead", |engine| set(engine, "look ahead", "0.01 seconds")),
        ("bands", |engine| put(engine, "equalizer", "full-bottom")),
        ("none", |engine| {
            engine.select_effect(None, "").expect("it goes");
        }),
    ];
    for (name, change) in changes {
        change(&mut engine);
        let around = steepest(&run(&mut engine, 100).channels[0]);
        let after = steepest(&run(&mut engine, 400).channels[0]);
        assert!(
            around < 1.5 * steady.max(after),
            "{name}: {steady}, {around}, {after}"
        );
        steady = after;
    }
}

/// The room stays when the instrument stops, and whatever plays into it next.
#[test]
fn a_tail_rings_out_until_somebody_silences_it() {
    for (instrument, preset) in [("synthesizer", "sub-bass"), ("noise", ""), ("surf", "")] {
        let mut engine = engine("sub-bass", "Slow line");
        select(&mut engine, instrument, preset);
        put(&mut engine, "reverb", "endless-space");
        engine.play().expect("a valid melody");
        let playing = run(&mut engine, 3_000);
        let steady = steepest(&playing.channels[0]);
        engine.stop().expect("it plays");
        run(&mut engine, 2_000);
        let tail = run(&mut engine, 500);
        let ringing = peak(&tail.channels[0]);
        assert!(ringing > 0.05 * peak(&playing.channels[0]), "{ringing}");

        engine.play().expect("a valid melody");
        let again = run(&mut engine, 300);
        assert!(peak(&again.channels[0][..2_000]) > 0.5 * ringing);
        assert!(steepest(&again.channels[0]) < 1.5 * steady);

        engine.stop().expect("it plays");
        run(&mut engine, 500);
        engine.stop().expect("it rings out");
        let fade = run(&mut engine, 250);
        assert!(steepest(&fade.channels[0]) < 1.5 * steady);
        assert!(peak(&fade.channels[0][..2_400]) > 0.3 * ringing);
        // Nothing of it comes back.
        assert!(
            run(&mut engine, 5_000)
                .channels
                .iter()
                .all(|one| peak(one) == 0.0)
        );
        engine.play().expect("a valid melody");
        assert!(peak(&run(&mut engine, 500).channels[0]) > 0.01);

        // Someone who presses Play during the fade hears the beginning after it.
        for _ in 0..2 {
            engine.stop().expect("it can stop");
            run(&mut engine, 100);
        }
        // Whoever presses Stop once more waits no longer.
        for _ in 0..4 {
            engine.stop().expect("it can stop");
        }
        engine.play().expect("a valid melody");
        let heard = run(&mut engine, 1_000);
        let first = heard.events.iter().find(|event| event.is_strike);
        if let Some(first) = first {
            let since = first.sample
                - (engine.audio.time().sample(engine.session().rate()) - u64::from(RATE));
            assert!((4_800..9_600).contains(&since), "{since}");
        }
        assert!(peak(&heard.channels[0][24_000..]) > 0.01);
    }
}

/// The strings of a piano too, without any effect.
#[test]
fn a_second_stop_silences_an_instrument() {
    let mut engine = engine("", "Broken chords");
    select(&mut engine, "struck", "long-wire");
    engine.play().expect("a valid melody");
    run(&mut engine, 2_000);
    engine.stop().expect("it plays");
    run(&mut engine, 100);
    engine.stop().expect("it rings out");
    run(&mut engine, 250);
    assert_eq!(peak(&run(&mut engine, 1_000).channels[0]), 0.0);
}

#[test]
fn both_can_be_equally_loud() {
    for (effect, preset, instrument) in [
        ("saturation", "fuzz", "synthesizer"),
        ("equalizer", "telephone", "synthesizer"),
        ("delay", "ping-pong", "noise"),
        ("saturation", "fuzz", "surf"),
    ] {
        // One is heard with the effect and one without it, at the same place in the music.
        let mut engines = [true, false].map(|is_with| {
            let mut engine = engine("round-bass", "Bass line");
            select(&mut engine, instrument, "");
            // Far below the guard, which would hold the louder one down.
            let lost = engine.set(Part::Instrument, "level", "-12");
            assert_eq!(lost.expect("a valid value"), [""; 0]);
            put(&mut engine, effect, preset);
            set(&mut engine, "send level", "3");
            engine.set_with(is_with).expect("it is there");
            engine.play().expect("a valid melody");
            run(&mut engine, 8_000);
            engine
        });
        let difference = |engines: &mut [Engine; 2]| {
            // As long as the melody.
            let sounds = engines.each_mut().map(|engine| run(engine, 10_000));
            let [with, without] = sounds.each_ref().map(loud);
            (with - without, sounds[0].louder.expect("enough was heard"))
        };
        let (own, told) = difference(&mut engines);
        assert!(own.abs() > 1.0, "{effect}: {own}");
        assert!((own - told).abs() < 0.5, "{effect}: {own}, {told}");
        for engine in &mut engines {
            engine.set_equal(true).expect("it can be");
            run(engine, 500);
        }
        let (equal, _) = difference(&mut engines);
        assert!(equal.abs() < 0.3, "{effect}: {equal}");
        let [mut engine, _] = engines;
        // What was measured belongs to this effect only.
        put(&mut engine, "limiter", "");
        assert_eq!(engine.gains, [0.0, 1.0]);
        assert_eq!(run(&mut engine, 100).louder, None);
    }
}

#[test]
fn the_measure_follows_what_a_listener_changes() {
    let mut engine = engine("round-bass", "Bass line");
    put(&mut engine, "saturation", "fuzz");
    engine.set_equal(true).expect("it can be");
    engine.play().expect("a valid melody");
    let before = run(&mut engine, 8_000).louder.expect("enough was heard");
    assert!(engine.gains[1] < 0.7, "{:?}", engine.gains);
    engine.set_equal(false).expect("it can be");
    assert_eq!(engine.gains, [0.0, 1.0]);
    // With this it does nothing.
    set(&mut engine, "mix", "0");
    let after = run(&mut engine, 3_000).louder.expect("enough was heard");
    assert!(after.abs() < 0.5 * before, "{before}, {after}");
}

/// Noise, surf and running water have no notes, so nothing rings. They must not go with it.
#[test]
fn what_is_as_good_as_silent_turns_nothing_down() {
    for instrument in ["noise", "surf", "stream"] {
        let mut engine = engine("sub-bass", "Slow line");
        select(&mut engine, instrument, "");
        put(&mut engine, "resonators", "");
        set(&mut engine, "way", "through");
        engine.set_with(false).expect("it is there");
        engine.set_equal(true).expect("it can be");
        engine.play().expect("it sounds");
        run(&mut engine, 2_000);
        assert_eq!(engine.gains, NO_EFFECT);
    }
}

/// Below its ceiling, a limiter only delays the sound, and the page then says that both are as loud.
#[test]
fn a_limiter_holds_down_only_what_is_above_its_ceiling() {
    let mut engine = engine("round-bass", "Bass line");
    put(&mut engine, "limiter", "loud-master");
    engine.play().expect("a valid melody");
    let above = run(&mut engine, 3_000).louder.expect("enough was heard");
    assert!(above.abs() < 0.001, "{above}");
    set(&mut engine, "ceiling", "-24");
    let below = run(&mut engine, 3_000).louder.expect("enough was heard");
    assert!(below < -1.0, "{below}");
}

/// The page switches the output off when nothing comes any more. What still came later would be there at the
/// next Play.
#[test]
fn it_is_not_over_while_the_effect_still_has_something() {
    let mut engine = engine("sub-bass", "Slow line");
    put(&mut engine, "delay", "");
    set(&mut engine, "time 1", "4 seconds");
    set(&mut engine, "feedback", "0");
    engine.play().expect("a valid melody");
    run(&mut engine, 500);
    engine.stop().expect("it plays");
    run(&mut engine, 2_000);
    let pause = run(&mut engine, 500);
    assert!(peak(&pause.channels[0]) < 1e-4 && !pause.is_silent);
    assert!(peak(&run(&mut engine, 2_000).channels[0]) > 0.01);
    assert!(run(&mut engine, 8_000).is_silent);

    // A listener could bring it back at any moment.
    put(&mut engine, "reverb", "endless-space");
    engine.play().expect("a valid melody");
    run(&mut engine, 1_000);
    engine.set_with(false).expect("it is there");
    engine.stop().expect("it plays");
    run(&mut engine, 2_000);
    let hidden = run(&mut engine, 500);
    assert!(peak(&hidden.channels[0]) < 1e-4 && !hidden.is_silent);
    engine.stop().expect("it rings out");
    assert!(run(&mut engine, 500).is_silent);
}

/// The key is up and the pedal holds the string. When the pedal lifts, a piano is told, and no note ends.
#[test]
fn no_note_of_a_piano_hangs_in_an_effect() {
    let track = vec![
        (0, control(1, 64, 127)),
        (0, key(1, 60, 100)),
        (240, key(1, 60, 0)),
        (720, control(1, 64, 0)),
        (480, key(1, 72, 110)),
        (1920, key(1, 72, 0)),
    ];
    // Chosen while the pedal is down, or after it. Then a note is struck that would let the first one ring.
    let [under, after] = [500, 1_200].map(|chosen| {
        let mut engine = opened(std::slice::from_ref(&track));
        select(&mut engine, "piano", "");
        engine.play().expect("a valid file");
        run(&mut engine, chosen);
        put(&mut engine, "resonators", "");
        set(&mut engine, "way", "through");
        run(&mut engine, 1_600 - chosen);
        run(&mut engine, 1_000).channels
    });
    assert!(peak(&after[0]) > 0.001);
    let pairs = under[0].iter().zip(&after[0]);
    let unlike = pairs.map(|(one, other)| (one - other).abs());
    let most = unlike.fold(0.0, f32::max);
    assert!(most < 0.01 * peak(&after[0]), "{most}");
}

/// Notes hang on neither side, whatever changes meanwhile.
#[test]
fn an_effect_that_rings_hears_the_notes() {
    let mut engine = engine("sub-bass", "Broken chords");
    put(&mut engine, "resonators", "");
    set(&mut engine, "way", "through");
    engine.play().expect("a valid melody");
    let heard = peak(&run(&mut engine, 2_000).channels[0]);
    assert!(heard > 0.01, "{heard}");
    let changes: [fn(&mut Engine); 6] = [
        |engine| select(engine, "struck", "soft-mallets"),
        |engine| engine.transpose(7).expect("a valid step"),
        |engine| engine.seek(1.0).expect("a place in it"),
        |engine| select(engine, "piano", ""),
        |engine| set(engine, "voices", "8"),
        |engine| engine.choose("Chords").expect("it is there"),
    ];
    for change in changes {
        change(&mut engine);
        // A note that is held rings at once, and not only the next one.
        let heard = peak(&run(&mut engine, 700).channels[0]);
        assert!(heard > 0.001, "{heard}");
    }
    falls_silent(&mut engine);
    // It also hears a note that began before it came.
    engine.choose("Long note").expect("it is there");
    engine.play().expect("a valid melody");
    engine.select_effect(None, "").expect("it goes");
    run(&mut engine, 500);
    put(&mut engine, "resonators", "");
    set(&mut engine, "way", "through");
    run(&mut engine, 200);
    let heard = peak(&run(&mut engine, 500).channels[0]);
    assert!(heard > 0.001, "{heard}");
    engine.choose("Chords").expect("it is there");
    // Noise, surf and running water have no notes, and end all that were held.
    engine.play().expect("a valid melody");
    for instrument in ["noise", "surf", "stream"] {
        select(&mut engine, "synthesizer", "");
        run(&mut engine, 1_000);
        select(&mut engine, instrument, "");
        run(&mut engine, 5_000);
        assert!(peak(&run(&mut engine, 100).channels[0]) < 1e-4);
    }
}

/// There is no kick here, but the sound can push itself down.
#[test]
fn a_sidechain_hears_the_sound_itself() {
    let mut engine = engine("", "Chords");
    put(&mut engine, "compressor", "duck-to-the-kick");
    set(&mut engine, "threshold", "-40");
    engine.play().expect("a valid melody");
    run(&mut engine, 3_000);
    let louder = engine.loudness.difference().expect("enough was heard");
    assert!(louder < -3.0, "{louder}");
}

#[test]
fn an_effect_comes_with_a_text_and_goes_with_one_that_has_none() {
    let mut engine = engine("round-bass", "Bass line");
    let without = engine.text().expect("a valid sound");
    put(&mut engine, "compressor", "even-bass");
    set(&mut engine, "ratio", "7");
    set(&mut engine, "detector", "peaks");
    set(&mut engine, "way", "beside");
    let with = engine.text().expect("a valid sound");
    // Before the page has made one of each.
    engine.prepare().expect("they can be made");
    for text in [&without, &with, &without, &with] {
        engine.set_with(false).expect("it can be");
        assert_eq!(engine.load(text).expect("a valid text"), [""; 0]);
        assert_eq!(engine.text().as_ref(), Ok(text));
        assert!(engine.is_with());
    }
    let twice = with.replace("[effect]", "[effect]\neffect = reverb\n[effect]");
    let problems = engine.load(&twice).expect("a valid text");
    assert_eq!(problems, ["Of several effects, only the last one counts."]);
    assert_eq!(engine.text(), Ok(with));
    let lost = engine.reset(Part::Effect, "ratio");
    assert_eq!(lost.expect("it is there"), [""; 0]);
    set(&mut engine, "way", "through");
    set(&mut engine, "detector", "mean level");
    let applied = engine.effect().expect("it is there");
    assert_eq!(applied.sound.values.values, applied.origin.values.values);
    assert_eq!(applied.sound.way, applied.origin.way);

    engine.select_effect(None, "").expect("nothing");
    engine
        .set(Part::Effect, "ratio", "7")
        .expect_err("no effect");
    engine.reset(Part::Effect, "ratio").expect_err("no effect");
}
