use super::*;

/// The numbers of the first edits.
fn edits() -> [EditNumber; 5] {
    let mut edit = EditNumber::FIRST;
    std::array::from_fn(|_| {
        let next = edit.next();
        std::mem::replace(&mut edit, next)
    })
}

fn emptied(slot: Slot) -> Emptied {
    Emptied {
        nodes: vec![slot],
        values: Vec::new(),
    }
}

#[test]
fn a_place_is_free_once_all_edits_are_over_that_can_name_it() {
    let edits = edits();
    let mut rooms = Rooms::default();
    let [one, other] = [rooms.nodes.take_one(), rooms.nodes.take_one()];
    rooms.give(emptied(one), edits[2]);
    rooms.give(emptied(other), edits[3]);
    // The third edit still fades.
    rooms.free(edits[2]);
    let next = rooms.nodes.take_one();
    assert!(![one, other].contains(&next), "{next:?}");
    rooms.free(edits[3]);
    assert_eq!(rooms.nodes.take_one(), one);
    rooms.free(edits[4]);
    assert_eq!(rooms.nodes.take_one(), other);
}
