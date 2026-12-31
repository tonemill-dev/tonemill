//! A sound as text, to share it or to keep it: every value that differs from the defaults of its
//! instrument and of its effect, by the names and in the units of the engine.
//!
//! ```text
//! Tonemill settings 1
//!
//! instrument = synthesizer
//! preset = round-bass
//!
//! [settings]
//! voices = 4
//!
//! [parameters]
//! mode = legato
//! wave 2 = sine
//! cutoff = 480 hertz
//!
//! [effect]
//! effect = reverb
//! preset = hall
//! way = beside
//! send level = -10 decibels
//!
//! [parameters]
//! decay = 2.6 seconds
//! ```
//!
//! Without an effect, the text ends before that heading, and its version is 1.
//!
//! A line that says something unknown, or a value that is not possible, is left out and reported, and
//! all others count. So a text can be read by a version that knows more or less than the one that
//! wrote it. Texts come from strangers, so their size is bounded, and nothing in them is trusted.

use std::fmt::Write as _;

use tonemill::data::{Content, Data, DataId};
use tonemill::node::Session;
use tonemill::parameter::{Description, Descriptions, Key, Kind, Value, Values};
use tonemill::preset::Preset;
use tonemill::registry::Registry;
use tonemill::unit::Unit;

use crate::effects::{self, Effect};
use crate::instruments::{self, Instrument};

/// The first words of every text. The version of the form follows them.
const HEAD: &str = "Tonemill settings";
/// Rises when a text could be misunderstood by a program that knows only the one before. The second one
/// can have an effect, whose values have names that instruments use as well.
const VERSION: u32 = 2;
/// What is written for a sound without an effect, so that every program can read it.
const WITHOUT_EFFECT: u32 = 1;
/// Everything after this line is about the effect.
const EFFECT: &str = "[effect]";
/// The longest text that is read, in bytes. The longest one that is written is a fifth of this.
const LONGEST: usize = 64 * 1024;
/// The longest list of numbers, which is more harmonics than anybody hears.
const MOST_NUMBERS: usize = 1024;
/// How many problems are told one by one.
const MOST_PROBLEMS: usize = 20;
/// The level at which nothing is heard.
const SILENCE: &str = "silence";

/// The values that an instrument or an effect has. As in every preset, only what differs from the
/// defaults is there.
#[derive(Debug, Clone)]
pub(crate) struct Sound {
    /// The name of its type.
    pub(crate) node: &'static str,
    /// What the page adds for an [effect](effects::placing).
    pub(crate) way: Values,
    /// Its id is that of the preset from which this sound began, or empty.
    pub(crate) values: Preset,
}

/// What a text is about.
#[derive(Debug)]
pub(crate) struct Sounds {
    pub(crate) instrument: (&'static Instrument, Sound),
    pub(crate) effect: Option<(&'static Effect, Sound)>,
}

/// What an instrument or an effect can be told, with the settings that a sound has.
#[derive(Debug)]
pub(crate) struct Described {
    pub(crate) way: Descriptions,
    pub(crate) settings: Descriptions,
    pub(crate) parameters: Descriptions,
}

/// To what a value belongs: to the page, or to the node, which can move a parameter but no setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kin {
    Way,
    Setting,
    Parameter,
}

/// Where a value belongs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) name: String,
    /// Counted from 0.
    pub(crate) place: u32,
    pub(crate) kin: Kin,
}

impl Described {
    pub(crate) fn new(
        sound: &Sound,
        types: &Registry<f32>,
        session: &Session,
    ) -> Result<Self, String> {
        let name = sound.node;
        let settings = types.settings(name).ok_or("its type is not there")?;
        let node = types.describe(name, &sound.values.settings, session);
        Ok(Self {
            way: effects::placing(name),
            settings: settings.clone(),
            parameters: node
                .map_err(|error| error.to_string())?
                .parameters()
                .clone(),
        })
    }

    /// All of it, in the order in which people see it.
    pub(crate) const fn lists(&self) -> [(Kin, &Descriptions); 3] {
        [
            (Kin::Way, &self.way),
            (Kin::Setting, &self.settings),
            (Kin::Parameter, &self.parameters),
        ]
    }

