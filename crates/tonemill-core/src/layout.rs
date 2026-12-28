//! Channels, and what sound becomes between two layouts.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::f64::consts::FRAC_1_SQRT_2;
use std::fmt;
use std::sync::Arc;

use crate::{Audio, AudioMut, Sample};

/// Where a channel is heard from, as two angles in degrees at the listener.
///
/// The signs and the places of the built-in layouts are those of ITU-R BS.2051.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Direction {
    /// To the side: 0 in front, 90 on the left, -90 on the right and 180 behind.
    pub azimuth: f64,
    /// Upward: 0 at the height of the ears, 90 above and -90 below.
    pub elevation: f64,
}

impl Direction {
    /// The direction with these angles.
    #[must_use]
    pub const fn new(azimuth: f64, elevation: f64) -> Self {
        Self { azimuth, elevation }
    }

    /// The same direction, always with the same two numbers. `None` if there is none.
    fn normal(self) -> Option<Self> {
        let Self { azimuth, elevation } = self;
        if !(-180.0..=180.0).contains(&azimuth) || !(-90.0..=90.0).contains(&elevation) {
            return None;
        }
        let is_on_the_axis = elevation.abs() >= 90.0;
        Some(Self {
            azimuth: match azimuth {
                _ if is_on_the_axis => 0.0,
                behind if behind <= -180.0 => 180.0,
                azimuth => azimuth,
            },
            elevation,
        })
    }
}

/// The side on which a channel is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// On the left.
    Left,
    /// In front, behind, above or below.
    Middle,
    /// On the right.
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// One of the two that stereo has.
    Front,
    LowEffects,
    Other,
}

/// One channel of a [`Layout`].
///
/// Two channels are the same if they have the same direction and the same role. Their names do not
/// matter.
#[derive(Debug, Clone)]
pub struct Channel {
    place: Cow<'static, str>,
    role: Role,
    /// Only one for low effects has none.
    direction: Option<Direction>,
}

impl Channel {
    /// The left or the right one of the pair in front, which is all that stereo has. The direction
    /// says which.
    #[must_use]
    pub const fn front(direction: Direction) -> Self {
        Self {
            place: Cow::Borrowed("front"),
            role: Role::Front,
            direction: Some(direction),
        }
    }

    /// Any other channel, by the name of its place, such as "rear". The left and the right one of a
    /// pair have the same.
    #[must_use]
    pub fn at(place: impl Into<Cow<'static, str>>, direction: Direction) -> Self {
        Self {
            place: place.into(),
            role: Role::Other,
            direction: Some(direction),
        }
    }

    /// One for low effects, which has no direction.
    ///
    /// Players make it 10 dB louder than the others, so only what was made for it may go there.
    #[must_use]
    pub fn low_effects(place: impl Into<Cow<'static, str>>) -> Self {
        Self {
            place: place.into(),
            role: Role::LowEffects,
            direction: None,
        }
    }

    /// The name of its place, which the two channels of a pair share.
    #[must_use]
    pub fn place(&self) -> &str {
        &self.place
    }

    /// The name that no other channel of its layout has: that of its place, and its side.
    #[must_use]
    pub fn name(&self) -> String {
        match self.side() {
            Side::Left => format!("{} left", self.place),
            Side::Middle => self.place.clone().into_owned(),
            Side::Right => format!("{} right", self.place),
        }
    }

    /// Where it is heard from. `None` for low effects.
    #[must_use]
    pub const fn direction(&self) -> Option<Direction> {
        self.direction
    }

    /// The side on which it is heard. One for low effects is in the middle.
    #[must_use]
    pub fn side(&self) -> Side {
        match self.direction {
            Some(Direction { azimuth, .. }) if azimuth > 0.0 && azimuth < 180.0 => Side::Left,
            Some(Direction { azimuth, .. }) if azimuth < 0.0 && azimuth > -180.0 => Side::Right,
            _ => Side::Middle,
        }
    }

    /// Whether it is one of the pair in front.
    #[must_use]
    pub const fn is_front(&self) -> bool {
        matches!(self.role, Role::Front)
    }

    /// Whether it is one for low effects.
    #[must_use]
    pub const fn is_for_low_effects(&self) -> bool {
        matches!(self.role, Role::LowEffects)
    }

