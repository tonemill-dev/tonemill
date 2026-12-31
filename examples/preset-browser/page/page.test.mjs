/// What the page does without a browser: the program behind it, and the picture of the sound.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { start } from "../../../docs/reports/page/wasi.ts";
import { Changes } from "./changes.ts";
import { told } from "./compare.ts";
import { about, apart, partName, shownName } from "./midi.ts";
import { midiFile, named, song } from "./midi-files.mjs";
import { Queue, bounded } from "./queue.ts";
import { marks, placed } from "./moves.ts";
import { clock } from "./place.ts";
import { Loud } from "./loud.ts";
import { Height, Memory, Scope, drawn } from "./scope.ts";
import { linkTo, textOf } from "./share.ts";

const RATE = 48_000;

async function begin() {
  const bytes = readFileSync(new URL("../program/bin/preset-browser.wasm", import.meta.url));
  const program = await start(await WebAssembly.compile(bytes), [String(RATE)]);
  const turn = Number(new TextDecoder().decode(program.printed));
  return (command, file = []) =>
    program.call(turn, Uint8Array.from([...new TextEncoder().encode(command), ...file]));
}

const json = (bytes) => JSON.parse(new TextDecoder().decode(bytes));

test("the program answers commands, and goes on after a wrong one", async () => {
  const ask = await begin();
  const { instruments } = json(ask("catalog"));
  assert(instruments.length >= 3 && instruments[0].presets.length >= 39);
  const [preset] = instruments[0].presets;
  assert.equal(json(ask(`select ${instruments[0].name}\n${preset.id}`)).instrument.preset, preset.id);
  for (const wrong of ["", "dance", "select theremin", "set cutoff = 300", "set instrument cutoff", "set instrument cutoff = high", "reset cutoff", "effect theremin", "effect reverb\ngone", "set effect mix = 1", "reset effect mix", "with", "equal 1", "melody Ode", "tempo 9", "transpose 37", "transpose 1.5", "seek", "seek -1", "seek NaN", "seek 1e9", "compute x", "load\n{}"]) {
    assert(json(ask(wrong)).error, wrong);
  }
  ask("play");
  let loudest = 0;
  for (let piece = 0; piece < 50; piece += 1) {
    const printed = ask("compute 512");
    const end = printed.indexOf(0x0a);
    assert.equal(json(printed.subarray(0, end)).error, undefined);
    const sound = new Float32Array(printed.slice(end + 1).buffer);
    assert.equal(sound.length, 1024);
    loudest = sound.reduce((most, sample) => Math.max(most, Math.abs(sample)), loudest);
  }
  assert(loudest > 0.05 && loudest <= 1);
});

test("the program reads a file, chooses its parts, and goes back to a melody", async () => {
  const ask = await begin();
  const { instruments, speeds, mostBytes } = json(ask("catalog"));
  assert(speeds[0] < 100 && speeds[1] > 100 && mostBytes >= 1e6);
  assert.deepEqual(json(ask("look\n", song())), {});
  const opened = json(ask("file\n", song()));
  assert.equal(opened.melody, null);
  assert(Math.abs(opened.length - (8 + 16 / 1.5)) < 0.001);
  assert.deepEqual(opened.file.uses, [true, true, false, true]);
  assert.deepEqual(opened.file.parts.map(({ name, channel, isChosen }) => [name, channel, isChosen]),
    [["Bass", 1, true], ["Chords", 2, true], ["Drums", 10, false]]);
  assert.equal(json(ask("speed 200")).length, opened.length / 2);
  assert.deepEqual(json(ask("parts 1")).file.parts.map(({ isChosen }) => isChosen), [false, true, false]);
  assert.equal(json(ask("parts ")).reach.all, 0);
  const kit = instruments.find(({ isKit }) => isKit).name;
  assert.deepEqual(json(ask(`select ${kit}\n`)).file.parts.map(({ isChosen }) => isChosen), [false, false, true]);
  for (const wrong of ["parts 3", "parts -1", "parts x", "speed 5", "file", "look\nMThd", "file\n<b>"]) {
    assert(json(ask(wrong)).error, wrong);
  }
  assert(json(ask("look\n", midiFile([[named("Nothing")]]))).error.includes("no notes"));
  assert(json(ask("look\n", midiFile([[[0, 0x90, 60, 1]]], 2))).error.includes("format 2"));
  // The file stays through all of that, until there is a melody.
  assert.equal(json(ask(`select ${instruments[0].name}\n`)).file.parts.length, 3);
  const { file, melody } = json(ask(`melody ${instruments[0].melodies[0].name}`));
  assert.deepEqual([file, melody], [null, instruments[0].melodies[0].name]);
});

