//! What a graph can say of each node, and what it says of itself to people. Files of users hold the
//! names, so none of them may change, and a default that changes would change their sound.

use std::fmt::Write;

use tonemill_core::node::{Channels, EndDescription, NodeDescription, NodeType, Session, Signal};
use tonemill_core::nodes::{Sink, Source};
use tonemill_core::parameter::{Description, Descriptions, Kind, Scale, Value, Values};
use tonemill_core::unit::Unit;
use tonemill_core::{Layout, SampleRate};
use tonemill_nodes::basic::{
    Combine, Convert, Gain, Meter, Mix, Multiply, Pan, PureDelay, Split, Width, split,
};
use tonemill_nodes::compressor::Compressor;
use tonemill_nodes::delay::Delay;
use tonemill_nodes::equalizer::Equalizer;
use tonemill_nodes::limiter::Limiter;
use tonemill_nodes::reverb::Reverb;
use tonemill_nodes::saturation::Saturation;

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

/// The settings that say how often a parameter is there, found by making each one more.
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
        let mut more = known.clone();
        more.insert_by_name(one.name(), 0, Value::Whole(number + 1));
        count(&more) != count(&known)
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
        kind => numbers(kind),
    };
    let defaults =
        (0..one.count().unwrap_or(1)).map(|place| value(one.kind(), one.default_value(place)));
    let mut defaults: Vec<_> = defaults.collect();
    defaults.dedup();
    let each = if one.count().is_some() {
        format!(", for each of {repeated}")
    } else {
        String::new()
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

/// Everything that a node of this type has: a line for each, and its sentence.
fn entries<T: NodeType>(node_type: &T, values: &Values) -> Vec<(String, String)> {
    let settings: Descriptions = node_type.settings().expect("settings");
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
    entries
}

/// Calls this for every node type, with settings that show all that it has.
fn for_every_type(mut call: impl FnMut(&str, &str, usize, Vec<(String, String)>)) {
    fn one<T: NodeType + Default>(
        values: &Values,
        call: &mut impl FnMut(&str, &str, usize, Vec<(String, String)>),
    ) {
        let node_type = T::default();
        let latency = describe_node(&node_type, values).latency();
        let entries = entries(&node_type, values);
        call(node_type.name(), node_type.text(), latency, entries);
    }
    let first = Values::new();
    // The names of all channels that come with the core.
    let large = Values::new().with(split::LAYOUT, Layout::surround_7_1_4());
    one::<Source>(&first, &mut call);
    one::<Sink>(&first, &mut call);
    one::<Gain>(&first, &mut call);
    one::<Mix>(&first, &mut call);
    one::<Convert>(&first, &mut call);
    one::<Split>(&first, &mut call);
    one::<Combine>(&first, &mut call);
    one::<Split>(&large, &mut call);
    one::<Combine>(&large.with(split::PAIRS, true), &mut call);
    one::<Pan>(&first, &mut call);
    one::<Width>(&first, &mut call);
    one::<Multiply>(&first, &mut call);
    one::<Meter>(&first, &mut call);
    one::<PureDelay>(&first, &mut call);
    one::<Saturation>(&first, &mut call);
    one::<Equalizer>(&first, &mut call);
    one::<Compressor>(&first, &mut call);
    one::<Limiter>(&first, &mut call);
    one::<Reverb>(&first, &mut call);
    one::<Delay>(&first, &mut call);
}

#[test]
fn names_ranges_defaults_and_texts_stay() {
    let mut list = String::new();
    for_every_type(|name, text, latency, entries| {
        writeln!(list, "{name}, late by {latency}\n    {text}").expect("text");
        for (line, text) in entries {
            writeln!(list, "  {line}\n    {text}").expect("text");
        }
    });
    // By lines, as Git may change their ends.
    let known = include_str!("names.txt").lines();
    assert!(list.lines().eq(known), "not as in names.txt:\n{list}");
}

/// The core only refuses a text that is empty.
#[test]
fn everything_explains_itself_in_one_sentence() {
    let check = |what: &str, text: &str| {
        let is_sentence = text.starts_with(char::is_uppercase)
            && text.ends_with('.')
            && !text.contains(". ")
            && !text.contains("  ")
            && text.split(' ').count() > 2;
        assert!(is_sentence, "{what}: {text:?}");
    };
    for_every_type(|name, text, _, entries| {
        check(name, text);
        for (line, text) in entries {
            check(&format!("{name}, {line}"), &text);
        }
    });
}

/// But for whole numbers, which go by 1. In quarter notes there is none either, as the lengths of
/// notes are not evenly spaced: a triplet lies between two sixteenths.
#[test]
fn every_number_suggests_a_step() {
    fn check<T: NodeType + Default>() {
        let node_type = T::default();
        let settings = node_type.settings().expect("settings");
        let node = describe_node(&node_type, &Values::new());
        for one in settings.iter().chain(node.parameters()) {
            for number in one.kind().numbers() {
                let has_one = number.step.is_some() || number.unit == Unit::QuarterNotes;
                assert!(has_one, "{}: {}", node_type.name(), one.name());
            }
        }
    }
    check::<Gain>();
    check::<Pan>();
    check::<Width>();
    check::<Meter>();
    check::<PureDelay>();
    check::<Saturation>();
    check::<Equalizer>();
    check::<Compressor>();
    check::<Limiter>();
    check::<Reverb>();
    check::<Delay>();
}
