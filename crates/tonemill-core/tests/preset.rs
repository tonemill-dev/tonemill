//! Presets of a node type that comes with an application.

use tonemill_core::control::Core;
use tonemill_core::data::{Content, Data, DataId, DataStore};
use tonemill_core::graph::{Graph, NodeId, NodeSpec};
use tonemill_core::node::{
    Activity, MakeNode, Node, NodeDescription, NodeError, NodeType, Session, Start, Stretch,
};
use tonemill_core::nodes::sink;
use tonemill_core::parameter::{Description, Descriptions, Key, Values};
use tonemill_core::preset::Preset;
use tonemill_core::registry::Registry;
use tonemill_core::{Sample, SampleRate};

const NAME: &str = "of an application";
const HARMONICS: Key<DataId> = Key::new("harmonics");
const FIFTHS: [f64; 3] = [1.0, 0.0, 0.5];

/// Can only be made with the numbers of its preset.
struct Own;

impl NodeType for Own {
    type Settings = DataId;

    fn name(&self) -> &'static str {
        NAME
    }

    fn text(&self) -> &'static str {
        "Does what a test needs."
    }

    fn settings(&self) -> Result<Descriptions, NodeError> {
        let meaning = "levels".into();
        let content = Content::Numbers { meaning };
        let harmonics = Description::data(HARMONICS, "The levels.", content);
        Ok(Descriptions::settings([harmonics])?)
    }

    fn read(&self, settings: &Values) -> Result<DataId, NodeError> {
        Ok(settings.get(HARMONICS)?)
    }

    fn describe(&self, _: &DataId, _: &Session) -> Result<NodeDescription, NodeError> {
        Ok(NodeDescription::new())
    }

    fn presets(&self) -> Vec<Preset> {
        vec![Preset::new("fifths", "Fifths").with_numbers(HARMONICS, &FIFTHS)]
    }
}

impl<S: Sample> MakeNode<S> for Own {
    fn make(&self, harmonics: &DataId, start: &Start<'_>) -> Result<impl Node<S>, NodeError> {
        assert_eq!(*start.data(*harmonics)?, Data::Numbers(FIFTHS.into()));
        Ok(Silent)
    }
}

struct Silent;

impl<S: Sample> Node<S> for Silent {
    fn compute(&mut self, _: &mut Stretch<'_, S>) {}

    fn end_step(&mut self) -> Activity {
        Activity::Resting
    }
}

#[test]
fn a_registry_lists_presets_from_which_nodes_are_made() {
    let mut types = Registry::<f32>::new();
    types.insert(Own).expect("a new name");
    assert_eq!(types.presets(sink::NAME), Some(Vec::new()));
    assert_eq!(types.presets("unknown"), None);
    let presets = types.presets(NAME).expect("a type that is there");
    let [preset] = &presets[..] else {
        panic!("not one preset: {presets:?}");
    };

    let mut store = DataStore::new();
    for (id, data) in &preset.data {
        store.insert(*id, data.clone()).expect("a free id");
    }
    let spec = NodeSpec::from_preset(NAME, preset);
    let mut graph = Graph::default();
    graph.nodes.insert(NodeId::new(1), spec);
    let session = Session::new(SampleRate::new(48_000).expect("a valid rate"));
    let core = Core::new(session, types).with_data(store);
    core.start(&graph).expect("a graph that is right");
}

/// Else a saved graph would find other numbers under its id once a preset has changed.
#[test]
fn the_id_of_numbers_follows_from_them() {
    let with = |id, numbers: &[f64]| {
        let preset = Preset::new(id, "Fifths").with_numbers(HARMONICS, numbers);
        preset.data[0].0
    };
    assert_eq!(with("one", &FIFTHS), with("another", &FIFTHS));
    assert_ne!(with("one", &FIFTHS), with("one", &[1.0, 0.5, 0.0]));
    assert_ne!(with("one", &FIFTHS), with("one", &FIFTHS[..2]));
}
