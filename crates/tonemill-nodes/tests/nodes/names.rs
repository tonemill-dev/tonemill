//! What a graph can say of each node, and what it says of itself to people. Files of users hold the
//! names, so none of them may change, and a default that changes would change their sound. The sentences
//! for people may.

use std::fmt::Write;

use tonemill_core::data::Content;
use tonemill_core::node::{Channels, EndDescription, NodeDescription, NodeType, Session, Signal};
use tonemill_core::nodes::loop_delay::{CvLoopDelay, LoopDelay};
use tonemill_core::nodes::{Sink, Source};
use tonemill_core::parameter::{Description, Descriptions, Kind, Scale, Value, Values};
#[cfg(not(target_family = "wasm"))]
use tonemill_core::registry::Registry;
use tonemill_core::unit::Unit;
use tonemill_core::{Layout, SampleRate};
use tonemill_nodes::additive::Additive;
use tonemill_nodes::basic::{
    Combine, Convert, Gain, Meter, Mix, Multiply, Pan, PureDelay, Split, Width, split,
};
use tonemill_nodes::compressor::Compressor;
use tonemill_nodes::control::{
    AudioToCv, Constant, ConvertCv, CvToAudio, Envelope, Follower, MixCv, SlowOscillator, convert,
};
use tonemill_nodes::delay::Delay;
use tonemill_nodes::drums::Drums;
use tonemill_nodes::equalizer::Equalizer;
use tonemill_nodes::limiter::Limiter;
use tonemill_nodes::noise::Noise;
use tonemill_nodes::piano::{self, Panels, Piano};
use tonemill_nodes::resonators::Resonators;
use tonemill_nodes::reverb::Reverb;
use tonemill_nodes::saturation::Saturation;
use tonemill_nodes::stream::Stream;
use tonemill_nodes::struck::Struck;
use tonemill_nodes::surf::Surf;
use tonemill_nodes::synthesizer::Synthesizer;
use tonemill_nodes::tuned_noise::TunedNoise;

fn value(kind: &Kind, value: Option<&Value>) -> String {
    match value {
        Some(Value::Number { number, unit }) => {
            let number = format!("{number:.4}");
            let number = number.trim_end_matches('0').trim_end_matches('.');
            if kind.numbers().count() == 1 {
                number.to_owned()
            } else {
                format!("{number} {unit}")
            }
        }
        Some(Value::Whole(number)) => number.to_string(),
        Some(Value::Choice(name)) => name.clone(),
        Some(Value::Layout(layout)) => layout.to_string(),
        Some(Value::Switch(is_on)) => if *is_on { "on" } else { "off" }.to_owned(),
        None => "none".to_owned(),
        other => format!("{other:?}"),
    }
}

/// The range in each unit.
fn numbers(kind: &Kind) -> String {
    let ranges = kind.numbers().map(|number| {
        let scale = if number.scale == Scale::Logarithmic {
            ", logarithmic"
        } else {
            ""
        };
        let (low, high) = (number.low, number.high);
        let step = number
            .step
            .map(|step| format!(", by {} {}", step.size, step.unit));
        let step = step.unwrap_or_default();
        format!("{low} to {high} {}{scale}{step}", number.unit)
    });
    ranges.collect::<Vec<_>>().join(", or ")
}

/// The settings that say how often a parameter is there, found by changing each one.
fn repeated_by<T: NodeType>(node_type: &T, values: &Values, name: &str) -> String {
    let settings = node_type.settings().expect("settings");
    let count = |values: &Values| {
        let node = describe_node(node_type, values);
        node.parameters().get(name).and_then(Description::count)
    };
    let known = settings.complete(values).expect("values that fit");
    let decides = |one: &&Description| {
        let Some(Value::Whole(number)) = known.by_name(one.name(), 0) else {
            return false;
        };
        // One more, or one less where there are as many as there can be.
        let mut others = [number + 1, number - 1].into_iter().filter_map(|number| {
            let mut other = known.clone();
            other.insert_by_name(one.name(), 0, Value::Whole(number));
            settings.complete(&other).ok()
        });
        others
            .next()
            .is_some_and(|other| count(&other) != count(&known))
    };
    let names = settings.iter().filter(decides);
    let names: Vec<_> = names.map(|one| format!("\"{}\"", one.name())).collect();
    names.join(" and ")
}

