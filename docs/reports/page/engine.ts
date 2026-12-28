import type { Answer, Question } from "./worker.ts";

interface Printed {
  printed: Uint8Array<ArrayBuffer>;
  ms: number;
}

interface Waiting {
  args: string[];
  resolve: (answer: Printed) => void;
  reject: (error: Error) => void;
}

const worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
/// One question at a time goes to the worker. Until then, a newer one takes the place of an older
/// one for the same place.
const waiting = new Map<string, Waiting>();
let asked: (Waiting & { number: number }) | undefined;
let count = 0;
/// Why the worker cannot answer any more.
let failure: Error | undefined;

/// What the program prints for these arguments. The promise of a question that was replaced never settles.
export function compute(place: string, args: string[]): Promise<Printed> {
  if (failure) return Promise.reject(failure);
  return new Promise((resolve, reject) => {
    waiting.set(place, { args, resolve, reject });
    next();
  });
}

function next() {
  const first = waiting.entries().next().value;
  if (asked || !first) return;
  const [place, question] = first;
  waiting.delete(place);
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
  failure = new Error(event.message || "The worker that computes the graphs did not start.");
  for (const question of [asked, ...waiting.values()]) question?.reject(failure);
  asked = undefined;
  waiting.clear();
};
