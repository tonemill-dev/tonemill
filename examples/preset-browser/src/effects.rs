//! The effects of the page. As with the [instruments](crate::instruments), one that is in the list has
//! its presets and its controls on the page by itself.

use tonemill::node::AudioInput;
use tonemill::nodes::compressor::Compressor;
use tonemill::nodes::delay::Delay;
use tonemill::nodes::equalizer::Equalizer;
use tonemill::nodes::limiter::Limiter;
use tonemill::nodes::resonators::Resonators;
use tonemill::nodes::reverb::Reverb;
use tonemill::nodes::saturation::Saturation;
use tonemill::nodes::{compressor, delay, equalizer, limiter, resonators, reverb, saturation};
use tonemill::parameter::{Choice, Description, Descriptions, Key, Values};
use tonemill::preset::Preset;
use tonemill::registry::{Registry, RegistryError};
use tonemill::unit::{Decibels, Ratio, Seconds};

/// An effect, and what the page needs to know beside what the engine says.
#[derive(Debug)]
pub(crate) struct Effect {
    /// The permanent name of its type.
    pub(crate) name: &'static str,
    /// Makes the type known to the core.
    pub(crate) add: fn(&mut Registry<f32>) -> Result<(), RegistryError>,
    /// The level beside the sound that suits its presets, if they give only the effect. For any other
    /// one, all of the sound goes through it.
    pub(crate) send: Option<Decibels>,
    /// Its input for another sound to react to. There is no other one here, so it gets the same.
    pub(crate) sidechain: Option<Key<AudioInput>>,
    /// Whether it hears the notes of the melody.
    pub(crate) takes_notes: bool,
    /// The setting for how long it can be silent before more of what it heard comes, and where that
    /// setting begins. For any other one, silence is the end.
    pub(crate) pause: Option<(Key<Seconds>, Seconds)>,
    /// What somebody should know who tries it here.
    pub(crate) note: &'static str,
    /// Headings for its controls, as for an instrument.
    pub(crate) headings: &'static [(&'static str, &'static str)],
}

/// How an effect is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Way {
    Through,
    Beside,
}

impl Choice for Way {
    const ALL: &'static [Self] = &[Self::Through, Self::Beside];

    fn name(self) -> &'static str {
        match self {
            Self::Through => "through",
            Self::Beside => "beside",
        }
    }
}

/// Whether all of the sound goes through the effect, or the effect is heard beside it.
const WAY: Key<Way> = Key::new("way");
/// How loud the effect is beside the sound.
const SEND_LEVEL: Key<Decibels> = Key::new("send level");

/// The first heading of each effect.
const USE: &str = "Way and mix";
const OWN_SIDECHAIN: &str =
    "There is no other sound here, so its sidechain hears the sound itself.";

/// All of them, in the order of the page.
pub(crate) const EFFECTS: &[Effect] = &[
    Effect {
        name: reverb::NAME,
        add: |types| types.insert(Reverb),
        send: Some(Decibels(-8.0)),
        sidechain: None,
        takes_notes: false,
        pause: None,
        note: "",
        headings: &[
            ("way", USE),
            ("echo lines", "Room"),
            ("low cut", "Tone and movement"),
            ("mix", USE),
        ],
    },
    Effect {
        name: delay::NAME,
        add: |types| types.insert(Delay::default()),
        send: Some(Decibels(-6.0)),
        sidechain: None,
        takes_notes: false,
        pause: Some((delay::LONGEST, Seconds(5.0))),
        note: "",
        headings: &[
            ("way", USE),
            ("output layout", "Echoes"),
            ("feedback", "Repeats"),
            ("time change", "Changes of the time"),
            ("mix", USE),
        ],
    },
    Effect {
        name: equalizer::NAME,
        add: |types| types.insert(Equalizer),
        send: None,
        sidechain: Some(equalizer::SIDECHAIN),
        takes_notes: false,
        pause: None,
        note: OWN_SIDECHAIN,
        headings: &[
            ("way", USE),
            ("bands", "Bands"),
            ("threshold", "Bands that react to loudness"),
        ],
    },
    Effect {
        name: compressor::NAME,
        add: |types| types.insert(Compressor),
        send: None,
        sidechain: Some(compressor::SIDECHAIN),
        takes_notes: false,
        pause: None,
        note: OWN_SIDECHAIN,
        headings: &[
            ("way", USE),
            ("look ahead", "Compression"),
            ("mix", USE),
            ("sidechain low cut", "What it reacts to"),
            ("slow stage", "Slow stage"),
        ],
    },
    Effect {
        name: limiter::NAME,
        add: |types| types.insert(Limiter),
        send: None,
        sidechain: None,
        takes_notes: false,
        pause: None,
        note: "Only peaks above its ceiling change. Most sounds here stay below, so lower the ceiling to hear it.",
        headings: &[("way", USE), ("look ahead", "Limit")],
    },
    Effect {
        name: saturation::NAME,
        add: |types| types.insert(Saturation),
        send: None,
        sidechain: None,
        takes_notes: false,
        pause: None,
        note: "How much it bends depends on how loud the sound is.",
        headings: &[
            ("way", USE),
            ("drive", "Curve"),
            ("tilt before", "Tone and level"),
            ("mix", USE),
        ],
    },
    Effect {
        name: resonators::NAME,
        add: |types| types.insert(Resonators),
        send: Some(Decibels(0.0)),
        sidechain: None,
        takes_notes: true,
        pause: None,
        note: "It rings at the notes of the melody. Noise, surf and running water have none, so nothing rings there.",
        headings: &[("way", USE), ("voices", "Ringing"), ("mix", USE)],
    },
];