test("the program plays what takes no notes, and keeps the file for the others", async () => {
  const ask = await begin();
  const { instruments } = json(ask("catalog"));
  const [alone] = instruments.filter(({ takesNotes }) => !takesNotes);
  const heading = () => {
    const printed = ask("compute 4800");
    return json(printed.subarray(0, printed.indexOf(0x0a)));
  };
  ask("file\n", song());
  const { melody, file, length, place } = json(ask(`select ${alone.name}\n`));
  assert.deepEqual([melody, length, place], [alone.melodies[0].name, 0, 0]);
  assert.equal(file.parts.length, 3);
  assert(heading().isSilent);
  ask("play");
  heading();
  assert.deepEqual([heading().isSilent, heading().place], [false, null]);
  ask("stop");
  for (let piece = 0; piece < 3; piece += 1) heading();
  assert(heading().isSilent);
  const back = json(ask(`select ${instruments[0].name}\n`));
  assert.equal(back.melody, null);
  assert.deepEqual(back.file.parts, file.parts);
  assert(back.length > 0);
});

test("the program puts an effect behind the instrument, and compares both", async () => {
  const ask = await begin();
  const { effects } = json(ask("catalog"));
  assert(effects.length >= 7 && effects.every(({ text }) => text !== ""));
  const reverb = effects.find(({ name }) => name === "reverb");
  const { effect, isWith } = json(ask(`effect reverb\n${reverb.presets[2].id}`));
  assert.deepEqual([effect.name, effect.preset, isWith], ["reverb", reverb.presets[2].id, true]);
  assert.equal(effect.controls.length, effect.values.length);
  assert(effect.controls.every(({ heading }) => heading !== ""));
  const { effect: changed, instrument } = json(ask("set effect decay = 7"));
  const at = effect.controls.findIndex(({ name }) => name === "decay");
  assert.deepEqual(changed.values[at], [[[7, "seconds"], effect.values[at][0][1]]]);
  assert(instrument.values.flat().every(([present, preset]) => String(present) === String(preset)));
  ask("play");
  const louder = () => {
    const printed = ask("compute 9600");
    return json(printed.subarray(0, printed.indexOf(0x0a))).louder;
  };
  assert.equal(louder(), null);
  for (let piece = 0; piece < 20; piece += 1) louder();
  assert(louder() > 0);
  const { isWith: isHeard, louder: last } = json(ask("with off"));
  assert(!isHeard && last > 0);
  assert.equal(json(ask("effect limiter\n")).louder, null);
  assert.equal(json(ask("equal on")).isEqual, true);
  assert.equal(json(ask("effect")).effect, null);
  assert.equal(louder(), null);
});

test("the page says what an effect does to the loudness", () => {
  assert.equal(told(null, false, false), "Play it to see how loud it is.");
  assert.equal(told(null, false, true), "Listening to how loud it is.");
  assert.equal(told(3.21, false, true), "With the effect: 3.2 dB louder.");
  assert.equal(told(-0.04, true, true), "As loud with the effect as without it.");
  assert.equal(told(-2, true, true), "With the effect: 2.0 dB quieter. This is evened out.");
  assert.equal(told(40, true, true), "With the effect: 40.0 dB louder.");
  assert.equal(told(-40, true, true), "With the effect, almost nothing is left.");
});

