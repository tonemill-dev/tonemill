//! What every report is made of: graphs, their controls, and numbers in its text.

use std::collections::BTreeMap;
use std::fmt::{self, Write};

use tonemill_core::math;

use crate::rig::Sound;
use crate::signal::loudness;

/// What is measured for one page.
pub(crate) struct Report {
    /// Also the name of its folder in `docs/reports`.
    pub(crate) name: &'static str,
    pub(crate) graphs: &'static [Graph],
    pub(crate) comparisons: &'static [Comparison],
    /// The numbers in the text, each with its name there.
    pub(crate) facts: fn() -> Vec<Fact>,
    /// Those that follow from the graphs that measure time.
    pub(crate) facts_of_cost: fn() -> Vec<Fact>,
}

/// The name of a number in a text, and how it is written there.
pub(crate) type Fact = (&'static str, String);

pub(crate) struct Graph {
    pub(crate) name: &'static str,
    pub(crate) x: Axis,
    pub(crate) y: Axis,
    pub(crate) controls: &'static [Control],
    pub(crate) source: Source,
    pub(crate) measure: fn(&Settings<'_>) -> Vec<Curve>,
}

/// Two versions of a loop that a reader can listen to. They are made while the page is read.
pub(crate) struct Comparison {
    pub(crate) name: &'static str,
    /// What the versions are called.
    pub(crate) sides: [&'static str; 2],
    pub(crate) controls: &'static [Control],
    /// Both have the same length, two channels and the rate of [`music`](crate::music).
    pub(crate) make: fn(&Settings<'_>) -> [Sound<f32>; 2],
}

/// When a graph is measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// While somebody reads the page.
    Live,
    /// Ahead of time, because it takes long. It gives the same on every machine.
    Stored,
    /// Ahead of time, on one machine: it measures time.
    Timed,
}

pub(crate) struct Axis {
    pub(crate) label: &'static str,
    pub(crate) unit: &'static str,
    /// What is seen at first. An axis that ends beyond the last value ends there.
    pub(crate) low: f64,
    pub(crate) high: f64,
    pub(crate) is_logarithmic: bool,
    /// What lies outside stays outside. Other axes grow until they show it.
    pub(crate) is_fixed: bool,
}

impl Axis {
    pub(crate) const fn new(label: &'static str, unit: &'static str, low: f64, high: f64) -> Self {
        Self {
            label,
            unit,
            low,
            high,
            is_logarithmic: false,
            is_fixed: false,
        }
    }

    pub(crate) const fn logarithmic(self) -> Self {
        Self {
            is_logarithmic: true,
            ..self
        }
    }

    pub(crate) const fn fixed(self) -> Self {
        Self {
            is_fixed: true,
            ..self
        }
    }
}

/// What a reader can change. It begins at the value that the text describes.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Control {
    pub(crate) name: &'static str,
    pub(crate) label: &'static str,
    pub(crate) values: Range,
    /// Another control, and the choices there with which this one does something.
    pub(crate) needs: Option<(&'static str, &'static [&'static str])>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Range {
    Number {
        unit: &'static str,
        low: f64,
        high: f64,
        default: f64,
        is_logarithmic: bool,
    },
    Choice {
        /// Each with its unit, if it has one.
        names: &'static [&'static str],
        default: &'static str,
    },
}

impl Control {
    pub(crate) const fn number(
        name: &'static str,
        label: &'static str,
        unit: &'static str,
        [low, high]: [f64; 2],
        default: f64,
    ) -> Self {
        let values = Range::Number {
            unit,
            low,
            high,
            default,
            is_logarithmic: false,
        };
        Self {
            name,
            label,
            values,
            needs: None,
        }
    }

    pub(crate) const fn logarithmic(mut self) -> Self {
        if let Range::Number { is_logarithmic, .. } = &mut self.values {
            *is_logarithmic = true;
        }
        self
    }

    pub(crate) const fn choice(
        name: &'static str,
        label: &'static str,
        names: &'static [&'static str],
        default: &'static str,
    ) -> Self {
        Self {
            name,
            label,
            values: Range::Choice { names, default },
            needs: None,
        }
    }

    pub(crate) const fn only_with(
        self,
        control: &'static str,
        choices: &'static [&'static str],
    ) -> Self {
        Self {
            needs: Some((control, choices)),
            ..self
        }
    }
}

/// The values of the controls of one graph.
pub(crate) struct Settings<'a> {
    controls: &'a [Control],
    values: BTreeMap<String, String>,
}

impl<'a> Settings<'a> {
    /// Those that the text describes.
    pub(crate) const fn defaults(controls: &'a [Control]) -> Self {
        Self {
            controls,
            values: BTreeMap::new(),
        }
    }

