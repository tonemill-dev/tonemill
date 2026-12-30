//! What the core reports of what happens while it plays. Nothing of it stops playback.

use std::fmt;

use tracing::{debug, info, warn};

use crate::Flicks;
use crate::edit::EditNumber;
use crate::graph::{EdgeId, NodeId};
use crate::parts::Names;

/// Something that an application may want to know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Condition {
    /// Something that was sent came too late, and applied at the first sample that was not computed
    /// yet. A curve is late if the first of its targets has passed.
    #[non_exhaustive]
    Late {
        /// What it was sent to.
        to: Recipient,
        /// How often it happened.
        count: u64,
        /// By how much, at worst.
        by: Flicks,
    },
    /// Something that was sent found no node, parameter or edge that takes it. An edit took that away
    /// after it was sent.
    #[non_exhaustive]
    NotFound {
        /// What it was sent to.
        to: Recipient,
        /// How often it happened.
        count: u64,
    },
    /// An edit has applied, or does so in the control step that comes next.
    #[non_exhaustive]
    EditApplied {
        /// The edit.
        edit: EditNumber,
        /// Since when its graph holds.
        at: Flicks,
    },
    /// What an edit took away is no longer heard, and has been freed.
    #[non_exhaustive]
    EditOver {
        /// The edit.
        edit: EditNumber,
    },
    /// The edits that waited from this one on are withdrawn, and others can be sent.
    #[non_exhaustive]
    EditsWithdrawn {
        /// The first one that was to be withdrawn.
        from: EditNumber,
        /// The last one of them that had applied before, and so remains with those before it.
        applied: Option<EditNumber>,
    },
    /// A node gave more note events than there is room for: in a control step more than an output takes,
    /// or more than are kept for those that hear them later. If the end of a note was among them, all
    /// notes of the output end.
    #[non_exhaustive]
    NotesDropped {
        /// The node.
        node: NodeId,
        /// How many events were dropped.
        count: u64,
    },
    /// A node gave note events for samples outside the stretch in which it did, which is a fault of the
    /// node. Each came at the nearest sample in that stretch.
    #[non_exhaustive]
    NotesMisplaced {
        /// The node.
        node: NodeId,
        /// How many events there were.
        count: u64,
    },
    /// More than 256 changes of the transport were on their way to nodes that hear the music later, which
    /// is more than there is room for. Such nodes did not hear the oldest ones, and heard early what
    /// holds after them.
    #[non_exhaustive]
    TransportSkipped {
        /// How many changes there were.
        count: u64,
    },
    /// An output of a node gives values that are not numbers, or the gain of an edge makes such
    /// values of what it hears. The core puts 0 in the place of each.
    #[non_exhaustive]
    NotANumber {
        /// The node.
        node: NodeId,
        /// Whether it begins or is over. It is over after a second without such a value.
        phase: Phase,
    },
    /// A time or a rate was sent in quarter notes, and the tempo has brought it beyond the range that
    /// it has in seconds or hertz. It is held at the end of that range.
    #[non_exhaustive]
    Held {
        /// The node.
        node: NodeId,
        /// The parameter. The control side knows its
        /// [name and place](crate::control::ControlSide::name_of).
        parameter: ParameterNumber,
        /// Whether it begins or is over. It is over after a second in which it was not held.
        phase: Phase,
    },
    /// A loop holds sound for less than a control step, so its nodes are computed in stretches as short
    /// as that. This changes nothing of the sound, but takes more time.
    #[non_exhaustive]
    LoopInStretches {
        /// The loop delay.
        node: NodeId,
        /// How many samples a stretch has at most.
        samples: u64,
        /// Whether it begins or is over.
        phase: Phase,
    },
    /// A loop lasts longer than its loop delays say. Every time around in it takes as much longer.
    #[non_exhaustive]
    LoopLengthened {
        /// The loop delay that is longer. If several on a loop could be, it is the last one in the order of
        /// their ids.
        node: NodeId,
        /// By how much.
        by: Flicks,
        /// How long it has to last at least, for it to be as long as it says. The `cause` says what.
        shortest: Flicks,
        /// Why.
        cause: Lengthening,
        /// Whether it begins or is over.
        phase: Phase,
    },
    /// The application brought too few samples for a source, which was silent for the rest.
    #[non_exhaustive]
    SourceTooShort {
        /// The source.
        source: NodeId,
        /// How many samples were missing.
        samples: u64,
    },
}

/// Which parameter it is, of all that nodes have had since the core began. Those of two nodes have
/// the same number if they have the same name and the same place.
///
/// It stands for a name because the audio side cannot hand one over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParameterNumber(pub(crate) u32);

/// Why a loop lasts longer than its loop delays say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Lengthening {
    /// The [profile](crate::profile::Profile::with_shortest_loop_delay) of the session allows no loop
    /// delay as short as this one. It has to last for the shortest time itself.
    Profile,
    /// The nodes of the loop have more latency than fits into its loop delays, which have to last for the
    /// shortest time together. What a loop delay holds has to be there for one sample at least, and for a
    /// control step if the loop has a node that needs
    /// [whole ones](crate::node::NodeDescription::needs_whole_steps).
    #[non_exhaustive]
    Latency {
        /// The node with the most latency in the loop. Of several loops through the loop delay, it is the one
        /// that needs the longest time. Of several nodes with as much latency, it is the first one in the
        /// order of their ids.
        slowest: NodeId,
    },
}

/// Which end of a condition that lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    /// It begins.
    Begins,
    /// It is over.
    Ends,
}

