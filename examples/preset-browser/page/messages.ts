/// What the parts of the page tell each other, and what the program answers.

/// A number and its unit. Silence has no number.
export type Amount = [number: number | null, unit: string];
export type Value = Amount | number | string | boolean | null;

export interface Numbers {
  unit: string;
  /// `null` where the range goes down to silence.
  low: number | null;
  high: number;
  isLogarithmic: boolean;
  step: number | null;
}

/// Something that a listener can change, as the engine describes it. It has one of the last five.
export interface Control {
  name: string;
  text: string;
  heading: string;
  /// How many there are of it, if there are several. In all names they count from 1.
  count: number | null;
  units?: Numbers[];
  whole?: [low: number, high: number];
  choices?: string[];
  isSwitch?: true;
  /// What the numbers of a list mean.
  list?: string;
}

export interface Reach {
  /// As in MIDI, where 60 is C4.
  keys: [lowest: number, highest: number] | null;
  /// How many notes there are no keys for, and how many there are in all.
  leftOut: number;
  all: number;
}

/// The notes of one channel in one track of a file. Both count from 1.
export interface MidiPart {
  /// The name of the track, which can be empty.
  name: string;
  track: number;
  channel: number;
  isDrums: boolean;
  notes: number;
  isChosen: boolean;
}

export interface OpenedFile {
  /// Whether some of it is missing or cannot be read.
  isDamaged: boolean;
  /// Whether bend, pressure, timbre and the pedal move in it.
  uses: boolean[];
  parts: MidiPart[];
}

/// An instrument or an effect with the values that it has.
export interface Sounding {
  name: string;
  /// Empty for the defaults.
  preset: string;
  controls: Control[];
  /// For each control and each of its places the value that it has, and the one of the preset.
  values: [present: Value, preset: Value][][];
}

export interface State {
  instrument: Sounding;
  effect: Sounding | null;
  /// Whether the effect is heard, and whether the louder one of the two is turned down to the other.
  isWith: boolean;
  isEqual: boolean;
  /// As in a piece of sound. While nothing is computed, only this one says that another effect is there.
  louder: number | null;
  /// The name of the melody, unless a file is chosen and the instrument takes notes.
  melody: string | null;
  /// It stays chosen for other instruments while one takes no notes.
  file: OpenedFile | null;
  /// How long the melody is, and where it is or will begin, in seconds. Without notes, it has no length.
  length: number;
  place: number;
  /// Where the notes of the melody lie after transposing.
  reach: Reach;
  /// What the command could not do.
  problems: string[];
}

export interface Preset {
  /// Permanent, unlike all that people read.
  id: string;
  name: string;
  category: string;
  text: string;
}

export interface Effect {
  name: string;
  text: string;
  /// What somebody should know who tries it here.
  note: string;
  presets: Preset[];
}

export interface Instrument {
  name: string;
  text: string;
  /// Whether each strike has a sound of its own, without a pitch to follow.
  isKit: boolean;
  /// If not, it sounds by itself, and its only melody has no notes.
  takesNotes: boolean;
  /// The melody that suits it without a preset.
  melody: string | null;
  /// Each with the melody that suits it.
  presets: (Preset & { melody: string | null })[];
  /// `uses` says whether bend, pressure, timbre and the pedal move in it.
  melodies: { name: string; group: string; text: string; uses: boolean[] }[];
}

export interface Catalog {
  instruments: Instrument[];
  effects: Effect[];
  /// The lengths of notes that have a name, in quarter notes.
  notes: [name: string, quarterNotes: number][];
  tempos: [slowest: number, fastest: number];
  /// Of a file, in percent of its own tempo.
  speeds: [slowest: number, fastest: number];
  /// The largest file that the engine reads.
  mostBytes: number;
  /// In semitones.
  transpositions: [lowest: number, highest: number];
}

/// What the program says about some sound.
export interface Heading {
  events: ({ sample: number; isStrike: boolean } & Moves)[];
  /// Where the melody is at the first sample, in seconds, if it plays.
  place: number | null;
  isHeldDown: boolean;
  /// By how many decibels the music is louder with its effect, once that is known.
  louder: number | null;
  isSilent: boolean;
  reports: string[];
}

/// Where the melody has a note. The bend is in semitones, and the last two go from 0 to 1.
export type Held = [hertz: number, bend: number, pressure: number, timbre: number];

/// The notes that are held, by a hand or by the pedal, and the pedal itself, from 0 to 1.
export interface Moves {
  held: Held[];
  pedal: number;
}

/// From when on this holds. All frames count from the start of the output.
export interface NoteEvent extends Moves {
  frame: number;
  isStrike: boolean;
}

/// A piece of what goes to the loudspeaker, for the eye.
export interface Piece {
  frame: number;
  mono: Float32Array<ArrayBuffer>;
  events: NoteEvent[];
  place: number | null;
  isHeldDown: boolean;
  louder: number | null;
  isSilent: boolean;
}

/// What the engine is asked: a line of text, and sometimes more text or a file after it.
export type Command = string | { line: string; file: Uint8Array<ArrayBuffer> };

export type ToWorker =
  | { kind: "start"; rate: number; speaker: MessagePort }
  | { kind: "command"; number: number; command: Command }
  /// Whether the output takes sound, and how many seconds to keep ready for it.
  | { kind: "output"; isRunning: boolean; ahead: number };

export type FromWorker =
  | { kind: "answer"; number: number; answer: string }
  | { kind: "piece"; piece: Piece }
  /// So many frames were not there when the output needed them.
  | { kind: "missing"; frames: number }
  | { kind: "report"; text: string }
  | { kind: "failure"; text: string };

/// A piece of what goes to the loudspeaker.
export type Sound = [left: Float32Array<ArrayBuffer>, right: Float32Array<ArrayBuffer>];

/// Where the output is: this many frames have been taken at a time of its clock.
export interface Taken {
  frames: number;
  time: number;
  /// How many frames were not there when they were needed, since the last message.
  missing: number;
}