test("the page says what a file has, and what is played of it", () => {
  assert.equal(shownName("Moon.river.MID"), "Moon.river");
  assert.equal(shownName(".mid"), ".mid");
  assert.deepEqual(apart(["Song", "Moon", "Song", "Song (2)", "Song"]), ["Song", "Moon", "Song (2)", "Song (2) (2)", "Song (3)"]);
  const part = (name, track, channel, isDrums, isChosen) => ({ name, track, channel, isDrums, notes: 9, isChosen });
  const [piano, drums] = [part("Piano", 2, 1, false, true), part("", 3, 10, true, false)];
  const both = [part("Band", 1, 1, false, true), part("Band", 1, 2, false, true)];
  assert.equal(partName(piano, [piano, drums]), "Piano, 9 notes");
  assert.equal(partName(drums, [piano, drums]), "Track 3, drums, 9 notes");
  assert.equal(partName(both[1], both), "Band, channel 2, 9 notes");
  const say = (parts, isKit = false, isDamaged = false) => about({ isDamaged, uses: [], parts }, isKit);
  assert.equal(say([piano]), "Your file, with 9 notes.");
  assert.equal(say([piano, drums], false, true),
    "This file is damaged or cut off, and plays as far as it can be read. It has 9 notes in 1 of 2 parts.");
  assert.match(say([{ ...piano, isChosen: false }], true), /no part for drums/);
  assert.match(say([drums]), /only a part for drums/);
  assert.match(say([{ ...piano, isChosen: false }, drums]), /No part .* is chosen/);
});

test("changes run in the order in which they were asked for, and only the last of each", async () => {
  const ran = [];
  const lasts = [];
  const changes = new Changes(async (command) => {
    ran.push(command);
    await undefined;
    lasts.push(changes.isLast);
    if (command === "preset 3") changes.add("melody", "melody");
  });
  const all = changes.add("sound", "preset 1");
  for (const [about, command] of [["sound", "preset 2"], ["cutoff", "cutoff 1"], ["cutoff", "cutoff 2"], ["sound", "preset 3"]]) {
    changes.add(about, command);
  }
  await all;
  assert.deepEqual(ran, ["preset 1", "cutoff 2", "preset 3", "melody"]);
  assert.deepEqual(lasts, [false, false, true, true]);
});

/// Notes that the melody holds without moving them.
const still = (...frequencies) => frequencies.map((frequency) => [frequency, 0, 0, 0.5]);

/// A second of a sound with these notes, and pictures from its second half at uneven times.
function seen(sound, held) {
  const memory = new Memory(2 * RATE);
  const scope = new Scope(memory, RATE);
  memory.add({ frame: 0, mono: Float32Array.from({ length: RATE }, (_, frame) => sound(frame / RATE)) });
  scope.add([{ frame: 0, held: still(...held), pedal: 0, isStrike: true }]);
  const pictures = [];
  for (let heard = RATE / 4; heard < RATE; heard += 797.3) {
    const view = scope.view(heard, "cycles");
    if (heard > RATE / 2) pictures.push(drawn(memory, view, 600));
  }
  return pictures;
}

/// The largest difference between a picture and the first one, as a share of the highest sample.
function change(pictures) {
  const [first] = pictures;
  const peak = Math.max(...first.map(Math.abs));
  return Math.max(...pictures.flatMap((one) => [...one.map((value, at) => Math.abs(value - first[at]))])) / peak;
}

const sine = (frequency) => (time) => Math.sin(2 * Math.PI * frequency * time);
const saw = (frequency) => (time) => [1, 2, 3, 4, 5, 6, 7, 8].reduce((sum, n) => sum + sine(n * frequency)(time) / n, 0);
/// Where the first cycle begins, as a share of the width.
function zero(picture) {
  const at = picture.findIndex((value, at) => at > 100 && value <= 0 && picture[at + 1] > 0);
  assert(at > 0, "there is no cycle");
  return (at / 599) % (1 / 3);
}