    /// Reads `name=value` for each control that differs from its default.
    pub(crate) fn read(
        controls: &'a [Control],
        arguments: impl IntoIterator<Item = String>,
    ) -> Result<Self, String> {
        let mut settings = Self::defaults(controls);
        for argument in arguments {
            let (name, value) = argument
                .split_once('=')
                .ok_or_else(|| format!("`{argument}` is not written as name=value"))?;
            let control = controls
                .iter()
                .find(|control| control.name == name)
                .ok_or_else(|| format!("no control is called `{name}`"))?;
            let is_right = match control.values {
                Range::Number { low, high, .. } => value
                    .parse()
                    .is_ok_and(|value: f64| (low..=high).contains(&value)),
                Range::Choice { names, .. } => names.contains(&value),
            };
            if !is_right {
                return Err(format!("`{name}` cannot be `{value}`"));
            }
            settings.values.insert(name.to_owned(), value.to_owned());
        }
        Ok(settings)
    }

    fn control(&self, name: &str) -> &'a Control {
        let mut controls = self.controls.iter();
        let control = controls.find(|control| control.name == name);
        control.expect("a control of this graph")
    }

    pub(crate) fn number(&self, name: &str) -> f64 {
        let value = self.values.get(name).map(|value| value.parse());
        match (value, self.control(name).values) {
            (Some(Ok(value)), _) => value,
            (_, Range::Number { default, .. }) => default,
            _ => unreachable!("`{name}` is no number"),
        }
    }

    pub(crate) fn choice(&self, name: &str) -> &str {
        match (self.values.get(name), self.control(name).values) {
            (Some(value), _) => value,
            (None, Range::Choice { default, .. }) => default,
            _ => unreachable!("`{name}` is no choice"),
        }
    }
}

/// A line in a graph.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Curve {
    pub(crate) name: String,
    pub(crate) ink: Ink,
    pub(crate) points: Vec<(f64, f64)>,
}

/// What the color of a line means. The page chooses the color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ink {
    /// What the node is compared with.
    Model,
    /// Something that only helps to understand another line.
    Part,
    /// One of several things without an order, always the same one in a report.
    Kind(usize),
    /// A place in an order, from 0, and how many there are.
    Rank(usize, usize),
    /// Below, at or above nothing, by up to three.
    Side(i8),
}

impl Curve {
    pub(crate) fn new(
        name: impl Into<String>,
        ink: Ink,
        points: impl IntoIterator<Item = (f64, f64)>,
    ) -> Self {
        Self {
            name: name.into(),
            ink,
            points: points.into_iter().collect(),
        }
    }

    pub(crate) fn model(points: impl IntoIterator<Item = (f64, f64)>) -> Self {
        Self::new("Analog model", Ink::Model, points)
    }
}

/// Text as JSON. No text here has a control character.
struct Text<'a>(&'a str);

impl fmt::Display for Text<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "\"{}\"",
            self.0.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

/// Items with something between them.
struct List<'a, T>(&'a [T], &'static str);

impl<T: fmt::Display> fmt::Display for List<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (place, item) in self.0.iter().enumerate() {
            if place > 0 {
                f.write_str(self.1)?;
            }
            item.fmt(f)?;
        }
        Ok(())
    }
}

impl fmt::Display for Ink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Model => f.write_str("[\"model\"]"),
            Self::Part => f.write_str("[\"part\"]"),
            Self::Kind(kind) => write!(f, "[\"kind\", {kind}]"),
            Self::Rank(rank, ranks) => write!(f, "[\"rank\", {rank}, {ranks}]"),
            Self::Side(side) => write!(f, "[\"side\", {side}]"),
        }
    }
}

/// A line as JSON, with six digits for each number.
impl fmt::Display for Curve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let numbers = |numbers: &mut dyn Iterator<Item = f64>| {
            let mut all = String::new();
            for number in numbers {
                let comma = if all.is_empty() { "" } else { "," };
                let shown = if number.is_finite() {
                    write!(all, "{comma}{}", short(number))
                } else {
                    write!(all, "{comma}null")
                };
                shown.expect("a string takes everything");
            }
            all
        };
        write!(
            f,
            "{{\"name\": {}, \"ink\": {}, \"x\": [{}], \"y\": [{}]}}",
            Text(&self.name),
            self.ink,
            numbers(&mut self.points.iter().map(|(x, _)| *x)),
            numbers(&mut self.points.iter().map(|(_, y)| *y)),
        )
    }
}

/// A number with six digits, and without what a reader of JSON does not need.
fn short(number: f64) -> f64 {
    format!("{number:.5e}").parse().expect("a number")
}

impl fmt::Display for Axis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{{\"label\": {}, \"unit\": {}, \"low\": {}, \"high\": {}, \"isLogarithmic\": {}, \
             \"isFixed\": {}}}",
            Text(self.label),
            Text(self.unit),
            self.low,
            self.high,
            self.is_logarithmic,
            self.is_fixed
        )
    }
}