/// A line for a setting or a parameter, without its sentence.
fn line(what: &str, one: &Description, repeated: &str) -> String {
    let kind = match one.kind() {
        Kind::Whole { low, high, .. } => format!("{low} to {high}"),
        Kind::Choice { names, .. } => names.join(" | "),
        Kind::Switch => "off | on".to_owned(),
        Kind::Layout => "any layout".to_owned(),
        Kind::Data(Content::Numbers { meaning }) => format!("numbers, {meaning}"),
        kind => numbers(kind),
    };
    let defaults =
        (0..one.count().unwrap_or(1)).map(|place| value(one.kind(), one.default_value(place)));
    let mut defaults: Vec<_> = defaults.collect();
    defaults.dedup();
    let each = match one.count() {
        Some(count) if repeated.is_empty() => format!(", {count} times"),
        Some(_) => format!(", for each of {repeated}"),
        None => String::new(),
    };
    let (name, defaults) = (one.name(), defaults.join(", "));
    format!("{what} \"{name}\"{each}: {kind}; {defaults}")
}

fn describe_node<T: NodeType>(node_type: &T, values: &Values) -> NodeDescription {
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let settings = node_type.settings().expect("settings");
    let values = settings.complete(values).expect("values that fit");
    let read = node_type.read(&values).expect("values that fit");
    node_type
        .describe(&read, &Session::new(rate))
        .expect("a node")
}

/// A node type, as one of its nodes shows it.
struct Shown {
    name: &'static str,
    text: &'static str,
    settings: Descriptions,
    node: NodeDescription,
    /// A line for everything that the node has, and its sentence.
    entries: Vec<(String, String)>,
}

fn show<T: NodeType + Default>(values: &Values) -> Shown {
    let node_type = &T::default();
    let settings = node_type.settings().expect("settings");
    let node = describe_node(node_type, values);
    let mut entries = Vec::new();
    let signal = |end: &EndDescription| match (end.signal, &end.channels) {
        (Signal::Audio, Some(Channels::Own)) => "audio in any layout".to_owned(),
        (Signal::Audio, Some(Channels::Fixed(layout))) => format!("audio in {layout}"),
        (Signal::Audio, _) => "audio".to_owned(),
        (Signal::Cv(unit), _) => format!("CV in {unit}"),
        (Signal::Notes, _) => "notes".to_owned(),
    };
    for end in node.inputs() {
        let many = if end.repeats { ", repeats" } else { "" };
        let line = format!("input \"{}\": {}{many}", end.name, signal(end));
        entries.push((line, end.text.to_string()));
    }
    for end in node.outputs() {
        let line = format!("output \"{}\": {}", end.name, signal(end));
        entries.push((line, end.text.to_string()));
    }
    for one in &settings {
        entries.push((line("setting", one, ""), one.text().to_owned()));
    }
    for one in node.parameters() {
        let repeated = repeated_by(node_type, values, one.name());
        entries.push((line("parameter", one, &repeated), one.text().to_owned()));
    }
    Shown {
        name: node_type.name(),
        text: node_type.text(),
        settings,
        node,
        entries,
    }
}

/// A control that does nothing would only puzzle whoever moves it.
#[test]
fn a_piano_has_only_the_parameters_that_do_something() {
    let has = |key: &str, values: Values| {
        let node = describe_node(&Piano::default(), &values);
        node.parameters().get(key).is_some()
    };
    for pairs in [1, 2] {
        let values = Values::new().with(piano::PAIRS, pairs);
        assert_eq!(has(piano::LINED_UP.name(), values), pairs == 2);
    }
    for kind in [
        piano::Kind::Grand,
        piano::Kind::TallUpright,
        piano::Kind::SmallUpright,
    ] {
        for panels in [Panels::On, Panels::Off] {
            let values = Values::new()
                .with(piano::KIND, kind)
                .with(piano::PANELS, panels);
            let is_open = kind != piano::Kind::Grand && panels == Panels::Off;
            let key = piano::BRIGHTNESS_WITHOUT_PANELS.name();
            assert_eq!(has(key, values), is_open, "{kind:?}, {panels:?}");
        }
    }
}

