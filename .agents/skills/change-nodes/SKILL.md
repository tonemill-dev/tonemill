---
name: change-nodes
description: The steps for a node, a parameter or a preset, and which lists, digests and numbers have to be renewed. Use when adding, changing or repairing one, or when a test of names, presets, digests or reports fails after a change of sound.
---

Read the README of the crate first, `crates/tonemill-nodes/README.md`: what it says under "What needs care here" holds for every node.

## A node

1. The design comes first: `docs/design/06-effects.md` or `docs/design/07-instruments.md`.
2. The documentation at the top of `crates/tonemill-core/src/node.rs` shows a whole node. `crates/tonemill-nodes/src/basic/gain.rs` is the smallest real one, and `crates/tonemill-nodes/src/basic/README.md` says what belongs beside it. If the node follows a level, it also needs `go_on_from`, and a case in `crates/tonemill-nodes/tests/nodes/going_on.rs`. No test notices when that is missing.
3. Add its type to `fill` in `crates/tonemill-nodes/src/lib.rs` and to `every_type` in `crates/tonemill-nodes/tests/nodes/names.rs`. A test fails when one is missing.
4. Add it to `nodes` in `crates/tonemill-nodes/tests/nodes/every_node.rs`, to `without_input` there if it makes sound and hears none, or to `instruments` in `every_instrument.rs` beside it, once more for each setting that takes another way through the code. **No test notices when it is missing there,** and those are the tests for block sizes, rates, layouts, memory and platforms.
5. Give it a file of its own in `crates/tonemill-nodes/tests/nodes` for what it promises, with its neutral values among it, and name that file in `main.rs` there. **Without that line its tests never run, and nothing says so.**
6. An instrument or an effect needs an entry in the preset browser: `examples/preset-browser/README.md`. A test notices when it is missing.
7. An effect, or a node that makes sound without notes, needs a case in `crates/tonemill-nodes/examples/speed.rs`. No test notices when it is missing.
8. Name it in the README of the crate and in the one of the repository.

A page with measurements is work of its own: "Another report" in `docs/reports/README.md`.

## A repair

First a test in the file of the node that fails because of the fault. The design changes only when its promise was wrong. Then renew what the table below names, and say in the pull request what is heard differently.

## A preset

For instruments that have presets, the module `presets` beside the node says at its top how to add one. For effects, do as the others in the file. A node that gets its first ones needs what `crates/tonemill-nodes/src/reverb.rs` has under the feature `presets`, and its type in the checks of level and mix in `crates/tonemill-nodes/tests/nodes/presets.rs`. No test notices when it is missing there.

The id of a preset is in small letters with hyphens, follows from its first name, and stays when the name changes.

The sentence of a preset has to be true of what is heard. If you cannot listen, say so in the pull request. `examples/preset-browser/README.md` says how a sound that was found by ear becomes a preset.

## What a change has to renew

Each of these tests fails by itself and prints what it expects or says what to run. Copy the text only when the change was meant to do that, and say so in the pull request.

| What moved | Where it is kept |
|---|---|
| Names, ranges, defaults or sentences | `crates/tonemill-nodes/tests/nodes/names.txt`. Names and defaults are in files of users, so what is there stays |
| Ids of presets | `crates/tonemill-nodes/tests/nodes/presets.txt`. Lists of favourites and links hold them, so what is there stays |
| The sound, to the last bit | `DIGESTS` in `every_node.rs` and `every_instrument.rs`, and in `crates/tonemill-nodes/tests/tools/every_tool.rs` for the tools |
| Numbers and graphs of a report | "Numbers in the text" in `docs/reports/README.md`. Read the sentences around them again |

A digest that moves although nobody meant to change the sound is a fault, however small the difference. Digests that differ between two platforms are one too.