    /// The description for a key as [`key`] writes it, and where its value belongs.
    pub(crate) fn find(&self, key: &str) -> Option<(&Description, At)> {
        self.lists().into_iter().find_map(|(kin, descriptions)| {
            let (one, place) = descriptions.iter().find_map(|one| {
                let rest = key.strip_prefix(one.name())?;
                match one.count() {
                    None => rest.is_empty().then_some((one, 0)),
                    Some(count) => {
                        let number: u32 = rest.strip_prefix(' ')?.parse().ok()?;
                        (1..=count).contains(&number).then(|| (one, number - 1))
                    }
                }
            })?;
            let name = one.name().to_owned();
            Some((one, At { name, place, kin }))
        })
    }
}

/// The name under which a value stands in a text. Where there are several, they count from 1.
fn key(one: &Description, place: u32) -> String {
    match one.count() {
        None => one.name().to_owned(),
        Some(_) => format!("{} {}", one.name(), place + 1),
    }
}

impl Sound {
    /// The defaults.
    pub(crate) fn new(node: &'static str) -> Self {
        Self {
            node,
            way: Values::new(),
            values: Preset::new("", ""),
        }
    }

    const fn list(&self, kin: Kin) -> &Values {
        match kin {
            Kin::Way => &self.way,
            Kin::Setting => &self.values.settings,
            Kin::Parameter => &self.values.values,
        }
    }

    pub(crate) fn value(&self, at: &At) -> Option<&Value> {
        self.list(at.kin).by_name(&at.name, at.place)
    }

    /// The numbers under an id that a setting names.
    pub(crate) fn numbers(&self, id: DataId) -> &[f64] {
        let data = self.values.data.iter().find(|(known, _)| *known == id);
        match data {
            Some((_, Data::Numbers(numbers))) => numbers,
            _ => &[],
        }
    }

    /// Puts a value in its place, or takes away the one that is there, which leaves the default.
    pub(crate) fn put(&mut self, at: &At, value: Option<(Value, Option<Data>)>) {
        let values = match at.kin {
            Kin::Way => &mut self.way,
            Kin::Setting => &mut self.values.settings,
            Kin::Parameter => &mut self.values.values,
        };
        match value {
            Some((value, data)) => {
                if let (Value::Data(id), Some(data)) = (&value, data) {
                    self.values.data.push((*id, data));
                }
                values.insert_by_name(&at.name, at.place, value);
            }
            None => *values = kept(values, |name, place| (name, place) != (&at.name, at.place)),
        }
        let settings = &self.values.settings;
        let is_named = |id| {
            settings
                .iter()
                .any(|(_, _, value)| *value == Value::Data(id))
        };
        self.values.data.retain(|(id, _)| is_named(*id));
        self.values.data.sort_by_key(|(id, _)| *id);
        self.values.data.dedup_by_key(|(id, _)| *id);
    }

    /// Takes away the values of parameters that are not there with these settings, and says which.
    pub(crate) fn forget_unknown(&mut self, described: &Described) -> Vec<String> {
        let is_there = |name: &str, place| {
            let one = described.parameters.get(name);
            one.is_some_and(|one| one.default_value(place).is_some())
        };
        let all = self.values.values.iter();
        let lost = all.filter(|(name, place, _)| !is_there(name, *place));
        let lost: Vec<_> = lost
            .map(|(name, place, _)| format!("{name} {}", place + 1))
            .collect();
        if !lost.is_empty() {
            self.values.values = kept(&self.values.values, is_there);
        }
        lost
    }

    /// Reads a value from a text and puts it into its place.
    pub(crate) fn read_value(
        &mut self,
        described: &Described,
        key: &str,
        text: &str,
    ) -> Result<At, String> {
        let (one, at) = described.find(key).ok_or("it is not known here")?;
        let read = read_value(one, &at, text)?;
        let default = one.default_value(at.place);
        let differs = read.filter(|(value, _)| Some(value) != default);
        self.put(&at, differs);
        Ok(at)
    }

