//! The instruments of the page. To add one, add it to the list: everything else, such as its presets
//! and its controls, comes from what the engine says about it.

use tonemill::nodes::additive::Additive;
use tonemill::nodes::drums::Drums;
use tonemill::nodes::noise::Noise;
use tonemill::nodes::piano::Piano;
use tonemill::nodes::stream::Stream;
use tonemill::nodes::struck::Struck;
use tonemill::nodes::surf::Surf;
use tonemill::nodes::synthesizer::Synthesizer;
use tonemill::nodes::tuned_noise::TunedNoise;
use tonemill::nodes::{
    additive, drums, noise, piano, stream, struck, surf, synthesizer, tuned_noise,
};
use tonemill::parameter::Key;
use tonemill::preset::Preset;
use tonemill::registry::{Registry, RegistryError};
use tonemill::unit::{Decibels, Ratio};

use crate::melodies::{BEATS, Melody, NO_NOTES, TUNES};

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
    pub(crate) is_kit: bool,
    /// Its own sustain pedal. For any other instrument, the page holds the notes until the pedal of the
    /// melody goes up.
    pub(crate) pedal: Option<Key<Ratio>>,
    /// The level of one that takes no notes and sounds by itself. The page fades it in and out when
    /// somebody presses Play and Stop.
    pub(crate) level: Option<Key<Decibels>>,
    /// The melody that suits a preset best, by its id or its category. The first that fits counts,
    /// and a preset does without if there is none. The defaults are a preset without an id.
    pub(crate) suggestions: &'static [(&'static str, &'static str)],
    /// Headings for its controls: each begins with the setting or the parameter of this name, in the
    /// order of the engine. What is added there later falls under the heading before it.
    pub(crate) headings: &'static [(&'static str, &'static str)],
}

/// For what only a keyboard with pressure can play, and the melodies that do.
const PRESSED_KEYS: &str = "Pressure and timbre, for “Bends and pressure”";
const PRESSED_DRUMS: &str = "Pressure and timbre, for “Rolls and cymbals”";

