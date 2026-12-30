/// MIDI files for the tests, made here so that nobody's music is in the repository.

const number = (value, bytes) => Array.from({ length: bytes }, (_, at) => (value >> (8 * (bytes - 1 - at))) & 0xff);

/// How many ticks go by, with 7 bits in each byte.
function after(ticks) {
  const bytes = [ticks & 0x7f];
  for (let rest = ticks >> 7; rest > 0; rest >>= 7) bytes.unshift((rest & 0x7f) | 0x80);
  return bytes;
}

/// A file from tracks with messages, each after so many ticks. A quarter note has 480.
export function midiFile(tracks, format = 1) {
  const chunk = (name, bytes) => [...new TextEncoder().encode(name), ...number(bytes.length, 4), ...bytes];
  const all = tracks.map((messages) =>
    chunk("MTrk", [...messages, [0, 0xff, 0x2f, 0]].flatMap(([ticks, ...bytes]) => [...after(ticks), ...bytes])));
  return Uint8Array.from([...chunk("MThd", [format, tracks.length, 480].flatMap((value) => number(value, 2))), ...all.flat()]);
}

export const named = (name) => [0, 0xff, 3, new TextEncoder().encode(name).length, ...new TextEncoder().encode(name)];
export const tempo = (bpm) => [0, 0xff, 0x51, 3, ...number(Math.round(60_000_000 / bpm), 3)];

/// Eight bars for bass, chords and drums on their own channels, at two tempos, with the pedal, a bend and
/// pressure.
export function song(bass = "Bass") {
  const beats = Array.from({ length: 32 }, (_, beat) => beat);
  const notes = (channel, keys, velocity) => [
    ...keys.map((key) => [0, 0x90 + channel, key, velocity]),
    ...keys.map((key, at) => [at === 0 ? 480 : 0, 0x80 + channel, key, 0]),
  ];
  return midiFile([
    [named("A song"), tempo(120), [16 * 480, ...tempo(90).slice(1)]],
    [named(bass), ...beats.flatMap((beat) => [
      ...(beat === 4 ? [[0, 0xe0, 0, 0x60], [0, 0xd0, 90]] : []),
      ...notes(0, [36 + (beat % 4) * 2], 100),
    ])],
    [named("Chords"), ...beats.flatMap((beat) => [
      ...(beat % 4 === 0 ? [[0, 0xb1, 64, 0], [0, 0xb1, 64, 127]] : []),
      ...notes(1, [60, 64, 67, 71], 70),
    ])],
    [named("Drums"), ...beats.flatMap((beat) => notes(9, beat % 2 === 0 ? [36, 42] : [38, 42], 90))],
  ]);
}