    /// The lines after the name of the node.
    fn write(&self, text: &mut String, described: &Described) {
        if !self.values.id.is_empty() {
            let _ = writeln!(text, "preset = {}", self.values.id);
        }
        for (kin, descriptions) in described.lists() {
            let mut title = match kin {
                Kin::Way => None,
                Kin::Setting => Some("settings"),
                Kin::Parameter => Some("parameters"),
            };
            for one in descriptions {
                for place in 0..one.count().unwrap_or(1) {
                    let value = self.list(kin).by_name(one.name(), place);
                    let Some(value) = value.and_then(|value| self.value_text(value)) else {
                        continue;
                    };
                    if let Some(title) = title.take() {
                        let _ = writeln!(text, "\n[{title}]");
                    }
                    let _ = writeln!(text, "{} = {value}", key(one, place));
                }
            }
        }
    }

    /// `None` for what has no text, as a layout, which nothing on the page asks for.
    fn value_text(&self, value: &Value) -> Option<String> {
        Some(match value {
            Value::Number { number, .. } if *number == f64::NEG_INFINITY => SILENCE.to_owned(),
            Value::Number {
                number,
                unit: Unit::Plain,
            } => number.to_string(),
            Value::Number { number, unit } => format!("{number} {unit}"),
            Value::Whole(number) => number.to_string(),
            Value::Choice(name) => name.clone(),
            Value::Switch(on) => if *on { "on" } else { "off" }.to_owned(),
            Value::Data(id) => {
                let numbers = self.numbers(*id).iter().map(f64::to_string);
                numbers.collect::<Vec<_>>().join(", ")
            }
            _ => return None,
        })
    }
}

/// The whole text of an instrument and of an effect behind it.
pub(crate) fn write(
    (instrument, described): (&Sound, &Described),
    effect: Option<(&Sound, &Described)>,
) -> String {
    let version = effect.map_or(WITHOUT_EFFECT, |_| VERSION);
    let mut text = format!(
        "{HEAD} {version}\n\n\
         # What is not here is at its default, whatever the preset says.\n\
         # Where there are several, they count from 1. In Rust, 1 is at(0).\n\n\
         instrument = {}\n",
        instrument.node
    );
    instrument.write(&mut text, described);
    if let Some((effect, described)) = effect {
        let _ = write!(text, "\n{EFFECT}\neffect = {}\n", effect.node);
        effect.write(&mut text, described);
    }
    text
}

/// Those values that belong somewhere.
fn kept(values: &Values, stays: impl Fn(&str, u32) -> bool) -> Values {
    let mut kept = Values::new();
    for (name, place, value) in values.iter().filter(|(name, place, _)| stays(name, *place)) {
        kept.insert_by_name(name, place, value.clone());
    }
    kept
}

/// Reads a value of this kind. `None` for a list without numbers, which is no list at all.
fn read_value(
    one: &Description,
    at: &At,
    text: &str,
) -> Result<Option<(Value, Option<Data>)>, String> {
    let text = text.trim();
    let whole = || text.parse().map_err(|_| "it has to be a whole number");
    let value = match one.kind() {
        Kind::Whole { .. } => Value::Whole(whole()?),
        Kind::Choice { names, .. } if names.iter().any(|name| name == text) => {
            Value::Choice(text.to_owned())
        }
        Kind::Choice { .. } => return Err(format!("there is no choice “{}”", short(text))),
        Kind::Switch => match text {
            "on" => Value::Switch(true),
            "off" => Value::Switch(false),
            _ => return Err("it has to be on or off".to_owned()),
        },
        Kind::Data(Content::Numbers { .. }) => return read_numbers(text),
        kind => read_number(kind, text)?,
    };
    // The core knows best what is possible.
    let mut single = Values::new();
    single.insert_by_name(&at.name, at.place, value.clone());
    let checked = Descriptions::settings([one.clone()]);
    let checked = checked
        .map_err(|error| error.to_string())?
        .complete(&single);
    checked.map_err(|error| match error.errors() {
        [error, ..] => error.kind.to_string(),
        [] => error.to_string(),
    })?;
    Ok(Some((value, None)))
}

