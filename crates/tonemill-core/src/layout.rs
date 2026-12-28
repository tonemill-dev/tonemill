//! Channels, and what an edge does between two layouts.

use std::f64::consts::FRAC_1_SQRT_2;
use std::fmt;

use crate::{Audio, AudioMut, Sample};

/// One channel of a [`Layout`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Channel {
    /// The left one of the two channels that stereo has.
    Left,
    /// The right one of the two channels that stereo has.
    Right,
    /// Any other channel, and how much of it goes to the left and to the right in stereo.
    Other {
        /// The gain on the way to the left.
        left: f64,
        /// The gain on the way to the right.
        right: f64,
    },
}

impl Channel {
    const CENTRE: Self = Self::Other {
        left: FRAC_1_SQRT_2,
        right: FRAC_1_SQRT_2,
    };
    const LOW_EFFECTS: Self = Self::Other {
        left: 0.0,
        right: 0.0,
    };
    /// To the side, behind or above.
    const ON_THE_LEFT: Self = Self::Other {
        left: FRAC_1_SQRT_2,
        right: 0.0,
    };
    const ON_THE_RIGHT: Self = Self::Other {
        left: 0.0,
        right: FRAC_1_SQRT_2,
    };

    /// The gains on the way to the left and to the right.
    #[must_use]
    pub const fn shares(self) -> (f64, f64) {
        match self {
            Self::Left => (1.0, 0.0),
            Self::Right => (0.0, 1.0),
            Self::Other { left, right } => (left, right),
        }
    }
}

/// The channels that sound is made of.
///
/// The channels of the built-in layouts are in the order of WAV files.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    channels: Vec<Channel>,
    /// The places of left and right. Only mono has none.
    pair: Option<(usize, usize)>,
}

impl Layout {
    /// A layout with these channels: one left, one right, and any others, in any order.
    ///
    /// # Errors
    ///
    /// If left or right is missing or there twice, or if a share is not a finite number.
    pub fn new(channels: impl Into<Vec<Channel>>) -> Result<Self, LayoutError> {
        let channels = channels.into();
        let (mut left, mut right) = (None, None);
        for (index, channel) in channels.iter().enumerate() {
            match channel {
                Channel::Left if left.is_some() => return Err(LayoutError::SecondLeft(index)),
                Channel::Left => left = Some(index),
                Channel::Right if right.is_some() => return Err(LayoutError::SecondRight(index)),
                Channel::Right => right = Some(index),
                Channel::Other { left, right } if left.is_finite() && right.is_finite() => {}
                Channel::Other { .. } => return Err(LayoutError::ShareNotFinite(index)),
            }
        }
        let left = left.ok_or(LayoutError::NoLeft)?;
        let right = right.ok_or(LayoutError::NoRight)?;
        Ok(Self {
            channels,
            pair: Some((left, right)),
        })
    }

    /// One channel, which goes unchanged into both sides of stereo.
    #[must_use]
    pub fn mono() -> Self {
        Self {
            channels: vec![Channel::Other {
                left: 1.0,
                right: 1.0,
            }],
            pair: None,
        }
    }

    /// Left and right.
    #[must_use]
    pub fn stereo() -> Self {
        Self::beginning_with_a_pair(&[])
    }

    /// Left, right, centre, low effects, and left and right behind.
    #[must_use]
    pub fn surround_5_1() -> Self {
        Self::beginning_with_a_pair(&[
            Channel::CENTRE,
            Channel::LOW_EFFECTS,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
        ])
    }

    /// As 5.1, and then left and right at the sides.
    #[must_use]
    pub fn surround_7_1() -> Self {
        Self::beginning_with_a_pair(&[
            Channel::CENTRE,
            Channel::LOW_EFFECTS,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
        ])
    }

    /// As 7.1, and then four above: left and right in front, left and right behind.
    #[must_use]
    pub fn surround_7_1_4() -> Self {
        Self::beginning_with_a_pair(&[
            Channel::CENTRE,
            Channel::LOW_EFFECTS,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
            Channel::ON_THE_LEFT,
            Channel::ON_THE_RIGHT,
        ])
    }

    fn beginning_with_a_pair(others: &[Channel]) -> Self {
        Self {
            channels: [&[Channel::Left, Channel::Right], others].concat(),
            pair: Some((0, 1)),
        }
    }

    /// The channels, in their order.
    #[must_use]
    pub fn channels(&self) -> &[Channel] {
        &self.channels
    }
}

/// Why a list of channels is no [`Layout`]. Channels are counted from 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LayoutError {
    /// No channel is left.
    NoLeft,
    /// No channel is right.
    NoRight,
    /// This channel is left, and one before it as well.
    SecondLeft(usize),
    /// This channel is right, and one before it as well.
    SecondRight(usize),
    /// A share of this channel is infinite or not a number.
    ShareNotFinite(usize),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoLeft => write!(f, "a layout without a left channel"),
            Self::NoRight => write!(f, "a layout without a right channel"),
            Self::SecondLeft(index) => write!(f, "channel {index} is a second left one"),
            Self::SecondRight(index) => write!(f, "channel {index} is a second right one"),
            Self::ShareNotFinite(index) => {
                write!(f, "a share of channel {index} is not a finite number")
            }
        }
    }
}

impl std::error::Error for LayoutError {}

/// What an edge does with sound on its way from one layout to another.
///
/// | From | To | Rule |
/// |---|---|---|
/// | Any | The same | Unchanged |
/// | Mono | Any | Unchanged into left and right |
/// | Any | Stereo | Each channel by its shares |
/// | Any | Mono | As into stereo, then half of left and right |
///
/// Between two others, sound goes through stereo. Channels that get nothing are silent.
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
        pair: (usize, usize),
    },
}

impl Conversion {
    /// The way between two layouts.
    #[must_use]
    pub fn new(from: &Layout, to: &Layout) -> Self {
        let shares = from.channels.iter().map(|channel| channel.shares());
        Self(match to.pair {
            _ if from == to => Way::Unchanged,
            None => Way::ToMono(shares.map(|(left, right)| left + right).collect()),
            Some(pair) => Way::ToPair {
                shares: shares.collect(),
                pair,
            },
        })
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
                    if index == pair.0 {
                        add_up(to, shares.map(|(share, from)| (share.0, from)));
                    } else if index == pair.1 {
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
