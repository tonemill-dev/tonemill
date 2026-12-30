//! Quality profiles: what trades fidelity for speed.

use std::error::Error;
use std::fmt;

use crate::unit::Decibels;

/// What the nodes of a session hold to where fidelity costs time.
///
/// A node never asks which profile it is, only for the values in it. So a profile of an
/// application's own works with every node:
///
/// ```
/// use tonemill_core::profile::{Fidelity, Profile};
/// use tonemill_core::unit::Decibels;
///
/// let sketch = Profile::draft()
///     .with_oversampling(1)?
///     .with_rest_level(Decibels(-80.0))?;
/// assert_eq!(sketch.fidelity(), Fidelity::Reduced);
/// # Ok::<(), tonemill_core::profile::ProfileError>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    fidelity: Fidelity,
    oversampling: u32,
    rest_level: Decibels,
    shortest_loop_delay: ShortestLoopDelay,
}

/// The shortest loop delay that a profile allows in a loop.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShortestLoopDelay {
    /// One sample, so that every loop delay lasts as long as it says.
    #[default]
    Sample,
    /// One control step.
    ControlStep,
}

/// Which way a node takes where it has two.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fidelity {
    /// The better one.
    #[default]
    Full,
    /// The faster one.
    Reduced,
}

impl Profile {
    /// The reference, for listening and for files.
    #[must_use]
    pub const fn render() -> Self {
        Self {
            fidelity: Fidelity::Full,
            oversampling: 32,
            rest_level: Decibels(f64::NEG_INFINITY),
            shortest_loop_delay: ShortestLoopDelay::Sample,
        }
    }

    /// A faster one, for work in progress and for slow computers.
    ///
    /// Its shortest [loop delay](Self::with_shortest_loop_delay) is a control step. So what depends on a
    /// shorter one sounds different, such as a string that is tuned by its loop.
    #[must_use]
    pub const fn draft() -> Self {
        Self {
            fidelity: Fidelity::Reduced,
            oversampling: 4,
            rest_level: Decibels(-100.0),
            shortest_loop_delay: ShortestLoopDelay::ControlStep,
        }
    }

    /// The same with another way for nodes that have two.
    #[must_use]
    pub const fn with_fidelity(self, fidelity: Fidelity) -> Self {
        Self { fidelity, ..self }
    }

    /// The same with another highest factor for oversampling, where 1 is none.
    ///
    /// # Errors
    ///
    /// If it is not a power of two.
    pub const fn with_oversampling(self, factor: u32) -> Result<Self, ProfileError> {
        if !factor.is_power_of_two() {
            return Err(ProfileError::Oversampling(factor));
        }
        Ok(Self {
            oversampling: factor,
            ..self
        })
    }

    /// The same with another level below which a node may rest. Minus infinity lets it rest only
    /// when its sound is exactly zero.
    ///
    /// # Errors
    ///
    /// If it is above full scale or not a number.
    pub fn with_rest_level(self, level: Decibels) -> Result<Self, ProfileError> {
        if level <= Decibels(0.0) {
            Ok(Self {
                rest_level: level,
                ..self
            })
        } else {
            Err(ProfileError::RestLevel(level.0))
        }
    }

    /// The same with another shortest [loop delay](crate::nodes::loop_delay).
    ///
    /// A loop that is shorter than a control step takes more time, as its nodes are computed in
    /// stretches that are as short. With a control step as the shortest loop delay, there are such loops
    /// only where latency takes up most of it.
    ///
    /// A graph with a shorter loop delay is not refused. It plays with a longer one instead, so that its
    /// loop lasts longer than the graph says: an echo comes later, and a loop that has a pitch sounds
    /// lower. The application learns of it through a
    /// [condition](crate::condition::Condition::LoopLengthened) that says by how much, and has to tell
    /// the listener, who otherwise hears a difference without a reason. A loop delay that is on no loop
    /// keeps its length.
    #[must_use]
    pub const fn with_shortest_loop_delay(self, shortest: ShortestLoopDelay) -> Self {
        Self {
            shortest_loop_delay: shortest,
            ..self
        }
    }

    /// Which way a node takes where it has two.
    #[must_use]
    pub const fn fidelity(&self) -> Fidelity {
        self.fidelity
    }

    /// How many times the rate of the session a node computes at where it creates new frequencies.
    /// One that needs less takes a lower factor.
    #[must_use]
    pub const fn oversampling(&self) -> u32 {
        self.oversampling
    }

    /// The level below which a node may stop and clear its state.
    #[must_use]
    pub const fn rest_level(&self) -> Decibels {
        self.rest_level
    }

    /// The shortest loop delay in a loop. Shorter ones are
    /// [lengthened](Self::with_shortest_loop_delay).
    #[must_use]
    pub const fn shortest_loop_delay(&self) -> ShortestLoopDelay {
        self.shortest_loop_delay
    }
}

/// [`Profile::render`].
impl Default for Profile {
    fn default() -> Self {
        Self::render()
    }
}

/// A value that no profile can have.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum ProfileError {
    /// Oversampling by a factor that is not a power of two.
    Oversampling(u32),
    /// A level for rest above full scale, or not a number.
    RestLevel(f64),
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Oversampling(factor) => {
                write!(f, "oversampling by {factor}, which is not a power of two")
            }
            Self::RestLevel(level) => {
                write!(f, "rest below {level} dB, which is not a level up to 0 dB")
            }
        }
    }
}

impl Error for ProfileError {}