/// Reads a number and its unit. Without a unit it is in that of the node.
fn read_number(kind: &Kind, text: &str) -> Result<Value, String> {
    let units: Vec<_> = kind.numbers().map(|number| number.unit).collect();
    let Some(&own) = units.first() else {
        return Err("this page cannot change it".to_owned());
    };
    if text == SILENCE {
        let number = f64::NEG_INFINITY;
        return Ok(Value::Number { number, unit: own });
    }
    let (number, unit) = text.split_once(' ').unwrap_or((text, ""));
    let number = number.parse().map_err(|_| "it has to be a number")?;
    let unit = match unit.trim() {
        "" => own,
        name => {
            let known = units.iter().find(|unit| unit.to_string() == name);
            *known.ok_or_else(|| {
                let units: Vec<_> = units.iter().map(Unit::to_string).collect();
                format!("it has to be in {}", units.join(" or "))
            })?
        }
    };
    Ok(Value::Number { number, unit })
}

fn read_numbers(text: &str) -> Result<Option<(Value, Option<Data>)>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let numbers = text.split(',').take(MOST_NUMBERS + 1);
    let numbers: Result<Vec<f64>, _> = numbers.map(|number| number.trim().parse()).collect();
    let numbers = numbers.map_err(|_| "it has to be numbers with commas between them")?;
    if numbers.len() > MOST_NUMBERS {
        return Err(format!("it has more than {MOST_NUMBERS} numbers"));
    }
    if numbers.iter().any(|number| !number.is_finite()) {
        return Err("one of its numbers is not finite".to_owned());
    }
    // The core has the rule by which the id follows from the numbers.
    let list = Preset::new("", "").with_numbers(Key::new("numbers"), &numbers);
    let data = list.data.into_iter().next();
    Ok(data.map(|(id, data)| (Value::Data(id), Some(data))))
}

/// What a text says about an instrument or about an effect.
#[derive(Default)]
struct Said<'a> {
    name: Option<&'a str>,
    preset: Option<&'a str>,
    values: Vec<(&'a str, &'a str)>,
}

/// Reads a text: what it is about, and what of the text does not count, for people.
///
/// # Errors
///
/// If it is no such text, or for an instrument that is not there.
pub(crate) fn read(
    text: &str,
    types: &Registry<f32>,
    session: &Session,
) -> Result<(Sounds, Vec<String>), String> {
    if text.len() > LONGEST {
        return Err(format!("The text is longer than {} kB.", LONGEST / 1024));
    }
    let mut problems = Vec::new();
    // Some programs begin a file with a mark that nobody sees.
    let lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let mut lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
    let version = lines.next().and_then(|line| line.strip_prefix(HEAD));
    let version: u32 = version
        .and_then(|version| version.trim().parse().ok())
        .ok_or_else(|| format!("These are no settings: the first line has to be “{HEAD} 1”."))?;
    if version > VERSION {
        problems
            .push("The text is from a later version, and may mean more than is read.".to_owned());
    }

    let (mut of_instrument, mut of_effect) = (Said::default(), None);
    for line in lines {
        let (said, own) = match &mut of_effect {
            Some(said) => (said, "effect"),
            None => (&mut of_instrument, "instrument"),
        };
        match line
            .split_once('=')
            .map(|(key, value)| (key.trim(), value.trim()))
        {
            Some((key, name)) if key == own => said.name = Some(name),
            Some(("preset", id)) => said.preset = Some(id),
            Some(value) => said.values.push(value),
            None if line == EFFECT => {
                if of_effect.replace(Said::default()).is_some() {
                    problems.push("Of several effects, only the last one counts.".to_owned());
                }
            }
            None if matches!(line, "[settings]" | "[parameters]") => {}
            None => problems.push(format!("“{}” is not understood.", short(line))),
        }
    }
    let name = of_instrument
        .name
        .ok_or("The text does not say for which instrument it is.")?;
    let instrument = instruments::find(name)
        .ok_or_else(|| format!("There is no instrument “{}” here.", short(name)))?;
    let sound = of_instrument.read(instrument.name, types, session, &mut problems)?;
    let mut sounds = Sounds {
        instrument: (instrument, sound),
        effect: None,
    };
    if let Some(said) = of_effect {
        let name = said.name.unwrap_or_default();
        match effects::find(name) {
            Some(effect) => {
                let sound = said.read(effect.name, types, session, &mut problems)?;
                sounds.effect = Some((effect, sound));
            }
            None => problems.push(format!("There is no effect “{}” here.", short(name))),
        }
    }
    if problems.len() > MOST_PROBLEMS {
        let more = problems.len() - MOST_PROBLEMS;
        problems.truncate(MOST_PROBLEMS);
        problems.push(format!("There are {more} more like these."));
    }
    Ok((sounds, problems))
}

