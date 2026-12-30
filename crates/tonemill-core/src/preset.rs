//! Presets: ready values for a node, with an id, and a name and a sentence for people.
//!
//! A [node type](crate::node::NodeType::presets) lists its own, and a
//! [`Registry`](crate::registry::Registry::presets) has those of every type. An application shows the
//! list, and copies what somebody chooses into a node:
//!
//! ```
//! use tonemill_core::data::{DataIdError, DataStore};
//! use tonemill_core::graph::NodeSpec;
//! use tonemill_core::preset::Preset;
//!
//! fn node(type_name: &str, preset: &Preset, store: &mut DataStore) -> Result<NodeSpec, DataIdError> {
//!     for (id, data) in &preset.data {
//!         // Another node may have it already.
//!         if store.get(*id).is_none() {
//!             store.insert(*id, data.clone())?;
//!         }
//!     }
//!     Ok(NodeSpec::from_preset(type_name, preset))
//! }
//! ```
//!
//! The graph holds the copy, and nothing leads from there back to the preset. So saved work keeps its
//! sound when a later version changes the values of a preset.
//!
//! A preset names only what differs from the defaults. So a node that is there already is
//! [replaced](crate::edit::Change::ReplaceNode), as with its values alone something of the sound before
//! would stay. And data stays in the store only as long as there is a handle for it, so an application
//! with an undo keeps the one that [`insert`](crate::data::DataStore::insert) gives.
//!
//! What an application keeps of a preset, as in a list of favourites or a link, is its
//! [id](Preset::id) with the name of the type. Its name, its category and its text can be others in
//! each version. To translate them, an application has a table of its own by type and id, and shows
//! what the preset says where that has no entry.

use std::borrow::Cow;

use crate::chance::Chance;
use crate::data::{Data, DataId};
use crate::parameter::{Key, ParameterType, ValueType, Values};

/// Values for a node of one type, as a place to start from.
///
/// They are checked when they are used, as all values in a graph are.
///
/// ```
/// use tonemill_core::parameter::Key;
/// use tonemill_core::preset::Preset;
/// use tonemill_core::unit::Hertz;
///
/// const CUTOFF: Key<Hertz> = Key::new("cutoff");
/// let preset = Preset::new("dusk", "Dusk")
///     .with_category("pad")
///     .with_text("Dark and calm, for chords that stay behind a voice.")
///     .with_value(CUTOFF, Hertz(400.0));
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct Preset {
    /// What programs know it by. No other preset of the type has the same id, and it is permanent,
    /// like the name of a parameter. It is short and can be read, in small letters and digits of ASCII
    /// with hyphens between the words, as in `round-bass`.
    pub id: Cow<'static, str>,
    /// Its name for people. It may change, and an application may show another one.
    pub name: Cow<'static, str>,
    /// What kind of sound it is, or for an effect what it is for. An application can sort by it.
    pub category: Cow<'static, str>,
    /// A sentence for people that says how it sounds, and when to use it.
    pub text: Cow<'static, str>,
    /// The settings that differ from the defaults of the type.
    pub settings: Values,
    /// The first values of parameters that differ from the defaults of the type.
    pub values: Values,
    /// The data that the settings name. It has to be in the [store](crate::data::DataStore) of the
    /// core before a node can read it, and a saved graph needs it as well.
    pub data: Vec<(DataId, Data)>,
}

impl Preset {
    /// A preset with this [id](Self::id) and this name, and with everything at its default. Its
    /// category and its text are empty.
    #[must_use]
    pub fn new(id: impl Into<Cow<'static, str>>, name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            category: Cow::Borrowed(""),
            text: Cow::Borrowed(""),
            settings: Values::new(),
            values: Values::new(),
            data: Vec::new(),
        }
    }

    /// The same in a [category](Self::category).
    #[must_use]
    pub fn with_category(mut self, category: impl Into<Cow<'static, str>>) -> Self {
        self.category = category.into();
        self
    }

    /// The same with a [sentence for people](Self::text).
    #[must_use]
    pub fn with_text(mut self, text: impl Into<Cow<'static, str>>) -> Self {
        self.text = text.into();
        self
    }

    /// The same with a setting.
    #[must_use]
    // Presets are long lists of calls, and with a copy of this for each one a program in WASM gets
    // much larger.
    #[inline(never)]
    pub fn with_setting<T: ValueType>(mut self, key: Key<T>, value: T) -> Self {
        self.settings.insert(key, value);
        self
    }

    /// The same with the first value of a parameter.
    #[must_use]
    #[inline(never)]
    pub fn with_value<T: ParameterType>(mut self, key: Key<T>, value: T) -> Self {
        self.values.insert(key, value);
        self
    }

    /// The same with a setting for a list of numbers, such as the harmonics of a wave.
    ///
    /// The id of the data follows from the numbers. So presets with the same numbers share them, and
    /// other numbers never come under the id that a saved graph has for the old ones.
    #[must_use]
    pub fn with_numbers(mut self, key: Key<DataId>, numbers: &[f64]) -> Self {
        let bits = numbers.iter().map(|number| number.to_bits());
        let id = DataId::new(bits.fold(Chance::new(0), Chance::of).bits());
        self.settings.insert(key, id);
        self.data.push((id, Data::Numbers(numbers.into())));
        self
    }
}
