//! The node types that a graph may name.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::error::Error;
use std::fmt;
use std::sync::Arc;

use crate::Sample;
use crate::node::{
    AnyNode, EndLayouts, MakeNode, NodeDescription, NodeError, NodeType, Session, Start,
};
use crate::nodes::{CvLoopDelay, LoopDelay, Sink, Source};
use crate::parameter::{Descriptions, Values, ValuesError, is_blank};
use crate::preset::Preset;

/// The node types that a graph may name, for one sample type.
///
/// [`Source`], [`Sink`], [`LoopDelay`] and [`CvLoopDelay`] are always among them. A copy shares the
/// types.
#[derive(Clone)]
pub struct Registry<S>(BTreeMap<&'static str, Registered<S>>);

#[derive(Clone)]
struct Registered<S> {
    settings: Descriptions,
    node_type: Arc<dyn AnyType<S>>,
}

impl<S: Sample> Registry<S> {
    /// A registry with the types that only the core can offer.
    #[must_use]
    #[expect(clippy::missing_panics_doc, reason = "the names of these types differ")]
    pub fn new() -> Self {
        let mut types = Self(BTreeMap::new());
        let source = Own {
            node_type: Source,
            make: |_| Make::Source,
        };
        let sink = Own {
            node_type: Sink,
            make: |_| Make::Sink,
        };
        let loop_delay = Own {
            node_type: LoopDelay,
            make: |length| Make::LoopDelay { length: *length },
        };
        let cv_loop_delay = Own {
            node_type: CvLoopDelay,
            make: |(length, _)| Make::LoopDelay { length: *length },
        };
        types
            .insert_any(Source.name(), Arc::new(source))
            .and_then(|()| types.insert_any(Sink.name(), Arc::new(sink)))
            .and_then(|()| types.insert_any(LoopDelay.name(), Arc::new(loop_delay)))
            .and_then(|()| types.insert_any(CvLoopDelay.name(), Arc::new(cv_loop_delay)))
            .expect("the core describes its own types, and each has a name of its own");
        types
    }

    /// Adds a node type.
    ///
    /// # Errors
    ///
    /// If there is one with its name, if it has no [text](NodeType::text), or if the description of
    /// its settings makes no sense.
    pub fn insert(&mut self, node_type: impl MakeNode<S>) -> Result<(), RegistryError> {
        self.insert_any(node_type.name(), Arc::new(node_type))
    }

    fn insert_any(
        &mut self,
        name: &'static str,
        node_type: Arc<dyn AnyType<S>>,
    ) -> Result<(), RegistryError> {
        let Entry::Vacant(entry) = self.0.entry(name) else {
            return Err(RegistryError::Name(name));
        };
        if is_blank(node_type.text()) {
            return Err(RegistryError::Text(name));
        }
        let settings = node_type.settings();
        let settings = settings.map_err(|error| RegistryError::Type(name, error))?;
        entry.insert(Registered {
            settings,
            node_type,
        });
        Ok(())
    }

    /// The names of all types.
    pub fn names(&self) -> impl Iterator<Item = &'static str> {
        self.0.keys().copied()
    }

    /// The [sentence](NodeType::text) that says what nodes of a type do. `None` if there is no such
    /// type.
    #[must_use]
    pub fn text(&self, type_name: &str) -> Option<&'static str> {
        Some(self.0.get(type_name)?.node_type.text())
    }

    /// The settings of a type. `None` if there is no such type.
    #[must_use]
    pub fn settings(&self, type_name: &str) -> Option<&Descriptions> {
        Some(&self.0.get(type_name)?.settings)
    }

    /// The [presets](NodeType::presets) of a type, in the order in which it lists them. `None` if
    /// there is no such type.
    #[must_use]
    pub fn presets(&self, type_name: &str) -> Option<Vec<Preset>> {
        Some(self.0.get(type_name)?.node_type.presets())
    }

    /// What a node of a type has with these settings, for programs that do not know the type.
    ///
    /// # Errors
    ///
    /// If there can be no such node.
    pub fn describe(
        &self,
        type_name: &str,
        settings: &Values,
        session: &Session,
    ) -> Result<NodeDescription, TypeError> {
        Ok(self.read(type_name, settings, session)?.description)
    }

    /// Reads the settings of a node, after which it only has to be made.
    pub(crate) fn read(
        &self,
        type_name: &str,
        settings: &Values,
        session: &Session,
    ) -> Result<Ready<S>, TypeError> {
        let registered = self.0.get(type_name);
        let registered = registered.ok_or_else(|| TypeError::Unknown(type_name.to_owned()))?;
        let settings = registered.settings.complete(settings);
        let settings = settings.map_err(TypeError::Settings)?;
        let ready = Arc::clone(&registered.node_type).read(&settings, session);
        let ready = ready.map_err(TypeError::Node)?;
        ready.description.check::<S>().map_err(TypeError::Node)?;
        Ok(ready)
    }
}