    /// How much of it goes to the left and to the right in stereo, as in ITU-R BS.775.
    fn shares(&self) -> (f64, f64) {
        let share = match self.role {
            Role::Front => 1.0,
            Role::LowEffects => return (0.0, 0.0),
            Role::Other => FRAC_1_SQRT_2,
        };
        match self.side() {
            Side::Left => (share, 0.0),
            Side::Middle => (share, share),
            Side::Right => (0.0, share),
        }
    }
}

impl PartialEq for Channel {
    fn eq(&self, other: &Self) -> bool {
        (self.role, self.direction) == (other.role, other.direction)
    }
}

/// The channels that sound is made of.
///
/// Mono, stereo and three larger ones are built in, with their channels in the order of WAV files.
/// An application can describe others:
///
/// ```
/// use tonemill_core::{Channel, Layout, Direction};
///
/// let quad = Layout::new([
///     Channel::front(Direction::new(45.0, 0.0)),
///     Channel::front(Direction::new(-45.0, 0.0)),
///     Channel::at("rear", Direction::new(135.0, 0.0)),
///     Channel::at("rear", Direction::new(-135.0, 0.0)),
/// ])?;
/// assert_eq!(quad.channels()[2].name(), "rear left");
/// # Ok::<(), tonemill_core::LayoutError>(())
/// ```
///
/// Two layouts are the same if their channels are, in the same order. A copy is cheap.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    channels: Arc<[Channel]>,
    /// The places of left and right in front. Only mono has none.
    pair: Option<[usize; 2]>,
    size: Size,
}

/// What decides whether one layout fits into another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Size {
    Mono,
    Stereo,
    /// Everything else.
    Surround,
}

impl Layout {
    /// A layout with these channels: a left and a right one in front, and any others, in any order.
    ///
    /// # Errors
    ///
    /// If the left or the right one in front is missing or there twice, if a direction does not
    /// exist, or if two channels cannot be told apart by name.
    pub fn new(channels: impl Into<Vec<Channel>>) -> Result<Self, LayoutError> {
        let mut channels = channels.into();
        let (mut left, mut right) = (None, None);
        for (index, channel) in channels.iter_mut().enumerate() {
            if let Some(direction) = &mut channel.direction {
                *direction = direction.normal().ok_or(LayoutError::Direction(index))?;
            }
            if channel.is_front() {
                let (place, second) = match channel.side() {
                    Side::Left => (&mut left, LayoutError::SecondLeft(index)),
                    Side::Right => (&mut right, LayoutError::SecondRight(index)),
                    Side::Middle => return Err(LayoutError::FrontInTheMiddle(index)),
                };
                if place.replace(index).is_some() {
                    return Err(second);
                }
            }
        }
        let left = left.ok_or(LayoutError::NoLeft)?;
        let right = right.ok_or(LayoutError::NoRight)?;
        check_names(&channels)?;
        let is_stereo = channels == stereo();
        Ok(Self {
            channels: channels.into(),
            pair: Some([left, right]),
            size: if is_stereo {
                Size::Stereo
            } else {
                Size::Surround
            },
        })
    }

    /// One channel, which goes unchanged into both sides of stereo.
    #[must_use]
    pub fn mono() -> Self {
        Self {
            channels: Arc::new([Channel::at("centre", CENTRE)]),
            pair: None,
            size: Size::Mono,
        }
    }

    /// Left and right.
    #[must_use]
    pub fn stereo() -> Self {
        Self {
            size: Size::Stereo,
            ..Self::beginning_with_a_pair([])
        }
    }

    /// Left, right, centre, low effects, and left and right behind.
    #[must_use]
    pub fn surround_5_1() -> Self {
        Self::beginning_with_a_pair(centre_and_low_effects().chain(pair("rear", 110.0, 0.0)))
    }

    /// Left, right, centre, low effects, left and right behind, and left and right at the sides.
    #[must_use]
    pub fn surround_7_1() -> Self {
        Self::beginning_with_a_pair(around())
    }

    /// As 7.1, and then four above: left and right in front, left and right behind.
    #[must_use]
    pub fn surround_7_1_4() -> Self {
        let above = pair("top front", 45.0, 30.0)
            .into_iter()
            .chain(pair("top rear", 135.0, 30.0));
        Self::beginning_with_a_pair(around().chain(above))
    }