/// The one with this name.
pub(crate) fn find(name: &str) -> Option<&'static Effect> {
    EFFECTS.iter().find(|effect| effect.name == name)
}

/// What the page adds to the controls of the effect with this name. There is nothing for an instrument.
pub(crate) fn placing(name: &str) -> Descriptions {
    if find(name).is_none() {
        return Descriptions::default();
    }
    let way = Description::choice(
        WAY,
        "Through lets all of the sound go through the effect. Beside leaves the sound as it is, and \
         adds the effect to it, as behind a send.",
        Way::Through,
    );
    let level = Description::number(
        SEND_LEVEL,
        "How loud the effect is beside the sound. It does nothing if all goes through.",
        Decibels(-40.0)..=Decibels(12.0),
        Decibels(0.0),
    );
    let level = level.and_then(|level| level.in_steps_of(Decibels(0.5)));
    way.and_then(|way| Descriptions::parameters([way, level?]))
        .expect("two names, and defaults in their ranges")
}

impl Effect {
    /// The way that suits one of its presets, or the defaults, which are a preset without an id.
    pub(crate) fn way(&self, preset: &Preset) -> Values {
        match self.send {
            // These hold the original as well.
            Some(level) if preset.category != "insert" => {
                let way = Values::new().with(WAY, Way::Beside);
                if level == Decibels(0.0) {
                    way
                } else {
                    way.with(SEND_LEVEL, level)
                }
            }
            _ => Values::new(),
        }
    }
}

/// How much is heard of the sound as it came and of the effect, for a sound with this way.
pub(crate) fn shares(way: &Values) -> [f64; 2] {
    let level = way.get(SEND_LEVEL).unwrap_or(Decibels(0.0));
    match way.get(WAY) {
        Ok(Way::Beside) => [1.0, Ratio::from(level).0],
        _ => [0.0, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use tonemill::SampleRate;
    use tonemill::node::{Session, Signal};
    use tonemill::nodes::{basic, loop_delay, sink};

    use super::*;
    use crate::instruments::INSTRUMENTS;
    use crate::instruments::tests::check_headings;

    /// As for the instruments: whatever turns sound into sound has to be named here.
    #[test]
    fn no_effect_is_forgotten() {
        // These are parts of a graph, and by themselves nothing to browse.
        const SIMPLE: [&str; 11] = [
            basic::combine::NAME,
            basic::convert::NAME,
            basic::gain::NAME,
            basic::meter::NAME,
            basic::mix::NAME,
            basic::multiply::NAME,
            basic::pan::NAME,
            basic::pure_delay::NAME,
            basic::split::NAME,
            basic::width::NAME,
            loop_delay::NAME,
        ];
        let types = tonemill::nodes::registry::<f32>();
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        let mut found = 0;
        // An instrument may have an input as well.
        let instruments = INSTRUMENTS.iter().map(|one| one.name);
        let known = instruments.chain(SIMPLE).collect::<Vec<_>>();
        for name in types.names().filter(|name| !known.contains(name)) {
            let node = types.describe(name, &Values::new(), &session);
            let node = node.unwrap_or_else(|error| panic!("{name}: {error}"));
            let inputs = |signal| {
                let inputs = node.inputs().filter(move |input| input.signal == signal);
                inputs
                    .map(|input| input.name.to_string())
                    .collect::<Vec<_>>()
            };
            let heard = inputs(Signal::Audio);
            if heard.is_empty() || !node.outputs().any(|output| output.signal == Signal::Audio) {
                continue;
            }
            let effect = find(name).unwrap_or_else(|| panic!("{name} is missing"));
            let sidechain = effect.sidechain.map(Key::name);
            let expected = [Some(sink::IN.name()), sidechain].into_iter().flatten();
            assert_eq!(heard, expected.collect::<Vec<_>>(), "{name}");
            assert_eq!(
                effect.takes_notes,
                !inputs(Signal::Notes).is_empty(),
                "{name}"
            );
            found += 1;
        }
        assert_eq!(found, EFFECTS.len());
    }

    #[test]
    fn headings_name_what_is_there() {
        for effect in EFFECTS {
            check_headings(effect.name, effect.headings);
        }
    }

    /// A preset that has the original in it would bring it a second time.
    #[test]
    fn only_what_gives_nothing_but_the_effect_is_beside_the_sound() {
        let types = crate::engine::types();
        for effect in EFFECTS {
            for preset in types.presets(effect.name).expect("it is there") {
                let [dry, _] = shares(&effect.way(&preset));
                let mix = preset.values.get(reverb::MIX);
                let is_alone = effect.send.is_some() && mix.is_err();
                assert_eq!(dry > 0.0, is_alone, "{}", preset.id);
            }
        }
    }
}
