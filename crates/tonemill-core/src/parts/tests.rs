use super::{Kept, Output, Reach, Returned, Room};

/// What is gone comes back to nobody. Another one in its place begins with no more memory than it
/// needs itself.
#[test]
fn nobody_looks_back_at_what_is_gone() {
    let mut room = Room::default();
    let [node, gone, value, gone_value] = [(); 4].map(|()| room.take(1).at(0));
    let output = |node| Output { node, place: 1 };
    let of = |node, value| {
        [
            (Kept::Sound(output(node)), 1),
            (Kept::Cv(output(node)), 2),
            (Kept::Notes(output(node)), 3),
            (Kept::Sent(node), 4),
            (Kept::Value(value), 5),
        ]
    };
    let (stays, goes) = (of(node, value), of(gone, gone_value));
    let mut reach = Reach::furthest([stays, goes].concat());
    let all = reach.clone();
    reach.forget(&Returned::default());
    assert_eq!(reach.changes(&all), []);
    reach.forget(&Returned {
        nodes: vec![gone],
        parameters: vec![gone_value],
        ..Returned::default()
    });
    for ((stays, far), (goes, _)) in stays.into_iter().zip(goes) {
        assert_eq!((reach.at(stays), reach.at(goes)), (far, 0));
    }
}
