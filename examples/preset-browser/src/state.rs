//! What the page is told about the instruments and effects, and about those that play.

use tonemill::data::Content;
use tonemill::parameter::{Description, Kind, Number, Scale, Value};
use tonemill::preset::Preset;
use tonemill::registry::Registry;
use tonemill::unit::NoteValue;

use crate::effects::EFFECTS;
use crate::engine::{Computed, Engine, Opened, Reach, SPEEDS, TEMPOS, TRANSPOSITIONS};
use crate::instruments::INSTRUMENTS;
use crate::json::Json;
use crate::midi::MOST_BYTES;
use crate::score::Score;
use crate::text::{At, Described, Sound};

/// All instruments with their presets and melodies, all effects, and the lengths of notes that have a
/// name.
pub(crate) fn catalog(types: &Registry<f32>) -> Json {
    let instruments = INSTRUMENTS.iter().map(|instrument| {
        let suggestion = |preset: &Preset| {
            let melody = instrument.suggestion(preset);
            ("melody", melody.map_or(Json::Null, Json::text))
        };
        let presets = types.presets(instrument.name).unwrap_or_default();
        let presets = presets.iter().map(|one| {
            let mut told = preset(one);
            told.push(suggestion(one));
            Json::Object(told)
        });
        let melodies = instrument.melodies.iter().map(|melody| {
            Json::Object(vec![
                ("name", Json::text(melody.name)),
                ("group", Json::text(melody.group)),
                ("text", Json::text(melody.text)),
                ("uses", Json::list(Score::of(melody).uses().map(Json::Bool))),
            ])
        });
        Json::Object(vec![
            ("name", Json::text(instrument.name)),
            (
                "text",
                Json::text(types.text(instrument.name).unwrap_or_default()),
            ),
            ("isKit", Json::Bool(instrument.is_kit)),
            ("takesNotes", Json::Bool(instrument.takes_notes())),
            suggestion(&Preset::new("", "")),
            ("presets", Json::list(presets)),
            ("melodies", Json::list(melodies)),
        ])
    });
    let effects = EFFECTS.iter().map(|effect| {
        let presets = types.presets(effect.name).unwrap_or_default();
        let presets = presets.iter().map(|one| Json::Object(preset(one)));
        Json::Object(vec![
            ("name", Json::text(effect.name)),
            (
                "text",
                Json::text(types.text(effect.name).unwrap_or_default()),
            ),
            ("note", Json::text(effect.note)),
            ("presets", Json::list(presets)),
        ])
    });
    let notes = NoteValue::ALL.iter().map(|value| {
        Json::list([
            Json::text(value.to_string()),
            Json::Number(value.length().0),
        ])
    });
    Json::Object(vec![
        ("instruments", Json::list(instruments)),
        ("effects", Json::list(effects)),
        ("notes", Json::list(notes)),
        ("tempos", Json::list(TEMPOS.map(Json::from))),
        ("speeds", Json::list(SPEEDS.map(Json::from))),
        ("mostBytes", count(MOST_BYTES)),
        (
            "transpositions",
            Json::list(TRANSPOSITIONS.map(|end| Json::Number(end.into()))),
        ),
    ])
}

/// What people read about a preset.
fn preset(preset: &Preset) -> Vec<(&'static str, Json)> {
    vec![
        ("id", Json::text(&*preset.id)),
        ("name", Json::text(&*preset.name)),
        ("category", Json::text(&*preset.category)),
        ("text", Json::text(&*preset.text)),
    ]
}