/// What something can be sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Recipient {
    /// A node: notes, or values and curves of its parameters.
    Node(NodeId),
    /// The gain of an edge.
    Edge(EdgeId),
    /// The transport.
    Transport,
    /// The graph: an edit.
    Edit(EditNumber),
}

impl From<NodeId> for Recipient {
    fn from(id: NodeId) -> Self {
        Self::Node(id)
    }
}

impl From<EdgeId> for Recipient {
    fn from(id: EdgeId) -> Self {
        Self::Edge(id)
    }
}

impl fmt::Display for Recipient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Node(id) => write!(f, "node {id}"),
            Self::Edge(id) => write!(f, "edge {id}"),
            Self::Transport => f.write_str("the transport"),
            Self::Edit(edit) => write!(f, "edit {edit}"),
        }
    }
}

impl Condition {
    /// The end of something that lasts, if this is its beginning.
    pub(crate) const fn end(mut self) -> Option<Self> {
        match &mut self {
            Self::NotANumber { phase, .. }
            | Self::Held { phase, .. }
            | Self::LoopInStretches { phase, .. }
            | Self::LoopLengthened { phase, .. }
                if matches!(phase, Phase::Begins) =>
            {
                *phase = Phase::Ends;
                Some(self)
            }
            _ => None,
        }
    }
}

/// The conditions for which the application has not asked yet, each once.
#[derive(Debug, Default)]
pub(crate) struct Conditions(Vec<Condition>);

impl Conditions {
    /// Adds a condition to what is there of its kind. The names are for the log.
    pub(crate) fn add(&mut self, condition: Condition, names: &Names) {
        use Condition::{
            EditApplied, EditOver, Late, NotFound, NotesDropped, NotesMisplaced, SourceTooShort,
            TransportSkipped,
        };

        // The end of what lasts was not told yet, and it goes on.
        if let Some(end) = condition.end() {
            if let Some(place) = self.0.iter().position(|known| *known == end) {
                self.0.remove(place);
                return;
            }
        }
        // Each edit is told once. There can be many until the application asks.
        let is_of_edit = matches!(condition, EditApplied { .. } | EditOver { .. });
        let mut known = self.0.iter_mut();
        let counted = !is_of_edit
            && known.any(|known| match (known, condition) {
                (
                    Late { to, count, by },
                    Late {
                        to: other,
                        count: more,
                        by: later,
                    },
                ) if *to == other => {
                    *count += more;
                    *by = later.max(*by);
                    true
                }
                (
                    NotFound { to, count },
                    NotFound {
                        to: other,
                        count: more,
                    },
                ) if *to == other => {
                    *count += more;
                    true
                }
                (
                    NotesDropped { node, count },
                    NotesDropped {
                        node: other,
                        count: more,
                    },
                ) if *node == other => {
                    *count += more;
                    true
                }
                (
                    NotesMisplaced { node, count },
                    NotesMisplaced {
                        node: other,
                        count: more,
                    },
                ) if *node == other => {
                    *count += more;
                    true
                }
                (TransportSkipped { count }, TransportSkipped { count: more }) => {
                    *count += more;
                    true
                }
                (
                    SourceTooShort { source, samples },
                    SourceTooShort {
                        source: other,
                        samples: more,
                    },
                ) if *source == other => {
                    *samples += more;
                    true
                }
                _ => false,
            });
        if counted {
            debug!(?condition, "again");
        } else {
            log(condition, names);
            self.0.push(condition);
        }
    }

    pub(crate) fn take(&mut self) -> Vec<Condition> {
        std::mem::take(&mut self.0)
    }
}

fn log(condition: Condition, names: &Names) {
    match condition {
        Condition::Late { to, by, .. } => {
            warn!(%to, late_flicks = by.get(), "something came too late");
        }
        Condition::NotFound { to, count } => {
            warn!(%to, count, "something found nobody");
        }
        Condition::EditApplied { edit, at } => {
            debug!(%edit, at_flicks = at.get(), "an edit has applied");
        }
        Condition::EditOver { edit } => debug!(%edit, "the fades of an edit are over"),
        Condition::EditsWithdrawn { from, applied } => {
            let applied = applied.map(EditNumber::get);
            info!(%from, applied, "edits are withdrawn");
        }
        Condition::NotesDropped { node, count } => {
            warn!(%node, count, "note events were dropped");
        }
        Condition::NotesMisplaced { node, count } => {
            warn!(%node, count, "a node gave note events for other samples than its own");
        }
        Condition::TransportSkipped { count } => {
            warn!(count, "too many changes of the transport for the latency");
        }
        Condition::NotANumber { node, phase } => {
            warn!(%node, ?phase, "an output gives values that are not numbers");
        }
        Condition::Held {
            node,
            parameter,
            phase,
        } => {
            let (name, place) = names.name_of(parameter).unzip();
            warn!(%node, name, place, ?phase, "the tempo brings a time or a rate beyond its range");
        }
        Condition::LoopInStretches {
            node,
            samples,
            phase,
        } => info!(%node, samples, ?phase, "a loop runs in stretches shorter than a control step"),
        Condition::LoopLengthened {
            node,
            by,
            shortest,
            cause,
            phase,
        } => {
            let (by_flicks, shortest_flicks) = (by.get(), shortest.get());
            warn!(%node, by_flicks, shortest_flicks, ?cause, ?phase, "a loop lasts longer than it says");
        }
        Condition::SourceTooShort { source, samples } => {
            warn!(node = %source, samples, "a source got too few samples");
        }
    }
}
