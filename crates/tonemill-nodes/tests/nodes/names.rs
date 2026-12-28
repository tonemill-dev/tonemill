//! What a graph can say of each node. Files of users hold these names, so none of them may change,
//! and a default that changes would change their sound.

use std::fmt::Write;

use tonemill_core::node::{Channels, EndDescription, NodeType, Session, Signal};
use tonemill_core::parameter::{Description, Descriptions, Kind, Scale, Value, Values};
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

fn line(what: &str, one: &Description) -> String {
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
    let (name, text) = (one.name(), one.text());
    format!(
        "  {what} \"{name}\" ({text}): {kind}; {}\n",
        defaults.join(", ")
    )
}

fn describe<T: NodeType + Default>(list: &mut String) {
    describe_with::<T>(&Values::new(), list);
}

fn describe_with<T: NodeType + Default>(values: &Values, list: &mut String) {
    let node_type = T::default();
    let rate = SampleRate::new(48_000).expect("a valid rate");
    let session = Session::new(rate);
    let settings: Descriptions = node_type.settings().expect("settings");
    let values = settings.complete(values).expect("values that fit");
    let read = node_type.read(&values).expect("values that fit");
    let node = node_type.describe(&read, &session).expect("a node");
    writeln!(list, "{}, late by {}", node_type.name(), node.latency()).expect("text");
    let signal = |end: &EndDescription| match (end.signal, &end.channels) {
        (Signal::Audio, Some(Channels::Own)) => "audio in any layout".to_owned(),
        (Signal::Audio, Some(Channels::Fixed(layout))) => format!("audio in {layout}"),
        (Signal::Audio, _) => "audio".to_owned(),
        (Signal::Cv(unit), _) => format!("CV in {unit}"),
        (Signal::Notes, _) => "notes".to_owned(),
    };
    for end in node.inputs() {
        let many = if end.repeats { ", repeats" } else { "" };
        writeln!(list, "  input \"{}\": {}{many}", end.name, signal(end)).expect("text");
    }
    for end in node.outputs() {
        writeln!(list, "  output \"{}\": {}", end.name, signal(end)).expect("text");
    }
    for one in &settings {
        list.push_str(&line("setting", one));
    }
    for one in node.parameters() {
        list.push_str(&line("parameter", one));
    }
}

#[test]
fn names_ranges_and_defaults_stay() {
    let mut list = String::new();
    describe::<Gain>(&mut list);
    describe::<Mix>(&mut list);
    describe::<Convert>(&mut list);
    describe::<Split>(&mut list);
    describe::<Combine>(&mut list);
    // The names of all channels that come with the core.
    let large = Values::new().with(split::LAYOUT, Layout::surround_7_1_4());
    describe_with::<Split>(&large, &mut list);
    describe_with::<Combine>(&large.with(split::PAIRS, true), &mut list);
    describe::<Pan>(&mut list);
    describe::<Width>(&mut list);
    describe::<Multiply>(&mut list);
    describe::<Meter>(&mut list);
    describe::<PureDelay>(&mut list);
    describe::<Saturation>(&mut list);
    describe::<Equalizer>(&mut list);
    describe::<Compressor>(&mut list);
    describe::<Limiter>(&mut list);
    describe::<Reverb>(&mut list);
    describe::<Delay>(&mut list);
    // By lines, as Git may change their ends.
    let known = include_str!("names.txt").lines();
    assert!(list.lines().eq(known), "not as in names.txt:\n{list}");
}