/// A sound with its controls, and for each of them its value and that of the sound where it began.
fn node(
    described: &Described,
    sound: &Sound,
    origin: &Sound,
    headings: &[(&str, &'static str)],
) -> Vec<(&'static str, Json)> {
    let mut heading = "";
    let (mut controls, mut values) = (Vec::new(), Vec::new());
    for (kin, descriptions) in described.lists() {
        for one in descriptions {
            heading = heading_at(headings, one.name()).unwrap_or(heading);
            controls.push(control(one, heading));
            let places = (0..one.count().unwrap_or(1)).map(|place| {
                let at = At {
                    name: one.name().to_owned(),
                    place,
                    kin,
                };
                let of = |sound: &Sound| {
                    let value = sound.value(&at).or_else(|| one.default_value(place));
                    value.map_or(Json::Null, |value| plain(value, sound))
                };
                Json::list([of(sound), of(origin)])
            });
            values.push(Json::list(places));
        }
    }
    vec![
        ("name", Json::text(sound.node)),
        ("preset", Json::text(&*sound.values.id)),
        ("controls", Json::List(controls)),
        ("values", Json::List(values)),
    ]
}

/// The instrument and the effect, what is played, and what the last command could not do.
pub(crate) fn state(engine: &Engine, problems: Vec<String>) -> Result<Json, String> {
    let instrument = engine.instrument();
    let (described, of_effect) = engine.described()?;
    let effect = engine.effect().zip(of_effect.as_ref());
    let effect = effect
        .map(|(one, described)| node(described, &one.sound, &one.origin, one.effect.headings));
    let (length, place) = engine.place();
    let (sound, origin) = (engine.sound(), engine.origin());
    Ok(Json::Object(vec![
        (
            "instrument",
            Json::Object(node(&described, sound, origin, instrument.headings)),
        ),
        ("effect", effect.map_or(Json::Null, Json::Object)),
        ("isWith", Json::Bool(engine.is_with())),
        ("isEqual", Json::Bool(engine.is_equal())),
        ("louder", engine.louder().map_or(Json::Null, Json::Number)),
        (
            "melody",
            engine
                .melody()
                .map_or(Json::Null, |melody| Json::text(melody.name)),
        ),
        (
            "file",
            engine.file().map_or(Json::Null, |opened| {
                file(opened, instrument.is_kit, engine.score())
            }),
        ),
        ("length", Json::Number(length)),
        ("place", Json::Number(place)),
        ("reach", reach(engine.reach())),
        ("problems", Json::list(problems.into_iter().map(Json::Text))),
    ]))
}

/// A file, and which of its parts are played.
fn file(opened: &Opened, is_kit: bool, score: &Score) -> Json {
    let parts = opened.file.parts.iter().zip(opened.chosen(is_kit));
    let parts = parts.map(|(part, is_chosen)| {
        Json::Object(vec![
            ("name", Json::text(&*part.name)),
            ("track", count(part.track)),
            ("channel", Json::from(u32::from(part.channel))),
            ("isDrums", Json::Bool(part.is_drums)),
            ("notes", count(part.notes)),
            ("isChosen", Json::Bool(*is_chosen)),
        ])
    });
    Json::Object(vec![
        ("isDamaged", Json::Bool(opened.file.is_damaged)),
        ("uses", Json::list(score.uses().map(Json::Bool))),
        ("parts", Json::list(parts)),
    ])
}

fn count(things: usize) -> Json {
    u32::try_from(things).map_or(Json::Null, Json::from)
}

fn reach(reach: Reach) -> Json {
    let keys = |keys: [i32; 2]| Json::list(keys.map(|key| Json::Number(key.into())));
    Json::Object(vec![
        ("keys", reach.keys.map_or(Json::Null, keys)),
        ("leftOut", count(reach.left_out)),
        ("all", count(reach.all)),
    ])
}

fn heading_at(headings: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    let mut headings = headings.iter();
    Some(headings.find(|(first, _)| *first == name)?.1)
}

/// A control as the engine describes it.
fn control(one: &Description, heading: &str) -> Json {
    let mut control = vec![
        ("name", Json::text(one.name())),
        ("text", Json::text(one.text())),
        ("heading", Json::text(heading)),
        ("count", one.count().map_or(Json::Null, Json::from)),
    ];
    match one.kind() {
        #[expect(clippy::cast_precision_loss, reason = "their ranges are short")]
        Kind::Whole { low, high, .. } => {
            let ends = [low, high].map(|end| Json::Number(*end as f64));
            control.push(("whole", Json::list(ends)));
        }
        Kind::Choice { names, .. } => {
            control.push(("choices", Json::list(names.iter().map(Json::text))));
        }
        Kind::Switch => control.push(("isSwitch", Json::Bool(true))),
        Kind::Data(Content::Numbers { meaning }) => control.push(("list", Json::text(meaning))),
        // A kind that the page does not know has no units either, and is shown without a control.
        kind => control.push(("units", Json::list(kind.numbers().map(number)))),
    }
    Json::Object(control)
}

fn number(number: &Number) -> Json {
    let step = number.step.filter(|step| step.unit == number.unit);
    Json::Object(vec![
        ("unit", Json::text(number.unit.to_string())),
        ("low", Json::Number(number.low)),
        ("high", Json::Number(number.high)),
        (
            "isLogarithmic",
            Json::Bool(number.scale == Scale::Logarithmic),
        ),
        (
            "step",
            step.map_or(Json::Null, |step| Json::Number(step.size)),
        ),
    ])
}

/// A value for the page. A number comes with its unit, and silence is one without a number.
fn plain(value: &Value, sound: &Sound) -> Json {
    match value {
        Value::Number { number, unit } => {
            Json::list([Json::Number(*number), Json::text(unit.to_string())])
        }
        #[expect(clippy::cast_precision_loss, reason = "their ranges are short")]
        Value::Whole(number) => Json::Number(*number as f64),
        Value::Choice(name) => Json::text(name),
        Value::Switch(on) => Json::Bool(*on),
        Value::Data(id) => {
            let numbers = sound.numbers(*id).iter().map(f64::to_string);
            Json::Text(numbers.collect::<Vec<_>>().join(", "))
        }
        _ => Json::Null,
    }
}

/// What belongs to some sound.
pub(crate) fn computed(computed: &Computed) -> Json {
    let events = computed.events.iter().map(|event| {
        #[expect(clippy::cast_precision_loss, reason = "exact for thousands of years")]
        let sample = Json::Number(event.sample as f64);
        let held = event.held.iter().map(|note| {
            let all = [note.hertz, note.bend, note.pressure, note.timbre];
            Json::list(all.map(Json::Number))
        });
        Json::Object(vec![
            ("sample", sample),
            ("held", Json::list(held)),
            ("pedal", Json::Number(event.pedal)),
            ("isStrike", Json::Bool(event.is_strike)),
        ])
    });
    Json::Object(vec![
        ("events", Json::list(events)),
        ("place", computed.place.map_or(Json::Null, Json::Number)),
        ("isHeldDown", Json::Bool(computed.is_held_down)),
        ("louder", computed.louder.map_or(Json::Null, Json::Number)),
        ("isSilent", Json::Bool(computed.is_silent)),
        (
            "reports",
            Json::list(computed.reports.iter().map(Json::text)),
        ),
    ])
}
