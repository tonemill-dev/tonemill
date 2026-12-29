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

export interface State {
  instrument: string;
  preset: string;
  melody: string;
  /// Where the notes of the melody lie after transposing.
  reach: Reach;
  controls: Control[];
  /// For each control and each of its places the value that it has, and the one of the preset.
  values: [present: Value, preset: Value][][];
  /// What the command could not do.
  problems: string[];
}

export interface Preset {
  name: string;
  category: string;
  text: string;
  /// The melody that suits it.
  melody: string | null;
}

export interface Instrument {
  name: string;
  text: string;
  /// Whether each strike has a sound of its own, without a pitch to follow.
  isKit: boolean;
  /// The melody that suits it without a preset.
  melody: string | null;
  presets: Preset[];
  melodies: { name: string; group: string; text: string }[];
}

export interface Catalog {
  instruments: Instrument[];
  /// The lengths of notes that have a name, in quarter notes.
  notes: [name: string, quarterNotes: number][];
  tempos: [slowest: number, fastest: number];
  /// In semitones.
  transpositions: [lowest: number, highest: number];
}

/// What the program says about some sound.
export interface Heading {
  events: { sample: number; held: number[]; isStrike: boolean }[];
  isHeldDown: boolean;
  isSilent: boolean;
  reports: string[];
}

/// From when on which notes are held. All frames count from the start of the output.
export interface NoteEvent {
  frame: number;
  /// In hertz.
  held: number[];
  isStrike: boolean;
}

/// A piece of what goes to the loudspeaker, for the eye.
export interface Piece {
  frame: number;
  mono: Float32Array<ArrayBuffer>;
  events: NoteEvent[];
  isHeldDown: boolean;
  isSilent: boolean;
}

export type ToWorker =
  | { kind: "start"; rate: number; speaker: MessagePort }
  | { kind: "command"; number: number; command: string }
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