test("a steady note stands still", () => {
  assert(change(seen(saw(110.3), [110.3])) < 0.01);
  // An oscillator an octave below makes every other cycle different.
  assert(change(seen((time) => saw(220.7)(time) + 0.5 * saw(110.35)(time + 0.001), [220.7])) < 0.01);
  // Of these three notes, the instrument plays only the last one.
  assert(change(seen(saw(392), [220, 261.6, 392])) < 0.01);
  // Without a fundamental, the picture goes by the cycles of the note alone.
  assert(change(seen((time) => sine(660)(time) + sine(880)(time), [220])) < 0.01);
});

test("the picture follows a sound that is out of tune, and the lowest note of a chord", () => {
  const near = (one, other) => Math.min(Math.abs(one - other), 1 / 3 - Math.abs(one - other));
  const vibrato = (time) => sine(1)(110 * time + 0.03 * Math.sin(2 * Math.PI * 5 * time));
  for (const picture of seen(vibrato, [110])) assert(near(zero(picture), 0) < 0.01);
  for (const picture of seen(sine(111), [110])) assert(near(zero(picture), 0) < 0.01);
  // The others move, and the lowest one, picked out of the picture, does not.
  const chord = (time) => saw(130.8)(time) + saw(164.8)(time) + saw(196)(time);
  const phases = seen(chord, [130.8, 164.8, 196]).map((picture) => {
    assert(Math.max(...picture) > 1);
    const [x, y] = picture.reduce(([x, y], value, at) =>
      [x + value * Math.cos((6 * Math.PI * at) / 599), y + value * Math.sin((6 * Math.PI * at) / 599)], [0, 0]);
    return Math.atan2(y, x);
  });
  assert(Math.max(...phases) - Math.min(...phases) < 1.6);
});

test("a stroke stays where it begins", () => {
  const memory = new Memory(RATE);
  const scope = new Scope(memory, RATE);
  assert.equal(scope.view(100, "strikes"), undefined);
  scope.add([{ frame: 1000, held: still(50), pedal: 0, isStrike: true }, { frame: 5000, held: [], pedal: 0, isStrike: false }]);
  for (const heard of [1000, 3000, 9000]) assert.equal(scope.view(heard, "strikes").start, 1000);
});

test("a sound without notes is shown one stretch of time after the other", () => {
  const scope = new Scope(new Memory(RATE), RATE);
  // What was held before it says nothing about it.
  scope.add([{ frame: 0, held: still(50), pedal: 0, isStrike: true }, { frame: 900, held: [], pedal: 0, isStrike: false }]);
  const starts = [4800, 7199, 7200, 9599, 9600].map((heard) => scope.view(heard, "time").start);
  assert.deepEqual(starts, [2400, 2400, 4800, 4800, 7200]);
  assert.equal(scope.view(9600, "time").length, 2400);
});

test("a sound is said to be loud for long enough to be read, and not for one crest", () => {
  const loud = new Loud(RATE);
  const said = (from, to) => {
    const all = [];
    for (let heard = from; heard < to; heard += 800) all.push(loud.isSaid(heard));
    return all;
  };
  // Crests far from each other, and one of four pieces.
  for (const frame of [10_000, 100_000, 150_000, 200_000, 250_000, 250_512, 251_024, 251_536]) loud.add(frame);
  assert(!said(0, 300_000).includes(true));
  for (const frame of [400_000, 405_000, 410_000, 415_000, 420_000]) loud.add(frame);
  // It can be told long before it is heard.
  assert.deepEqual([loud.isSaid(419_999), loud.isSaid(420_000), loud.isSaid(515_999), loud.isSaid(516_000)], [false, true, true, false]);
});

test("a night in a hidden tab does not stop the page", () => {
  const scope = new Scope(new Memory(RATE), RATE);
  for (let index = 0; index < 300_000; index += 1) scope.add([{ frame: 100 * index, held: still(50), pedal: 0, isStrike: true }]);
  const start = performance.now();
  assert.equal(scope.view(2e7 + 50, "strikes").start, 2e7);
  assert.equal(scope.view(1e9, "strikes").start, 29_999_900);
  // It takes some milliseconds, and one after the other would take many seconds.
  assert(performance.now() - start < 2000);
});

