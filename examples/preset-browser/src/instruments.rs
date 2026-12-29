//! The instruments of the page. To add one, add it to the list: everything else, such as its presets
//! and its controls, comes from what the engine says about it.

use tonemill::nodes::drums::Drums;
use tonemill::nodes::struck::Struck;
use tonemill::nodes::synthesizer::Synthesizer;
use tonemill::nodes::{drums, struck, synthesizer};
use tonemill::registry::{Registry, RegistryError};

use crate::melodies::{BEATS, Melody, TUNES};

/// An instrument, and what the page needs to know beside what the engine says.
#[derive(Debug)]
pub(crate) struct Instrument {
    /// The permanent name of its type.
    pub(crate) name: &'static str,
    /// Makes the type known to the core.
    pub(crate) add: fn(&mut Registry<f32>) -> Result<(), RegistryError>,
    /// What it can play. The first one is chosen at the beginning.
    pub(crate) melodies: &'static [Melody],
    /// Whether each strike has a sound of its own, which has no pitch that a picture could follow.
    pub(crate) is_struck: bool,
    /// The melody that suits a preset best, by its name or its category. The first that fits counts,
    /// and a preset does without if there is none.
    pub(crate) suggestions: &'static [(&'static str, &'static str)],
    /// Headings for its controls: each begins with the setting or the parameter of this name, in the
    /// order of the engine. What is added there later falls under the heading before it.
    pub(crate) headings: &'static [(&'static str, &'static str)],
}

/// For what only a keyboard with pressure can play.
const UNPLAYED: &str = "Pressure and timbre, which these melodies do not use";

/// All of them, in the order of the page.
pub(crate) const INSTRUMENTS: &[Instrument] = &[
    Instrument {
        name: synthesizer::NAME,
        add: |types| types.insert(Synthesizer::default()),
        melodies: TUNES,
        is_struck: false,
        suggestions: &[
            ("Blown bottle", "Low line"),
            ("winds", "Slow line"),
            ("bass", "Bass line"),
            ("lead", "Slow line"),
            ("pad", "Chords"),
            ("strings and brass", "Chords"),
            ("keys", "Short chords"),
            ("plucks and bells", "Fast notes"),
            ("rhythm", "Long note"),
            ("effect", "Long note"),
        ],
        headings: &[
            ("voices", "Notes and level"),
            ("own wave", "Oscillators"),
            ("mode", "Notes and level"),
            ("wave", "Oscillators"),
            ("ring level", "Ring, modulation and noise"),
            ("filter", "Filter"),
            ("envelope to pitch", "Oscillators"),
            (
                "envelope to frequency modulation",
                "Ring, modulation and noise",
            ),
            ("envelope to oscillator level", "Oscillators"),
            ("attack", "Envelopes"),
            ("slow rate", "Slow movement"),
            ("velocity to level", "Velocity"),
            ("pressure to level", UNPLAYED),
            ("level", "Notes and level"),
        ],
    },
    Instrument {
        name: struck::NAME,
        add: |types| types.insert(Struck),
        melodies: TUNES,
        is_struck: false,
        suggestions: &[],
        headings: &[
            ("voices", "Notes and level"),
            ("partials", "What is struck, and how"),
            ("decay", "Ringing"),
            ("tuning", "Tuning"),
            ("velocity", "Notes and level"),
            ("pressure", UNPLAYED),
            ("width", "Notes and level"),
        ],
    },
    Instrument {
        name: drums::NAME,
        add: |types| types.insert(Drums),
        melodies: BEATS,
        is_struck: true,
        suggestions: &[],
        headings: &[
            ("voices", "The whole kit"),
            ("pitch", "Each drum"),
            ("variation", "The whole kit"),
            ("pressure", UNPLAYED),
        ],
    },
];

/// The one with this name.
pub(crate) fn find(name: &str) -> Option<&'static Instrument> {
    INSTRUMENTS
        .iter()
        .find(|instrument| instrument.name == name)
}

impl Instrument {
    /// The melody with this name.
    pub(crate) fn melody(&self, name: &str) -> Option<&'static Melody> {
        self.melodies.iter().find(|melody| melody.name == name)
    }
}

#[cfg(test)]
mod tests {
    use tonemill::SampleRate;
    use tonemill::node::Session;
    use tonemill::parameter::Values;

    use super::*;

    /// A heading that names nothing would leave its controls under another one, and nobody would see
    /// why.
    #[test]
    fn headings_and_suggestions_name_what_is_there() {
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        for instrument in INSTRUMENTS {
            let mut types = Registry::<f32>::new();
            (instrument.add)(&mut types).expect("a type of its own");
            let settings = types.settings(instrument.name).expect("the type itself");
            let node = types.describe(instrument.name, &Values::new(), &session);
            let node = node.expect("defaults that fit");
            let all: Vec<_> = settings.iter().chain(node.parameters().iter()).collect();
            let places: Vec<_> = instrument
                .headings
                .iter()
                .map(|(name, _)| all.iter().position(|one| one.name() == *name))
                .collect();
            assert_eq!(places[0], Some(0), "{}", instrument.name);
            assert!(
                places.is_sorted() && places.iter().all(Option::is_some),
                "{places:?}"
            );

            let presets = types.presets(instrument.name).expect("the type itself");
            for (about, melody) in instrument.suggestions {
                let mut presets = presets.iter();
                assert!(
                    presets.any(|one| one.name == *about || one.category == *about),
                    "{about}"
                );
                assert!(instrument.melody(melody).is_some(), "{melody}");
            }
        }
    }
}