/// All of them, in the order of the page.
pub(crate) const INSTRUMENTS: &[Instrument] = &[
    Instrument {
        name: synthesizer::NAME,
        add: |types| types.insert(Synthesizer::default()),
        melodies: TUNES,
        is_kit: false,
        pedal: None,
        level: None,
        suggestions: &[
            ("", "Slow line"),
            ("blown-bottle", "Low line"),
            ("chord-stab", "Short chords"),
            ("crisp-pluck", "Fast notes"),
            ("slow-pluck", "Low note and chords"),
            ("metal-chime", "Call and answer"),
            ("struck-glass", "High bells"),
            ("tremolo-keys", "Broken chords"),
            ("random-steps", "Long note"),
            ("deep-kick", "Rising strength"),
            ("falling-zap", "Call and answer"),
            ("bass", "Bass line"),
            ("lead", "Bends and pressure"),
            ("pad", "Slow chords"),
            ("strings and brass", "Chords"),
            ("winds", "Slow line"),
            ("keys", "Two hands"),
            ("plucks and bells", "Rising arpeggio"),
            ("rhythm", "Slow chords"),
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
            ("pressure to level", PRESSED_KEYS),
            ("level", "Notes and level"),
        ],
    },
    Instrument {
        name: piano::NAME,
        add: |types| types.insert(Piano::default()),
        melodies: TUNES,
        is_kit: false,
        pedal: Some(piano::SUSTAIN_PEDAL),
        level: None,
        suggestions: &[
            ("", "Broken chords"),
            ("under-the-lid", "Broken chords"),
            ("from-the-hall", "Low note and chords"),
            ("soft-and-close", "Two hands"),
            ("bright-edge", "Short chords"),
            ("dry-and-short", "Fast notes"),
            ("narrow-and-even", "Rising arpeggio"),
            ("out-of-tune", "Two hands"),
            ("muted-strings", "Fast notes"),
            ("deep-and-huge", "Low line"),
            ("small-and-thin", "Call and answer"),
            ("endless", "Long wash"),
            ("shimmer", "High bells"),
            ("on-the-stage", "Whole range"),
            ("at-the-bench", "Broken chords"),
            ("open-top", "Two hands"),
            ("small-upright-open", "Short chords"),
            ("living-room", "Call and answer"),
            ("lower-panel-off", "Leaping bass"),
            ("back-of-the-board", "Slow chords"),
            ("felt-upright", "Broken chords"),
            ("felt-grand", "Low note and chords"),
            ("small-upright-open-with-felt", "Slow line"),
            ("after-midnight", "Slow line"),
            ("strings-and-crook", "Broken chords"),
            ("hammers-and-hall", "Low note and chords"),
            ("top-and-back", "Two hands"),
            ("grand-in-mono", "Two hands"),
            ("felt-upright-in-mono", "Slow line"),
        ],
        headings: &[
            ("kind", "Piano"),
            ("voices", "Notes and level"),
            ("panels", "Piano"),
            ("sustain pedal", "Ringing"),
            ("hardness", "Hammers"),
            ("decay", "Ringing"),
            ("tuning", "Tuning"),
            ("velocity", "Notes and level"),
            ("pressure", PRESSED_KEYS),
            ("level", "Notes and level"),
            ("velocity to brightness", "Hammers"),
            ("loose timing", "Notes and level"),
            ("loose strength", "Notes and level"),
            ("microphones", "Where one listens"),
        ],
    },
    Instrument {
        name: struck::NAME,
        add: |types| types.insert(Struck),
        melodies: TUNES,
        is_kit: false,
        pedal: None,
        level: None,
        suggestions: &[
            ("", "Call and answer"),
            ("soft-mallets", "Slow chords"),
            ("muted-bar", "Short chords"),
            ("deep-wood", "Bass line"),
            ("dry-wood", "Fast notes"),
            ("steel-bars", "Slow line"),
            ("music-box", "High bells"),
            ("tower-bell", "Low line"),
            ("handbell", "Slow line"),
            ("wine-glasses", "Call and answer"),
            ("steel-string", "Fast notes"),
            ("long-wire", "Long note"),
            ("rubbed-rims", "Slow line"),
            ("evening-lute", "Call and answer"),
            ("glass-dust", "Long wash"),
            ("bars", "Two hands"),
            ("bells", "Call and answer"),
            ("glass and metal", "Long note"),
            ("strings", "Rising arpeggio"),
            ("texture", "Slow line"),
        ],
        headings: &[
            ("voices", "Notes and level"),
            ("partials", "What is struck, and how"),
            ("partial pitch", "Partials one by one"),
            ("partial tuning", "What is struck, and how"),
            ("decay", "Ringing"),
            ("tuning", "Tuning"),
            ("velocity", "Notes and level"),
            ("pressure", PRESSED_KEYS),
            ("width", "Notes and level"),
        ],
    },
    Instrument {
        name: tuned_noise::NAME,
        add: |types| types.insert(TunedNoise),
        melodies: TUNES,
        is_kit: false,
        pedal: None,
        level: None,
        suggestions: &[
            ("", "Chords"),
            ("blown-pipes", "Slow line"),
            ("whispered-chords", "Short chords"),
            ("night-wind", "Long note"),
            ("half-voice", "Chords"),
            ("thin-ice", "Slow line"),
            ("deep-pipe", "Low line"),
            ("air", "Slow chords"),
            ("wind harps", "Slow chords"),
        ],
        headings: &[
            ("voices", "Notes and level"),
            ("band tuning", "Bands"),
            ("movement", "Movement"),
            ("width", "Notes and level"),
            ("attack", "Envelope"),
            ("velocity to level", "Notes and level"),
            ("pressure to level", PRESSED_KEYS),
            ("level", "Notes and level"),
        ],
    },
    Instrument {
        name: additive::NAME,
        add: |types| types.insert(Additive),
        melodies: TUNES,
        is_kit: false,
        pedal: None,
        level: None,
        suggestions: &[
            ("", "Chords"),
            ("drawbars", "Chords"),
            ("chapel", "Slow chords"),
            ("small-harmonium", "Chords"),
            ("bottle-choir", "Low line"),
            ("warm-floor", "Low line"),
            ("springy-bass", "Bass line"),
            ("resting-finger", "Bass line"),
            ("paper-lute", "Rising arpeggio"),
            ("sleepy-chimes", "Slow line"),
            ("pads", "Slow chords"),
            ("winds", "Slow line"),
        ],
        headings: &[
            ("voices", "Notes and level"),
            ("partial pitch", "Partials"),
            ("partial tuning", "Agreement"),
            ("start phase", "Partials"),
            ("detune", "Sway"),
            ("breath", "Tone"),
            ("movement", "Movement"),
            ("width", "Notes and level"),
            ("attack", "Envelope"),
            ("velocity to level", "Notes and level"),
            ("pressure to level", PRESSED_KEYS),
            ("level", "Notes and level"),
        ],
    },
    Instrument {
        name: drums::NAME,
        add: |types| types.insert(Drums),
        melodies: BEATS,
        is_kit: true,
        pedal: None,
        level: None,
        suggestions: &[
            ("", "Plain beat"),
            ("high-and-tight", "Busy beat"),
            ("deep-and-heavy", "Sparse beat"),
            ("clicks-and-hiss", "Sparse beat"),
            ("bare-metal", "Sparse beat"),
            ("only-cymbals", "Rolls and cymbals"),
            ("acoustic", "Plain beat"),
            ("quiet", "Beat in six"),
            ("electronic", "Plain beat"),
            ("percussion", "Busy beat"),
        ],
        headings: &[
            ("voices", "The whole kit"),
            ("pitch", "Each drum"),
            ("variation", "The whole kit"),
            ("pressure", PRESSED_DRUMS),
            ("kit level", "The whole kit"),
        ],
    },
    Instrument {
        name: noise::NAME,
        add: |types| types.insert(Noise),
        melodies: NO_NOTES,
        is_kit: false,
        pedal: None,
        level: Some(noise::LEVEL),
        suggestions: &[],
        headings: &[
            ("colour", "Colour"),
            ("width", "Width and level"),
            ("movement", "Movement"),
            ("gust depth", "Gusts and waves"),
            ("level", "Width and level"),
        ],
    },
    Instrument {
        name: surf::NAME,
        add: |types| types.insert(Surf),
        melodies: NO_NOTES,
        is_kit: false,
        pedal: None,
        level: Some(surf::LEVEL),
        suggestions: &[],
        headings: &[
            ("wave time", "Waves"),
            ("distance", "Distance and movement"),
            ("wash", "Wash and far surf"),
            ("width", "Width and level"),
        ],
    },
    Instrument {
        name: stream::NAME,
        add: |types| types.insert(Stream),
        melodies: NO_NOTES,
        is_kit: false,
        pedal: None,
        level: Some(stream::LEVEL),
        suggestions: &[],
        headings: &[
            ("flow", "Water"),
            ("sparkle", "Sparkle and trickle"),
            ("width", "Width and level"),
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
    /// Whether notes start and end its sound.
    pub(crate) const fn takes_notes(&self) -> bool {
        self.level.is_none()
    }

    /// The name of the melody that suits a preset best.
    pub(crate) fn suggestion(&self, preset: &Preset) -> Option<&'static str> {
        let mut suggestions = self.suggestions.iter();
        let fits = |about: &str| about == preset.id || about == preset.category;
        Some(suggestions.find(|(about, _)| fits(about))?.1)
    }

    /// The melody with this name.
    pub(crate) fn melody(&self, name: &str) -> Option<&'static Melody> {
        self.melodies.iter().find(|melody| melody.name == name)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use tonemill::SampleRate;
    use tonemill::node::{Session, Signal};
    use tonemill::parameter::Values;

    use super::*;
    use crate::engine::types;
    use crate::text::{Described, Sound};

    /// Presets and parameters appear on the page by themselves, but an instrument has to be named here.
    #[test]
    fn no_instrument_is_forgotten() {
        // It brings in what an application has, and makes no sound of its own.
        const SOURCE: &str = tonemill::nodes::source::NAME;

        let types = tonemill::nodes::registry::<f32>();
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        for name in types.names() {
            let node = types.describe(name, &Values::new(), &session);
            let node = node.unwrap_or_else(|error| panic!("{name}: {error}"));
            let takes = |signal| node.inputs().any(|input| input.signal == signal);
            let sounds = node.outputs().any(|output| output.signal == Signal::Audio);
            let has_input = node.inputs().next().is_some();
            if (takes(Signal::Notes) || !has_input)
                && !takes(Signal::Audio)
                && sounds
                && name != SOURCE
            {
                let instrument = find(name).unwrap_or_else(|| panic!("{name} is missing"));
                assert_eq!(instrument.takes_notes(), has_input, "{name}");
            }
        }
    }

    /// A heading that names nothing would leave its controls under another one, and nobody would see
    /// why.
    pub(crate) fn check_headings(node: &'static str, headings: &[(&str, &str)]) {
        let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
        let described = Described::new(&Sound::new(node), &types(), &session);
        let described = described.expect("defaults that fit");
        let lists = described.lists().into_iter();
        let all: Vec<_> = lists.flat_map(|(_, list)| list.iter()).collect();
        let place = |name: &str| all.iter().position(|one| one.name() == name);
        let places: Vec<_> = headings.iter().map(|(name, _)| place(name)).collect();
        assert_eq!(places[0], Some(0), "{node}");
        assert!(
            places.is_sorted() && places.iter().all(Option::is_some),
            "{node}: {places:?}"
        );
    }

    #[test]
    fn headings_and_suggestions_name_what_is_there() {
        for instrument in INSTRUMENTS {
            check_headings(instrument.name, instrument.headings);

            for (_, heading) in instrument.headings {
                let melody = heading.split(['“', '”']).nth(1);
                assert!(melody.is_none_or(|name| instrument.melody(name).is_some()));
            }

            let mut presets = types().presets(instrument.name).expect("the type itself");
            presets.push(Preset::new("", ""));
            for (about, melody) in instrument.suggestions {
                // An id that is also a category would bring the melody to all of that category.
                let is_id = presets.iter().any(|one| one.id == *about);
                let is_category = presets.iter().any(|one| one.category == *about);
                assert!(is_id != is_category || about.is_empty(), "{about}");
                assert!(instrument.melody(melody).is_some(), "{melody}");
            }
        }
    }
}