impl Said<'_> {
    /// The values for a node of this type.
    fn read(
        self,
        node: &'static str,
        types: &Registry<f32>,
        session: &Session,
        problems: &mut Vec<String>,
    ) -> Result<Sound, String> {
        let mut sound = Sound::new(node);
        if let Some(preset) = self.preset {
            let presets = types.presets(node).unwrap_or_default();
            if presets.iter().any(|known| known.id == preset) {
                sound.values.id = preset.to_owned().into();
            } else {
                problems.push(format!("There is no preset “{}” here.", short(preset)));
            }
        }
        // Settings come first, wherever they stand: which parameters there are depends on them.
        let described = Described::new(&sound, types, session)?;
        let is_setting = |(key, _): &(&str, &str)| {
            let found = described.find(key);
            found.is_some_and(|(_, at)| at.kin == Kin::Setting)
        };
        let (settings, rest): (Vec<_>, Vec<_>) = self.values.into_iter().partition(is_setting);
        for part in [settings, rest] {
            let described = Described::new(&sound, types, session)?;
            for (key, value) in part {
                if let Err(error) = sound.read_value(&described, key, value) {
                    let line = short(&format!("{key} = {value}"));
                    problems.push(format!("“{line}” is left out: {error}."));
                }
            }
        }
        Ok(sound)
    }
}