impl<S: Sample> Default for Registry<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> fmt::Debug for Registry<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.0.keys()).finish()
    }
}

/// Everything about a node but the node.
pub(crate) struct Ready<S> {
    pub(crate) description: NodeDescription,
    pub(crate) make: Make<S>,
}

/// How a node comes into being.
pub(crate) enum Make<S> {
    /// The core fills its output with what the application brings.
    Source,
    /// The core gives its input to the application.
    Sink,
    /// The core stores what reaches it, and gives that later.
    LoopDelay {
        /// By how many samples.
        length: u32,
    },
    /// By its author.
    Node(Box<dyn Author<S>>),
}

/// A node type with settings that it has read.
pub(crate) trait Author<S> {
    fn check_layouts(&self, layouts: EndLayouts<'_>) -> Result<(), NodeError>;
    fn make(&self, start: &Start<'_>) -> Result<Box<dyn AnyNode<S>>, NodeError>;
}

struct Settled<T: NodeType> {
    node_type: Arc<T>,
    settings: T::Settings,
}

impl<S: Sample, T: MakeNode<S>> Author<S> for Settled<T> {
    fn check_layouts(&self, layouts: EndLayouts<'_>) -> Result<(), NodeError> {
        self.node_type.check_layouts(&self.settings, layouts)
    }

    fn make(&self, start: &Start<'_>) -> Result<Box<dyn AnyNode<S>>, NodeError> {
        Ok(Box::new(self.node_type.make(&self.settings, start)?))
    }
}

/// A node type whose settings the core does not know.
trait AnyType<S>: Send + Sync {
    fn text(&self) -> &'static str;
    fn settings(&self) -> Result<Descriptions, NodeError>;
    fn presets(&self) -> Vec<Preset>;
    fn read(self: Arc<Self>, settings: &Values, session: &Session) -> Result<Ready<S>, NodeError>;
}

impl<S: Sample, T: MakeNode<S>> AnyType<S> for T {
    fn text(&self) -> &'static str {
        NodeType::text(self)
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        NodeType::settings(self)
    }

    fn presets(&self) -> Vec<Preset> {
        NodeType::presets(self)
    }

    fn read(self: Arc<Self>, settings: &Values, session: &Session) -> Result<Ready<S>, NodeError> {
        let settings = NodeType::read(&*self, settings)?;
        let description = self.describe(&settings, session)?;
        let author = Settled {
            node_type: self,
            settings,
        };
        Ok(Ready {
            description,
            make: Make::Node(Box::new(author)),
        })
    }
}

/// A type whose nodes the audio side runs itself.
struct Own<T: NodeType, S> {
    node_type: T,
    make: fn(&T::Settings) -> Make<S>,
}

impl<S: Sample, T: NodeType> AnyType<S> for Own<T, S> {
    fn text(&self) -> &'static str {
        self.node_type.text()
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        self.node_type.settings()
    }

    fn presets(&self) -> Vec<Preset> {
        self.node_type.presets()
    }

    fn read(self: Arc<Self>, settings: &Values, session: &Session) -> Result<Ready<S>, NodeError> {
        let settings = self.node_type.read(settings)?;
        Ok(Ready {
            description: self.node_type.describe(&settings, session)?,
            make: (self.make)(&settings),
        })
    }
}

/// Why a type was not taken.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum RegistryError {
    /// There is a type with this name.
    Name(&'static str),
    /// The type with this name has no text for people.
    Text(&'static str),
    /// The type with this name describes its settings wrongly.
    Type(&'static str, NodeError),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(name) => write!(f, "there is a node type \"{name}\" already"),
            Self::Text(name) => {
                write!(f, "node type \"{name}\" has no text that says what it does")
            }
            Self::Type(name, _) => write!(f, "node type \"{name}\" is not possible"),
        }
    }
}

impl Error for RegistryError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Name(_) | Self::Text(_) => None,
            Self::Type(_, error) => Some(error),
        }
    }
}

/// Why there can be no node of a type with some settings.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum TypeError {
    /// There is no type with this name.
    Unknown(String),
    /// These settings do not fit the type.
    Settings(ValuesError),
    /// The type refuses them.
    Node(NodeError),
}

impl fmt::Display for TypeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(name) => write!(f, "there is no node type \"{name}\""),
            Self::Settings(_) => f.write_str("settings do not fit"),
            Self::Node(error) => error.fmt(f),
        }
    }
}

impl Error for TypeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Unknown(_) => None,
            Self::Settings(error) => Some(error),
            // Its text is that of the cause.
            Self::Node(error) => error.source(),
        }
    }
}