    fn beginning_with_a_pair(others: impl IntoIterator<Item = Channel>) -> Self {
        Self {
            channels: stereo().into_iter().chain(others).collect(),
            pair: Some([0, 1]),
            size: Size::Surround,
        }
    }

    /// The channels, in their order.
    #[must_use]
    pub fn channels(&self) -> &[Channel] {
        &self.channels
    }

    /// The places of the left and the right channel in front. Mono has none.
    #[must_use]
    pub const fn pair(&self) -> Option<[usize; 2]> {
        self.pair
    }

    pub(crate) const fn size(&self) -> Size {
        self.size
    }

    /// Whether an edge can lead from this layout to another one, which is the same or larger.
    pub(crate) fn fits_into(&self, other: &Self) -> bool {
        self.size < other.size || self == other
    }
}

/// As in `30°`, or `45° and 30° up`.
impl fmt::Display for Direction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { azimuth, elevation } = *self;
        write!(f, "{azimuth}°")?;
        let (height, way) = (elevation.abs(), if elevation > 0.0 { "up" } else { "down" });
        if height > 0.0 {
            write!(f, " and {height}° {way}")?;
        }
        Ok(())
    }
}

/// The name of a built-in layout, and all channels of any other.
impl fmt::Display for Layout {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let known = [
            ("mono", Self::mono()),
            ("stereo", Self::stereo()),
            ("5.1", Self::surround_5_1()),
            ("7.1", Self::surround_7_1()),
            ("7.1.4", Self::surround_7_1_4()),
        ];
        if let Some((name, _)) = known.iter().find(|(_, layout)| layout == self) {
            return f.write_str(name);
        }
        write!(f, "a layout of {} channels (", self.channels.len())?;
        for (index, channel) in self.channels.iter().enumerate() {
            let separator = if index == 0 { "" } else { ", " };
            write!(f, "{separator}{}", channel.name())?;
            match channel.direction {
                Some(direction) => write!(f, " at {direction}")?,
                None => write!(f, " for low effects")?,
            }
        }
        write!(f, ")")
    }
}

const CENTRE: Direction = Direction::new(0.0, 0.0);

fn stereo() -> [Channel; 2] {
    [30.0, -30.0].map(|azimuth| Channel::front(Direction::new(azimuth, 0.0)))
}

fn centre_and_low_effects() -> impl Iterator<Item = Channel> {
    let centre = Channel::at("centre", CENTRE);
    [centre, Channel::low_effects("low effects")].into_iter()
}

fn pair(place: &'static str, azimuth: f64, elevation: f64) -> [Channel; 2] {
    [azimuth, -azimuth].map(|azimuth| Channel::at(place, Direction::new(azimuth, elevation)))
}

/// What 7.1 has beside the pair in front.
fn around() -> impl Iterator<Item = Channel> {
    centre_and_low_effects()
        .chain(pair("rear", 135.0, 0.0))
        .chain(pair("side", 90.0, 0.0))
}

/// Channels have to differ in name. As a pair can stand for its two channels, its name counts too.
fn check_names(channels: &[Channel]) -> Result<(), LayoutError> {
    let mut names = BTreeSet::new();
    for (index, channel) in channels.iter().enumerate() {
        let is_second = channels[..index]
            .iter()
            .any(|one| one.place == channel.place && one.side() != channel.side());
        let pair = is_second.then(|| channel.place.clone().into_owned());
        for name in [Some(channel.name()), pair].into_iter().flatten() {
            if !names.insert(name) {
                return Err(LayoutError::Name(index));
            }
        }
    }
    Ok(())
}

