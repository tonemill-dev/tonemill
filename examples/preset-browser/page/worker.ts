/// Runs the engine a little ahead of the output, and passes the sound there without the page.

import address from "../program/bin/preset-browser.wasm?url";
import { type Started, start } from "../../../docs/reports/page/wasi.ts";
import type { Command, FromWorker, Heading, Sound, Taken, ToWorker } from "./messages.ts";
import { bounded } from "./queue.ts";

/// How many frames are computed at once. A command waits for no more than these.
const FRAMES = 512;
/// How far ahead a slow device may need to be, in seconds.
const FARTHEST = 0.4;

const say = (message: FromWorker, transfer: Transferable[] = []) => self.postMessage(message, { transfer });

let program: Started;
/// The place of the function that takes commands.
let turn: number;
let speaker: MessagePort;
let rate: number;
let isRunning = false;
/// How far ahead the page wants it to be, and how far this device needs it, in seconds.
let wanted = 0;
let needed = 0;
/// The first frame since the output began to take sound. Before it, nothing can be missing.
let first = 0;
/// How many frames have been sent to the output, and how many of them it has taken.
let sent = 0;
let taken = 0;
/// How many samples the engine has computed.
let computed = 0;

function ask(command: Command): Uint8Array<ArrayBuffer> {
  const encoded = (text: string) => new TextEncoder().encode(text);
  if (typeof command === "string") return program.call(turn, encoded(command));
  const line = encoded(`${command.line}\n`);
  const bytes = new Uint8Array(line.length + command.file.length);
  bytes.set(line);
  bytes.set(command.file, line.length);
  return program.call(turn, bytes);
}

function compute() {
  const printed = ask(`compute ${FRAMES}`);
  // An error is all that is printed, without the end of a line.
  const end = printed.includes(0x0a) ? printed.indexOf(0x0a) : printed.length;
  const heading: Heading & { error?: string } = JSON.parse(new TextDecoder().decode(printed.subarray(0, end)));
  if (heading.error !== undefined) throw new Error(heading.error);
  for (const text of heading.reports) say({ kind: "report", text });
  const sound = bounded(new Float32Array(printed.slice(end + 1).buffer));
  return { heading, left: sound.slice(0, FRAMES), right: sound.slice(FRAMES) };
}

function fill() {
  const pieces: Sound[] = [];
  while (isRunning && sent - taken < Math.max(wanted, needed) * rate) {
    const { heading, left, right } = compute();
    const { place, isHeldDown, louder, isSilent } = heading;
    // From the samples of the engine to the frames of the output.
    const offset = sent - computed;
    const events = heading.events.map(({ sample, ...event }) => ({ ...event, frame: sample + offset }));
    const mono = left.map((sample, index) => (sample + (right[index] ?? 0)) / 2);
    say({ kind: "piece", piece: { frame: sent, mono, events, place, isHeldDown, louder, isSilent } }, [mono.buffer]);
    pieces.push([left, right]);
    sent += FRAMES;
    computed += FRAMES;
  }
  // All in one message. An output that begins asks for a lot at once, and with a message for each
  // piece it could find only the first of them.
  if (pieces.length > 0) speaker.postMessage(pieces, pieces.flat().map(({ buffer }) => buffer));
}

async function begin(message: ToWorker & { kind: "start" }) {
  const answer = await fetch(address);
  if (!answer.ok) throw new Error(`${address}: ${answer.status}`);
  ({ rate, speaker } = message);
  program = await start(await WebAssembly.compile(await answer.arrayBuffer()), [String(rate)]);
  turn = Number(new TextDecoder().decode(program.printed));
  speaker.onmessage = ({ data }: MessageEvent<Taken>) => attempt(() => {
    if (data.missing > 0 && isRunning && taken > first) {
      needed = Math.min(FARTHEST, 1.5 * Math.max(wanted, needed));
      say({ kind: "missing", frames: data.missing });
    }
    taken = data.frames;
    fill();
  });
}

function handle(message: ToWorker) {
  if (message.kind === "command") {
    const answer = new TextDecoder().decode(ask(message.command));
    // Without an output nobody takes the sound, and the changes would wait in the engine until its
    // queues are full.
    if (!isRunning) {
      compute();
      computed += FRAMES;
    }
    say({ kind: "answer", number: message.number, answer });
  } else if (message.kind === "output") {
    if (message.isRunning && !isRunning) first = sent;
    isRunning = message.isRunning;
    wanted = message.ahead;
  }
  fill();
}

function attempt(action: () => void) {
  try {
    action();
  } catch (error) {
    isRunning = false;
    say({ kind: "failure", text: error instanceof Error ? error.message : String(error) });
  }
}

/// What comes before the engine is ready waits for it.
let ready: Promise<void> | undefined;
self.onmessage = async ({ data }: MessageEvent<ToWorker>) => {
  if (data.kind === "start") {
    ready = begin(data);
    ready.catch((error) => say({ kind: "failure", text: String(error) }));
    return;
  }
  await ready;
  attempt(() => handle(data));
};