test("the indicators show what the melody does when it is heard", () => {
  const scope = new Scope(new Memory(RATE), RATE);
  const held = [[440, 2, 0.5, 0.75], [220, 0, 0, 0.5]];
  scope.add([{ frame: 1000, held, pedal: 0.5, isStrike: true }, { frame: 5000, held: [], pedal: 0, isStrike: false }]);
  const shown = (heard, uses) => {
    scope.view(heard, "cycles");
    return marks(scope.moves, uses);
  };
  const all = [true, true, true, true];
  assert.deepEqual(shown(999, all), [[], [], [], [0]]);
  // Each note has its own mark.
  assert.deepEqual(shown(1000, all), [[placed(2), 0.5], [0.5, 0], [0.75, 0.5], [0.5]]);
  assert.deepEqual(shown(1000, [true, false, false, false]), [[placed(2), 0.5], [], [], []]);
  assert.deepEqual(shown(5000, all), [[], [], [], [0]]);
  const bends = [-24, -12, -2, 0, 2, 12, 24].map(placed);
  assert.deepEqual([bends[0], bends[1], bends[3], bends[5], bends[6]], [0, 0, 0.5, 1, 1]);
  assert(bends[2] > 0.2 && bends[2] < 0.4 && Math.abs(bends[2] + bends[4] - 1) < 1e-9);
});

test("a time is short, and has hours only when it needs them", () => {
  assert.deepEqual([0, 9.99, 59.9999999, 61, 3599, 3600, 45_296].map(clock),
    ["0:00", "0:09", "1:00", "1:01", "59:59", "1:00:00", "12:34:56"]);
});

test("the height does not jump about", () => {
  const height = new Height();
  const seen = Array.from({ length: 600 }, (_, frame) => height.fit(0.2 + 0.1 * Math.sin(frame / 7), frame / 60));
  assert.equal(new Set(seen.slice(60)).size, 1);
  // It follows a loud sound at once, and a soft one after a while, in one step.
  assert(height.fit(0.9, 11) >= 0.9);
  assert.equal(height.fit(0.05, 11.1), 1);
  assert.equal(height.fit(0.05, 14), 1 / 16);
  assert.equal(height.fit(0, 18), 1 / 16);
});

test("whatever the engine computes stays within full scale", () => {
  const { NaN: none, POSITIVE_INFINITY: most, NEGATIVE_INFINITY: least } = Number;
  assert.deepEqual([...bounded(Float32Array.of(0.5, -0.25, 4.8, -3, none, most, least))], [0.5, -0.25, 1, -1, 0, 1, -1]);
});

test("sound that is late counts as missing, and comes when it is there", () => {
  const queue = new Queue();
  const piece = (value) => [new Float32Array(100).fill(value), new Float32Array(100).fill(-value)];
  queue.push(piece(1));
  const [left, right] = [new Float32Array(128), new Float32Array(128)];
  assert.equal(queue.take(left, right), 28);
  assert.deepEqual([left[99], left[100], right[99]], [1, 0, -1]);
  queue.push(piece(2));
  queue.push(piece(3));
  assert.equal(queue.take(left, right), 0);
  assert.deepEqual([left[0], left[100], queue.taken], [2, 3, 228]);
});

test("a link brings the text back", () => {
  const text = "Tonemill settings 1\n\ninstrument = drums\n# A remark\n[parameters]\ntuning 1 = -2 semitones\n";
  const link = linkTo(text, "https://example.org/page/?a=b#old");
  assert(link.startsWith("https://example.org/page/?a=b#settings="));
  assert.equal(textOf(new URL(link).hash), "Tonemill settings 1\ninstrument = drums\n[parameters]\ntuning 1 = -2 semitones");
  assert.equal(linkTo("x".repeat(9000), "https://example.org"), undefined);
  assert.equal(textOf("#other"), undefined);
});
