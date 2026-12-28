/// Runs the program beside the page, so that the page never waits for it.

import address from "../program/bin/tonemill-reports.wasm?url";
import { run } from "./wasi.ts";

export interface Question {
  number: number;
  args: string[];
}

export type Answer = { number: number } & ({ printed: Uint8Array<ArrayBuffer>; ms: number } | { error: string });

const program = fetch(address)
  .then((answer) => {
    if (!answer.ok) throw new Error(`${address}: ${answer.status}`);
    return answer.arrayBuffer();
  })
  .then((bytes) => WebAssembly.compile(bytes));

self.onmessage = async ({ data: { number, args } }: MessageEvent<Question>) => {
  let answer: Answer;
  try {
    const compiled = await program;
    const begin = performance.now();
    const printed = await run(compiled, args);
    answer = { number, printed, ms: performance.now() - begin };
  } catch (error) {
    answer = { number, error: error instanceof Error ? error.message : String(error) };
  }
  self.postMessage(answer, { transfer: "printed" in answer ? [answer.printed.buffer] : [] });
};
