//! What data promises: sounds are whole, and nothing is freed while somebody uses it.

use tonemill_core::control::Core;
use tonemill_core::data::{Data, DataId, DataStore, Samples, Sound, SoundError};
use tonemill_core::node::Session;
use tonemill_core::registry::Registry;
use tonemill_core::{Layout, SampleRate};

fn sound(samples: Samples) -> Result<Sound, SoundError> {
    Sound::new(SampleRate::new(48_000).expect("a valid rate"), samples)
}

#[test]
fn a_sound_is_whole() {
    let stereo = Samples::Double(vec![[0.0, 0.5].into(), [0.5, 0.0].into()]);
    let valid = sound(stereo.clone()).expect("a valid sound");
    assert_eq!((valid.rate().hz(), valid.samples()), (48_000, &stereo));

    assert_eq!(sound(Samples::Single(vec![])), Err(SoundError::NoChannel));
    assert_eq!(
        sound(Samples::Single(vec![[0.0; 2].into(), [0.0; 3].into()])),
        Err(SoundError::Length { channel: 1 })
    );
    let broken = SoundError::NotFinite {
        channel: 1,
        sample: 2,
    };
    let single = Samples::Single(vec![[0.0; 3].into(), [0.0, 0.0, f32::NAN].into()]);
    assert_eq!(sound(single), Err(broken));
    let double = Samples::Double(vec![[0.0; 3].into(), [0.0, 0.0, f64::INFINITY].into()]);
    assert_eq!(sound(double), Err(broken));
}

#[test]
fn debug_says_what_data_is_and_writes_out_no_sample() {
    let single = Samples::Single(vec![[0.625; 3].into(), [0.625; 3].into()]);
    let single = Data::Sound(sound(single).expect("a valid sound"));
    let double = Samples::Double(vec![[0.625; 5].into()]);
    let double = Data::Sound(sound(double).expect("a valid sound"));
    let mut data = DataStore::new();
    let all = [single, double, Data::Numbers([0.625; 7].into())];
    for (id, one) in (1..).zip(all) {
        data.insert(DataId::new(id), one).expect("a free id");
    }
    let session = Session::new(
        SampleRate::new(48_000).expect("a valid rate"),
        Layout::mono(),
    );
    let core = Core::<f32>::new(session, Registry::new()).with_data(data);
    let text = format!("{core:?}");
    for expected in ["f32, 2 channels of 3", "f64, 1 channels of 5", "Numbers(7)"] {
        assert!(text.contains(expected), "{expected}: {text}");
    }
    assert!(!text.contains("0.625"), "{text}");
}

#[test]
fn data_stays_until_nobody_uses_it() {
    let (first, second) = (DataId::new(1), DataId::new(2));
    let mut store = DataStore::new();
    let of_application = store
        .insert(first, Data::Numbers([1.0].into()))
        .expect("a free id");
    let kept = store
        .insert(second, Data::Numbers([2.0].into()))
        .expect("a free id");
    let of_node = store.get(first).expect("data that is there");
    assert!(std::ptr::eq(
        &raw const *of_node,
        &raw const *of_application
    ));

    drop(of_application);
    assert_eq!(store.free_unused(), 0);
    assert_eq!(*of_node, Data::Numbers([1.0].into()));

    // Other data comes back, to be handed over under another id.
    let refused = store.insert(first, Data::Numbers([3.0].into()));
    let refused = refused.expect_err("an id in use");
    assert_eq!(refused.id, first);
    assert_eq!(refused.data, Data::Numbers([3.0].into()));

    // A node is dropped on the audio side, which frees nothing. The control side does it later.
    let counted = allocation_counter::measure(|| drop(of_node));
    assert_eq!(counted.count_current, 0);
    assert!(store.get(first).is_some());
    assert_eq!(store.free_unused(), 1);
    assert!(store.get(first).is_none());
    assert!(store.insert(first, refused.data).is_ok());
    assert_eq!(kept.id(), second);
    assert!(store.get(second).is_some());
}

#[test]
fn errors_say_where_and_never_write_out_the_data() {
    let not_finite = SoundError::NotFinite {
        channel: 41,
        sample: 1234,
    };
    let message = not_finite.to_string();
    assert!(
        message.contains("channel 41") && message.contains("sample 1234"),
        "{message}"
    );
    let message = SoundError::Length { channel: 41 }.to_string();
    assert!(message.contains("channel 41"), "{message}");

    let mut store = DataStore::new();
    let numbers = Data::Numbers([0.125; 2].into());
    let _handle = store.insert(DataId::new(7), numbers.clone());
    let refused = store.insert(DataId::new(7), numbers);
    let refused = refused.expect_err("an id in use");
    assert!(refused.to_string().contains('7'), "{refused}");
    let shown = format!("{refused:?}");
    assert!(shown.contains('7') && !shown.contains("0.125"), "{shown}");
}
