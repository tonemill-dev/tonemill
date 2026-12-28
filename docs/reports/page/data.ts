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
  x: number[];
  y: (number | null)[];
}

export interface Measured {
  report: string;
  graphs: Record<string, Graph>;
  curves: Record<string, Curve[]>;
}

export interface Cost {
  machine: string;
  curves: Record<string, Curve[]>;
}

/// The values of the controls of a graph, by their names.
export type Values = Record<string, string | number>;

export function defaults(graph: Graph): Values {
  return Object.fromEntries(graph.controls.map((control) => [control.name, control.default]));
}

/// The arguments with which the program computes the lines of a graph.
export function request(report: string, graph: string, values: Values): string[] {
  return [report, graph, ...Object.entries(values).map(([name, value]) => `${name}=${value}`)];
}