/// Every node type, with settings that show all that it has.
fn every_type() -> Vec<Shown> {
    let first = Values::new();
    // The names of all channels that come with the core.
    let large = Values::new().with(split::LAYOUT, Layout::surround_7_1_4());
    let to_semitones = Values::new()
        .with(convert::FROM, Unit::Hertz)
        .with(convert::TO, Unit::Semitones);
    let all_of_a_piano = Values::new()
        .with(piano::KIND, piano::Kind::SmallUpright)
        .with(piano::PAIRS, 2)
        .with(piano::PANELS, Panels::Off);
    vec![
        show::<Source>(&first),
        show::<Sink>(&first),
        show::<LoopDelay>(&first),
        show::<CvLoopDelay>(&first),
        show::<Gain>(&first),
        show::<Mix>(&first),
        show::<Convert>(&first),
        show::<Split>(&first),
        show::<Combine>(&first),
        show::<Split>(&large),
        show::<Combine>(&large.with(split::PAIRS, true)),
        show::<Pan>(&first),
        show::<Width>(&first),
        show::<Multiply>(&first),
        show::<Meter>(&first),
        show::<PureDelay>(&first),
        show::<Saturation>(&first),
        show::<Equalizer>(&first),
        show::<Compressor>(&first),
        show::<Limiter>(&first),
        show::<Reverb>(&first),
        show::<Delay>(&first),
        show::<Resonators>(&first),
        show::<Drums>(&first),
        show::<Noise>(&first),
        show::<Piano>(&all_of_a_piano),
        show::<Struck>(&first),
        show::<Stream>(&first),
        show::<Surf>(&first),
        show::<Synthesizer>(&first),
        show::<TunedNoise>(&first),
        show::<Additive>(&first),
        show::<SlowOscillator>(&first),
        show::<Envelope>(&first),
        show::<Follower>(&first),
        show::<Constant>(&first),
        show::<MixCv>(&first),
        show::<ConvertCv>(&first),
        show::<ConvertCv>(&to_semitones),
        show::<AudioToCv>(&first),
        show::<CvToAudio>(&first),
    ]
}

#[test]
fn names_ranges_and_defaults_stay() {
    let mut list = String::new();
    for one in every_type() {
        let latency = one.node.latency();
        writeln!(list, "{}, late by {latency}", one.name).expect("text");
        for (line, _) in one.entries {
            writeln!(list, "  {line}").expect("text");
        }
    }
    // By lines, as Git may change their ends.
    let known = include_str!("names.txt").lines();
    assert!(list.lines().eq(known), "not as in names.txt:\n{list}");
}

#[test]
fn the_registry_has_every_type() {
    let mut names: Vec<_> = every_type().iter().map(|one| one.name).collect();
    names.sort_unstable();
    names.dedup();
    let types = tonemill_nodes::registry::<f32>();
    assert_eq!(types.names().collect::<Vec<_>>(), names);
}

/// Both lists are written by hand, so a type could be missing from both. In WASM there are no files.
#[cfg(not(target_family = "wasm"))]
#[test]
fn no_type_in_the_sources_is_forgotten() {
    use std::path::Path;

    fn count(folder: &Path) -> usize {
        let entries = std::fs::read_dir(folder).expect("a folder");
        let counts = entries.map(|entry| {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                return count(&path);
            }
            let text = std::fs::read_to_string(&path).expect("text");
            let is_type = |line: &&str| line.starts_with("impl") && line.contains("NodeType for ");
            text.lines().filter(is_type).count()
        });
        counts.sum()
    }

    let types = tonemill_nodes::registry::<f32>().names().count();
    let of_the_core = Registry::<f32>::new().names().count();
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    assert_eq!(count(&sources), types - of_the_core);
}

/// The core only refuses a text that is empty.
pub(crate) fn check_sentence(what: &str, text: &str) {
    let is_sentence = text.starts_with(char::is_uppercase)
        && text.ends_with('.')
        && !text.contains(". ")
        && !text.contains("  ")
        && text.split(' ').count() > 2;
    assert!(is_sentence, "{what}: {text:?}");
}

#[test]
fn everything_explains_itself_in_one_sentence() {
    for one in every_type() {
        check_sentence(one.name, one.text);
        for (line, text) in one.entries {
            check_sentence(&format!("{}, {line}", one.name), &text);
        }
    }
}

/// But for whole numbers, which go by 1. In quarter notes there is none either, as the lengths of
/// notes are not evenly spaced: a triplet lies between two sixteenths.
#[test]
fn every_number_suggests_a_step() {
    for shown in every_type() {
        for one in shown.settings.iter().chain(shown.node.parameters()) {
            for number in one.kind().numbers() {
                let has_one = number.step.is_some() || number.unit == Unit::QuarterNotes;
                assert!(has_one, "{}: {}", shown.name, one.name());
            }
        }
    }
}
