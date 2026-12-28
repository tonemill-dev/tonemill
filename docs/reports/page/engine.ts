import type { Curve } from "./data.ts";
import type { Answer, Question } from "./worker.ts";

interface Waiting {
  args: string[];
  resolve: (answer: { curves: Curve[]; ms: number }) => void;
  reject: (error: Error) => void;
}

const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
/// One question at a time goes to the worker. Until then, a newer one takes the place of an older
/// one from the same graph.
const waiting = new Map<string, Waiting>();
let asked: (Waiting & { number: number }) | undefined;
let count = 0;

/// Computes the lines of a graph. The promise of a question that was replaced never settles.
export function compute(graph: string, args: string[]): Promise<{ curves: Curve[]; ms: number }> {
  return new Promise((resolve, reject) => {
    waiting.set(graph, { args, resolve, reject });
    next();
  });
}

function next() {
  const first = waiting.entries().next().value;
  if (asked || !first) return;
  const [graph, question] = first;
  waiting.delete(graph);
  count += 1;
  asked = { ...question, number: count };
  worker.postMessage({ number: count, args: question.args } satisfies Question);
}

worker.onmessage = ({ data }: MessageEvent<Answer>) => {
  if (asked?.number !== data.number) return;
  if ("error" in data) asked.reject(new Error(data.error));
  else asked.resolve(data);
  asked = undefined;
  next();
};

worker.onerror = (event) => {
  const error = new Error(event.message || "The worker that computes the graphs did not start.");
  asked?.reject(error);
  asked = undefined;
  next();
};
