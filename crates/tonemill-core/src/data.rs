//! Data that nodes share: something large, such as a recorded sound, and when it is freed.

use std::collections::btree_map::{BTreeMap, Entry};
use std::error::Error;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use crate::SampleRate;

/// The name of data in a graph. The application chooses it, at random or from a fixed name. For data of
/// a [preset](crate::preset::Preset) it follows from the content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DataId(u64);

impl DataId {
    /// An id from its number.
    #[must_use]
    pub const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number of the id.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// Something large that nodes only read.
///
/// Its [`Debug`](fmt::Debug) says how much it is, and not what.
#[derive(Clone, PartialEq)]
#[non_exhaustive]
pub enum Data {
    /// A recorded sound, or the room of a reverb.
    Sound(Sound),
    /// A list of numbers, such as the partials of a bell. What they mean is a matter between the
    /// application and the node.
    Numbers(Box<[f64]>),
}

// Derived ones would write out every sample, here and wherever data is part of something.
impl fmt::Debug for Data {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sound(sound) => sound.fmt(f),
            Self::Numbers(numbers) => write!(f, "Numbers({})", numbers.len()),
        }
    }
}

/// What data has to hold.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Content {
    /// A [`Sound`].
    Sound,
    /// A list of numbers.
    Numbers {
        /// What they mean, as a text for people.
        meaning: String,
    },
}

impl Content {
    /// Whether this data holds it. Nobody can tell what numbers mean, so any list will do.
    #[must_use]
    pub const fn fits(&self, data: &Data) -> bool {
        matches!(
            (self, data),
            (Self::Sound, Data::Sound(_)) | (Self::Numbers { .. }, Data::Numbers(_))
        )
    }
}

/// A sound with its rate and at least one channel. All channels have the same length.
#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    rate: SampleRate,
    samples: Samples,
}

/// The samples of each channel, in the type in which they came.
#[derive(Clone, PartialEq)]
pub enum Samples {
    /// In `f32`.
    Single(Vec<Box<[f32]>>),
    /// In `f64`.
    Double(Vec<Box<[f64]>>),
}

impl fmt::Debug for Samples {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (kind, count, length) = match self {
            Self::Single(channels) => ("f32", channels.len(), channels.first().map(|c| c.len())),
            Self::Double(channels) => ("f64", channels.len(), channels.first().map(|c| c.len())),
        };
        let length = length.unwrap_or(0);
        write!(f, "Samples({kind}, {count} channels of {length})")
    }
}

impl Sound {
    /// A sound of this rate.
    ///
    /// # Errors
    ///
    /// If there is no channel, if their lengths differ, or if a sample is infinite or not a
    /// number.
    pub fn new(rate: SampleRate, samples: Samples) -> Result<Self, SoundError> {
        match &samples {
            Samples::Single(channels) => check_channels(channels, |sample| sample.is_finite()),
            Samples::Double(channels) => check_channels(channels, |sample| sample.is_finite()),
        }?;
        Ok(Self { rate, samples })
    }

    /// Its sample rate, which can be another than that of the session.
    #[must_use]
    pub const fn rate(&self) -> SampleRate {
        self.rate
    }

    /// Its samples.
    #[must_use]
    pub const fn samples(&self) -> &Samples {
        &self.samples
    }
}

fn check_channels<S>(
    channels: &[Box<[S]>],
    is_finite: impl Fn(&S) -> bool,
) -> Result<(), SoundError> {
    let length = channels.first().ok_or(SoundError::NoChannel)?.len();
    for (channel, samples) in channels.iter().enumerate() {
        if samples.len() != length {
            return Err(SoundError::Length { channel });
        }
        if let Some(sample) = samples.iter().position(|sample| !is_finite(sample)) {
            return Err(SoundError::NotFinite { channel, sample });
        }
    }
    Ok(())
}

/// Why something is not a sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SoundError {
    /// It has no channel.
    NoChannel,
    /// A channel is longer or shorter than the first one.
    Length {
        /// Which one, counted from 0.
        channel: usize,
    },
    /// A sample is infinite or not a number.
    NotFinite {
        /// Its channel, counted from 0.
        channel: usize,
        /// Its place in the channel, counted from 0.
        sample: usize,
    },
}

impl fmt::Display for SoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoChannel => f.write_str("a sound needs a channel"),
            Self::Length { channel } => write!(f, "channel {channel} has another length"),
            Self::NotFinite { channel, sample } => {
                write!(
                    f,
                    "sample {sample} of channel {channel} is not a finite number"
                )
            }
        }
    }
}

impl Error for SoundError {}

/// Data that was handed over. It stays as long as there is a copy of this handle.
///
/// A copy shares the data. The application holds one for as long as it wants to name the data in
/// a graph, and every node that reads the data holds one as well.
#[derive(Debug, Clone)]
pub struct DataHandle {
    id: DataId,
    data: Arc<Data>,
}

impl DataHandle {
    /// The id under which settings name the data.
    #[must_use]
    pub const fn id(&self) -> DataId {
        self.id
    }
}

impl Deref for DataHandle {
    type Target = Data;

    fn deref(&self) -> &Data {
        &self.data
    }
}

/// All data that was handed over. It belongs to the control side.
///
/// Its own copy of each handle is the last one, so a node that is dropped on the audio side frees
/// nothing. For the same reason it has to live longer than the nodes.
///
/// ```
/// use tonemill_core::data::{Data, DataId, DataStore};
///
/// let mut store = DataStore::new();
/// let bell = store.insert(DataId::new(7), Data::Numbers([1.0, 2.76, 5.4].into()))?;
/// assert_eq!(store.free_unused(), 0);
/// drop(bell);
/// assert_eq!(store.free_unused(), 1);
/// # Ok::<(), tonemill_core::data::DataIdError>(())
/// ```
#[derive(Debug, Default)]
pub struct DataStore(BTreeMap<DataId, DataHandle>);

impl DataStore {
    /// A store without data.
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Takes data under an id, and gives a handle for it.
    ///
    /// # Errors
    ///
    /// If there is other data under this id, which may return once that has been freed. The error
    /// gives the data back.
    pub fn insert(&mut self, id: DataId, data: Data) -> Result<DataHandle, DataIdError> {
        match self.0.entry(id) {
            Entry::Occupied(_) => Err(DataIdError { id, data }),
            Entry::Vacant(entry) => {
                let data = Arc::new(data);
                Ok(entry.insert(DataHandle { id, data }).clone())
            }
        }
    }

    /// Another store with the same data.
    pub(crate) fn share(&self) -> Self {
        Self(self.0.clone())
    }

    /// Another handle for the data under an id, for a node that is to read it.
    #[must_use]
    pub fn get(&self, id: DataId) -> Option<DataHandle> {
        self.0.get(&id).cloned()
    }

    /// Frees all data for which there is no other handle, and says how many that were. What an edit
    /// that waits needs stays.
    pub fn free_unused(&mut self) -> usize {
        let before = self.0.len();
        // Nobody can copy a handle that only the store has, so the count cannot rise meanwhile.
        self.0
            .retain(|_, handle| Arc::strong_count(&handle.data) > 1);
        before - self.0.len()
    }
}

/// Data was not taken, because there is other data under its id.
#[derive(Debug, Clone, PartialEq)]
pub struct DataIdError {
    /// The id.
    pub id: DataId,
    /// The data that was not taken.
    pub data: Data,
}

impl fmt::Display for DataIdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "there is other data under the id {}", self.id.get())
    }
}

impl Error for DataIdError {}