/// The beginning of what somebody wrote, for a message.
fn short(text: &str) -> String {
    const MOST: usize = 60;
    match text.char_indices().nth(MOST) {
        Some((end, _)) => format!("{} …", &text[..end]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use tonemill::SampleRate;

    use super::*;
    use crate::effects::EFFECTS;
    use crate::engine::types;
    use crate::instruments::INSTRUMENTS;

    fn known() -> (Registry<f32>, Session) {
        let rate = SampleRate::new(48_000).expect("a valid rate");
        (types(), Session::new(rate))
    }

    fn described(sound: &Sound) -> Described {
        let (types, session) = known();
        Described::new(sound, &types, &session).expect("a valid sound")
    }

    /// What a text says of an instrument that has no effect.
    fn alone(text: &str) -> (Sound, Vec<String>) {
        let (types, session) = known();
        let (sounds, problems) = read(text, &types, &session).expect("a valid text");
        assert!(sounds.effect.is_none());
        (sounds.instrument.1, problems)
    }

    fn assert_same(one: &Sound, other: &Sound) {
        let name = &one.values.id;
        assert_eq!((one.node, &one.way), (other.node, &other.way), "{name}");
        let [one, other] = [&one.values, &other.values];
        assert_eq!(one.id, other.id);
        assert_eq!(one.settings, other.settings, "{name}");
        assert_eq!(one.values, other.values, "{name}");
        // Their order says nothing, as each is named by its id.
        let sorted = |preset: &Preset| {
            let mut data = preset.data.clone();
            data.sort_by_key(|(id, _)| *id);
            data
        };
        assert_eq!(sorted(one), sorted(other), "{name}");
    }

    /// A developer writes a preset from the text, so nothing of the sound may be missing there.
    #[test]
    fn every_preset_comes_back_from_its_text() {
        let (types, session) = known();
        for instrument in INSTRUMENTS {
            for preset in types.presets(instrument.name).expect("it is there") {
                let sound = Sound {
                    values: preset,
                    ..Sound::new(instrument.name)
                };
                let text = write((&sound, &described(&sound)), None);
                // A link holds it, and every version of the page reads it.
                assert!(text.len() < 4_000, "{}: {}", sound.values.id, text.len());
                assert!(text.starts_with("Tonemill settings 1\n"));
                let (back, problems) = alone(&text);
                assert_eq!(problems, [""; 0], "{}", sound.values.id);
                assert_same(&sound, &back);
            }
        }
        // The names of their values are also in this one.
        let instrument = Sound::new("synthesizer");
        for effect in EFFECTS {
            let mut presets = types.presets(effect.name).expect("it is there");
            presets.push(Preset::new("", ""));
            for values in presets {
                let sound = Sound {
                    node: effect.name,
                    way: effect.way(&values),
                    values,
                };
                let text = write(
                    (&instrument, &described(&instrument)),
                    Some((&sound, &described(&sound))),
                );
                assert!(text.len() < 2_000, "{}: {}", sound.values.id, text.len());
                assert!(text.starts_with("Tonemill settings 2\n"));
                let (back, problems) = read(&text, &types, &session).expect("a valid text");
                assert_eq!(problems, [""; 0], "{}", sound.values.id);
                assert_same(&instrument, &back.instrument.1);
                let (_, back) = back.effect.expect("an effect");
                assert_same(&sound, &back);
            }
        }
    }

    /// Both have a decay and a preset, and what is wrong with one leaves the other alone.
    #[test]
    fn an_effect_has_values_of_its_own() {
        let (types, session) = known();
        let text = "Tonemill settings 2\ninstrument = synthesizer\npreset = round-bass\n\
                    [parameters]\ndecay = 1 seconds\nway = beside\n[effect]\neffect = reverb\n\
                    preset = hall\nway = beside\nsend level = -7 decibels\n[settings]\n\
                    [parameters]\ndecay = 9 seconds\ncutoff = 300 hertz\ninstrument = drums";
        let (sounds, problems) = read(text, &types, &session).expect("a valid text");
        let (_, effect) = sounds.effect.as_ref().expect("an effect");
        let (_, instrument) = &sounds.instrument;
        let text = write(
            (instrument, &described(instrument)),
            Some((effect, &described(effect))),
        );
        let lines: Vec<_> = text.lines().filter(|line| line.contains(" = ")).collect();
        let expected = [
            "instrument = synthesizer",
            "preset = round-bass",
            "decay = 1 seconds",
            "effect = reverb",
            "preset = hall",
            "way = beside",
            "send level = -7 decibels",
            "decay = 9 seconds",
        ];
        assert_eq!(lines, expected);
        assert_eq!(problems.len(), 3, "{problems:#?}");

        for wrong in ["effect = theremin\nmix = 1", "mix = 1", ""] {
            let text = format!("Tonemill settings 2\ninstrument = drums\n[effect]\n{wrong}");
            let (_, problems) = alone(&text);
            assert_eq!(problems.len(), 1, "{problems:#?}");
        }
    }

    /// Texts are kept and passed on, so what the page once wrote has to stay the same sound while the
    /// instruments gain settings and the presets change. This is a preset as it was exported before
    /// the synthesizer had the envelope to frequency modulation, the envelope to the level of each
    /// oscillator and the slow fade in.
    #[test]
    fn a_text_from_before_an_addition_keeps_its_sound() {
        let text = "Tonemill settings 1\n\ninstrument = synthesizer\npreset = struck-glass\n\n\
                    [parameters]\nstart phase = fixed\nwave 1 = sine\nwave 2 = sine\n\
                    tuning 2 = 21 semitones\nfine tuning 2 = 0.7 semitones\n\
                    oscillator level 1 = 0 decibels\noscillator level 2 = silence\n\
                    frequency modulation = 1.2 ratio\nslope = 12 dB\ncutoff = 300 hertz\n\
                    resonance = 0 ratio\nkey to cutoff = 1 ratio\nenvelope to cutoff = 4.5 octaves\n\
                    attack = 0.002 seconds\ndecay = 3.5 seconds\nsustain = 0 ratio\n\
                    release = 2 seconds\nfilter attack = 0.001 seconds\n\
                    filter decay = 1.6 seconds\nfilter sustain = 0 ratio\n\
                    filter release = 1.6 seconds\n";
        let (sound, problems) = alone(text);
        assert_eq!(problems, [""; 0]);
        let written = write((&sound, &described(&sound)), None);
        let values = |text: &str| -> Vec<String> {
            let lines = text.lines().filter(|line| line.contains(" = "));
            lines.map(str::to_owned).collect()
        };
        // Only what is not at its default is written, so the additions are at theirs.
        assert_eq!(values(&written), values(text));
    }

    #[test]
    fn what_does_not_fit_is_told_and_the_rest_counts() {
        let text = "\u{feff}Tonemill settings 7\r\ninstrument = synthesizer\r\npreset = Gone\r\n\
                    cutoff = 480 hertz\r\ncutoff = 99999 hertz\r\nresonance = lots\r\n\
                    wave 3 = saw\r\nwave 2 = cube\r\nwave 1 = pulse\r\nmagic = 4\r\nattack = 1 mile\r\n\
                    slow rate 1 = 0.5 quarter notes\r\nvoices = 0\r\nwhat is this\r\n\
                    noise level = silence\r\nlevel = silence\r\nslow restart 1 = maybe\r\n\
                    own wave = 1, 2, x\r\ndecay = NaN seconds\r\n<img src=x onerror=alert(1)> = 1";
        let (sound, problems) = alone(text);
        let written = write((&sound, &described(&sound)), None);
        let values: Vec<_> = written
            .lines()
            .filter(|line| line.contains(" = "))
            .collect();
        assert_eq!(
            values,
            [
                "instrument = synthesizer",
                "wave 1 = pulse",
                "cutoff = 480 hertz",
                "slow rate 1 = 0.5 quarter notes",
                "level = silence"
            ]
        );
        for part in [
            "later version",
            "“Gone”",
            "99999 is not between 20 and 20000",
            "resonance",
            "wave 3",
            "no choice “cube”",
            "magic",
            "has to be in seconds",
            "voices",
            "“what is this”",
            "slow restart 1",
            "own wave",
            "decay",
            "<img",
        ] {
            let told = problems
                .iter()
                .filter(|problem| problem.contains(part))
                .count();
            assert_eq!(told, 1, "{part}: {problems:#?}");
        }
        assert_eq!(problems.len(), 14);
    }

    /// The number of drums is a setting, and the last ones have values of their own.
    #[test]
    fn settings_count_first_wherever_they_stand() {
        let text = "Tonemill settings 1\ninstrument = drums\ntuning 9 = 2 semitones\n\
                    tuning 10 = 2 semitones\nplaces = 9";
        let (sound, problems) = alone(text);
        assert_eq!(sound.values.values.iter().count(), 1);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].contains("tuning 10"));
    }

    #[test]
    fn what_is_no_text_of_this_kind_is_refused() {
        let (types, session) = known();
        let long = format!(
            "Tonemill settings 1\ninstrument = drums\n{}",
            "#".repeat(LONGEST)
        );
        for text in [
            "",
            "{\"instrument\": \"drums\"}",
            "Tonemill settings",
            "Tonemill settings 1",
            "Tonemill settings 1\ninstrument = theremin",
            &long,
        ] {
            assert!(read(text, &types, &session).is_err(), "{text:.40}");
        }
        let many = "x = 1\n".repeat(500);
        let text = format!("Tonemill settings 1\ninstrument = drums\n{many}");
        let (_, problems) = read(&text, &types, &session).expect("a valid head");
        assert_eq!(problems.len(), MOST_PROBLEMS + 1);
    }
}