/// Why a list of channels is no [`Layout`]. Channels are counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LayoutError {
    /// No channel is the left one in front.
    NoLeft,
    /// No channel is the right one in front.
    NoRight,
    /// This channel is the left one in front, and one before it as well.
    SecondLeft(usize),
    /// This channel is the right one in front, and one before it as well.
    SecondRight(usize),
    /// This channel is one of the pair in front, but on neither side.
    FrontInTheMiddle(usize),
    /// An angle of this channel is beyond its limits.
    Direction(usize),
    /// This channel, or the pair that it completes, has the name of another one.
    Name(usize),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLeft => write!(f, "a layout without a left channel in front"),
            Self::NoRight => write!(f, "a layout without a right channel in front"),
            Self::SecondLeft(index) => write!(f, "channel {index} is a second left one in front"),
            Self::SecondRight(index) => write!(f, "channel {index} is a second right one in front"),
            Self::FrontInTheMiddle(index) => write!(
                f,
                "channel {index} is one of the pair in front, but on neither side"
            ),
            Self::Direction(index) => write!(
                f,
                "channel {index} has an azimuth beyond 180 degrees or an elevation beyond 90"
            ),
            Self::Name(index) => write!(f, "channel {index} has the name of another one"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// What becomes of sound between one layout and another.
///
/// | From | To | Rule |
/// |---|---|---|
/// | Any | The same | Unchanged |
/// | Mono | Any | Unchanged into left and right |
/// | Stereo | A larger one | Left into left, and right into right |
/// | A larger one | Stereo | Each channel to its side: left and right as they are, all others with -3 dB. What is in the middle goes to both, and low effects go nowhere |
/// | Any | Mono | As into stereo, then half of left and right |
///
/// Channels that get nothing are silent. An edge only leads into the same or a larger layout.
#[derive(Debug, Clone, PartialEq)]
pub struct Conversion(Way);

#[derive(Debug, Clone, PartialEq)]
enum Way {
    Unchanged,
    /// The sum of both shares of each channel.
    ToMono(Vec<f64>),
    ToPair {
        /// Those of each channel.
        shares: Vec<(f64, f64)>,
        /// The places of left and right.
        pair: [usize; 2],
    },
}

impl Conversion {
    /// The way between two layouts. `None` if they differ and are both larger than stereo, as then
    /// nobody can say which channel belongs to which.
    #[must_use]
    pub fn new(from: &Layout, to: &Layout) -> Option<Self> {
        let shares = from.channels.iter().map(|channel| match from.pair {
            None => (1.0, 1.0),
            Some(_) => channel.shares(),
        });
        let way = match to.pair {
            _ if from == to => Way::Unchanged,
            None => Way::ToMono(shares.map(|(left, right)| left + right).collect()),
            Some(_) if from.size == Size::Surround && to.size == Size::Surround => return None,
            Some(pair) => Way::ToPair {
                shares: shares.collect(),
                pair,
            },
        };
        Some(Self(way))
    }

    /// Whether both layouts are the same.
    #[must_use]
    pub fn is_unchanged(&self) -> bool {
        self.0 == Way::Unchanged
    }

    /// Converts a stretch. Both sides need the channels of their layout and the same length.
    pub fn apply<S: Sample>(&self, from: Audio<'_, S>, to: &mut AudioMut<'_, S>) {
        match &self.0 {
            Way::Unchanged => {
                for (to, from) in to.channels_mut().zip(from.channels()) {
                    add_up(to, [(1.0, from)]);
                }
            }
            Way::ToMono(gains) => {
                for to in to.channels_mut() {
                    add_up(to, gains.iter().copied().zip(from.channels()));
                    // At the end, so that mono comes back from stereo without any rounding.
                    for to in to {
                        *to *= S::from_f64(0.5);
                    }
                }
            }
            Way::ToPair { shares, pair } => {
                for (index, to) in to.channels_mut().enumerate() {
                    let shares = shares.iter().zip(from.channels());
                    if index == pair[0] {
                        add_up(to, shares.map(|(share, from)| (share.0, from)));
                    } else if index == pair[1] {
                        add_up(to, shares.map(|(share, from)| (share.1, from)));
                    } else {
                        to.fill(S::ZERO);
                    }
                }
            }
        }
    }
}

/// Fills a channel with a sum of others, each with its gain. The first one is not added to zero, so
/// a single one with a gain of 1 stays the same bit for bit.
fn add_up<'a, S: Sample>(to: &mut [S], from: impl IntoIterator<Item = (f64, &'a [S])>) {
    let audible = from.into_iter().filter(|(gain, _)| *gain != 0.0);
    for (place, (gain, from)) in audible.enumerate() {
        let gain = S::from_f64(gain);
        if place == 0 {
            for (to, from) in to.iter_mut().zip(from) {
                *to = *from * gain;
            }
        } else {
            for (to, from) in to.iter_mut().zip(from) {
                *to += *from * gain;
            }
        }
    }
}