impl fmt::Display for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{{\"name\": {}, \"label\": {}, ",
            Text(self.name),
            Text(self.label)
        )?;
        if let Some((control, choices)) = self.needs {
            let choices: Vec<_> = choices.iter().map(|choice| Text(choice)).collect();
            write!(
                f,
                "\"needs\": [{}, [{}]], ",
                Text(control),
                List(&choices, ", ")
            )?;
        }
        match self.values {
            Range::Number {
                unit,
                low,
                high,
                default,
                is_logarithmic,
            } => write!(
                f,
                "\"unit\": {}, \"low\": {low}, \"high\": {high}, \"default\": {default}, \
                 \"isLogarithmic\": {is_logarithmic}}}",
                Text(unit)
            ),
            Range::Choice { names, default } => {
                let names: Vec<_> = names.iter().map(|name| Text(name)).collect();
                write!(
                    f,
                    "\"choices\": [{}], \"default\": {}}}",
                    List(&names, ", "),
                    Text(default)
                )
            }
        }
    }
}

/// Two sounds as the player takes them, in numbers of four bytes, the lowest first: how many times the
/// second one is as loud as the first, then the samples of each channel of the first, and then those
/// of the second.
pub(crate) fn playable(sides: &[Sound<f32>; 2]) -> Vec<u8> {
    let [before, after] = sides.each_ref().map(|side| loudness(side));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a gain needs no more digits"
    )]
    let times = math::db_to_gain(after - before) as f32;
    let samples = sides.iter().flatten().flatten();
    let numbers = std::iter::once(&times).chain(samples);
    numbers.flat_map(|number| number.to_le_bytes()).collect()
}

/// Lines as a list in JSON.
pub(crate) fn json(curves: &[Curve]) -> String {
    format!("[\n  {}\n]\n", List(curves, ",\n  "))
}

impl Report {
    pub(crate) fn graph(&self, name: &str) -> Option<&'static Graph> {
        self.graphs.iter().find(|graph| graph.name == name)
    }

    fn from(&self, source: Source) -> impl Iterator<Item = &'static Graph> {
        let graphs = self.graphs.iter();
        graphs.filter(move |graph| graph.source == source)
    }

    /// What the page has to know before it computes anything: all graphs, and the lines of those
    /// that are measured ahead of time and give the same everywhere.
    pub(crate) fn measured(&self) -> String {
        let graphs: Vec<_> = self
            .graphs
            .iter()
            .map(|graph| {
                let controls = List(graph.controls, ",\n      ");
                let source = match graph.source {
                    Source::Live => "live",
                    Source::Stored => "stored",
                    Source::Timed => "timed",
                };
                format!(
                    "    {}: {{\n      \"source\": \"{source}\",\n      \"x\": {},\n      \
                     \"y\": {},\n      \"controls\": [{controls}]\n    }}",
                    Text(graph.name),
                    graph.x,
                    graph.y,
                )
            })
            .collect();
        let comparisons = self.comparisons.iter().map(|comparison| {
            let [before, after] = comparison.sides.map(Text);
            format!(
                "    {}: {{\n      \"sides\": [{before}, {after}],\n      \"controls\": [{}]\n    }}",
                Text(comparison.name),
                List(comparison.controls, ",\n      "),
            )
        });
        let comparisons: Vec<_> = comparisons.collect();
        format!(
            "{{\n  \"report\": {},\n  \"graphs\": {{\n{}\n  }},\n  \
             \"comparisons\": {{\n{}\n  }},\n  \"curves\": {{\n{}\n  }}\n}}\n",
            Text(self.name),
            List(&graphs, ",\n"),
            List(&comparisons, ",\n"),
            self.curves(Source::Stored)
        )
    }

    /// What takes how long on this machine, which is described in some words.
    pub(crate) fn cost(&self, machine: &str) -> String {
        format!(
            "{{\n  \"machine\": {},\n  \"curves\": {{\n{}\n  }}\n}}\n",
            Text(machine),
            self.curves(Source::Timed)
        )
    }

    fn curves(&self, source: Source) -> String {
        let graphs: Vec<_> = self
            .from(source)
            .map(|graph| {
                let curves = (graph.measure)(&Settings::defaults(graph.controls));
                let curves = List(&curves, ",\n      ");
                format!("    {}: [\n      {curves}\n    ]", Text(graph.name))
            })
            .collect();
        List(&graphs, ",\n").to_string()
    }
}

/// Puts numbers into a text, where each has its place: `<data value="name">number</data>`. What is
/// not among them stays, and its name comes back.
pub(crate) fn fill(text: &str, facts: &[Fact]) -> (String, Vec<String>) {
    const BEGIN: &str = "<data value=\"";
    let mut parts = text.split(BEGIN);
    let mut filled = parts.next().unwrap_or_default().to_owned();
    let mut unknown = Vec::new();
    for part in parts {
        let (name, rest) = part.split_once("\">").expect("a name ends");
        let (old, rest) = rest.split_once("</data>").expect("a number ends");
        let fact = facts.iter().find(|(known, _)| *known == name);
        let number = if let Some((_, number)) = fact {
            number
        } else {
            unknown.push(name.to_owned());
            old
        };
        write!(filled, "{BEGIN}{name}\">{number}</data>{rest}").expect("a string takes everything");
    }
    (filled, unknown)
}
