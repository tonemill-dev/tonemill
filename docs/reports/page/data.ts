/// What the program in `crates/tonemill-reports` writes.

export interface Axis {
  label: string;
  unit: string;
  low: number;
  high: number;
  isLogarithmic: boolean;
  /// What lies outside stays outside. Other axes grow until they show it.
  isFixed: boolean;
}

interface Named {
  name: string;
  label: string;
  /// Another control, and the choices there with which this one does something.
  needs?: [string, string[]];
}

export interface NumberControl extends Named {
  unit: string;
  low: number;
  high: number;
  default: number;
  isLogarithmic: boolean;
  /// The distance between two values, if there is nothing between them.
  step?: number;
}

export interface ChoiceControl extends Named {
  choices: string[];
  default: string;
}

export type Control = NumberControl | ChoiceControl;

export interface Graph {
  source: "live" | "stored" | "timed";
  x: Axis;
  y: Axis;
  /// The axis of a second graph below the first one, with the same controls and the same cursor.
  below?: Axis;
  /// The axes of another graph below them, with the same controls: what becomes of a step.
  step?: { x: Axis; y: Axis };
  /// Whether poles and zeros are drawn beside them. Then one of the controls is the sample rate.
  hasPlane: boolean;
  controls: Control[];
}

/// What the color of a line means.
export type Ink =
  | ["model"]
  | ["part"]
  | ["kind", number]
  | ["rank", number, number]
  | ["side", number];

export interface Curve {
  name: string;
  ink: Ink;
  /// The part of the figure to which it belongs. Poles and zeros are points, by their distances from
  /// 1 to the right and upwards.
  place: "graph" | "below" | "step" | "poles" | "zeros";
  x: number[];
  y: (number | null)[];
}

/// Two versions of a loop to listen to.
export interface Comparison {
  sides: [string, string];
  controls: Control[];
}

/// The rate of all that is listened to.
export const LISTENING_RATE = 48_000;

/// Two versions of a loop, with a left and a right channel each.
export interface Sounds {
  /// How many times the second one is as loud as the first.
  times: number;
  sides: Float32Array<ArrayBuffer>[][];
}

/// Takes apart what the program prints for a comparison: numbers of four bytes, the lowest first, as
/// in the memory of every device that runs a browser.
export function sounds(printed: Uint8Array<ArrayBuffer>): Sounds {
  const [times = 1] = new Float32Array(printed.buffer, printed.byteOffset, 1);
  const samples = new Float32Array(printed.buffer, printed.byteOffset + 4);
  const length = samples.length / 4;
  const channel = (index: number) => samples.subarray(index * length, (index + 1) * length);
  return { times, sides: [[channel(0), channel(1)], [channel(2), channel(3)]] };
}

export interface Measured {
  report: string;
  /// A mark of what the first graph prints on the machine that stored this.
  digest: string;
  graphs: Record<string, Graph>;
  comparisons: Record<string, Comparison>;
  curves: Record<string, Curve[]>;
}

export interface Cost {
  machine: string;
  curves: Record<string, Curve[]>;
}

/// How a sound passes through a node, as a drawing. It stands in the folder of a report.
export interface Path {
  /// Shaded grounds, each with what its parts have in common, such as "worked out once per control
  /// step". Each is drawn as one rectangle, so parts that stand apart need one each.
  grounds?: Record<string, string>;
  /// In the order in which they are read aloud.
  parts: PathPart[];
  /// From one part to others.
  edges: { from: string; to: string; kind: EdgeKind }[];
}

/// Sound that comes out, sound that is only listened to, numbers, and notes.
export type EdgeKind = "sound" | "heard" | "steers" | "notes";

export interface PathPart {
  name: string;
  /// Where it stands, as column and row, on a wide page and on a phone.
  wide: [number, number];
  narrow: [number, number];
  title: string;
  /// What it does. Inputs and outputs have none.
  text?: string;
  /// The parameters and settings that act on it.
  controls?: string[];
  /// The id of the section that measures it.
  section?: string;
  /// The name of the ground on which it stands.
  ground?: string;
}

/// The values of the controls of a graph, by their names.
export type Values = Record<string, string | number>;

export function defaults(controls: Control[]): Values {
  return Object.fromEntries(controls.map((control) => [control.name, control.default]));
}

/// The arguments with which the program computes a graph or a comparison.
export function request(report: string, name: string, values: Values): string[] {
  return [report, name, ...Object.entries(values).map(([control, value]) => `${control}=${value}`)];
}
