/// Brings the sound of the engine to the loudspeaker, and tells the page what is heard.

import type { Command, FromWorker, Moves, State, Taken, ToWorker } from "./messages.ts";
import { Loud } from "./loud.ts";
import type { Passed } from "./place.ts";
import { Height, Memory, Scope, type Shown, type View, drawn } from "./scope.ts";
import speakerAddress from "./speaker.ts?worker&url";

/// How much sound is kept ready, in seconds: as little as lets a change be heard at once, and more
/// while nobody looks at the page, when browsers give it less time.
const AHEAD = 0.1;
const AHEAD_HIDDEN = 0.5;
/// How long it stays silent before the output is switched off, in seconds.
const REST = 1;
/// The time constant with which the volume moves, in seconds, so that it does not click.
const GLIDE = 0.01;

/// What the page wants to know.
interface Listener {
  /// The output stopped by itself, as when a phone call comes in, or did not start for a reason.
  interrupted: (reason?: string) => void;
  /// Sound was not there in time.
  missing: () => void;
  failure: (text: string) => void;
}

export interface Picture {
  points: Float32Array;
  /// The sample value at the upper edge.
  full: number;
  view: View;
  moves: Moves;
}

export class Player {
  /// The device rate. The engine computes at it, so nothing is resampled.
  readonly #context = new AudioContext({ latencyHint: "interactive" });
  readonly #volume = this.#context.createGain();
  readonly #worker = new Worker(new URL("./worker.ts", import.meta.url), { type: "module" });
  readonly #listener: Listener;
  readonly #memory = new Memory(4 * this.#context.sampleRate);
  readonly #scope = new Scope(this.#memory, this.#context.sampleRate);
  readonly #height = new Height();
  #waiting = new Map<number, (answer: string) => void>();
  #count = 0;
  #taken: Taken = { frames: 0, time: 0, missing: 0 };
  /// Whether the output is on, and whether a melody plays.
  #isOn = false;
  #isPlaying = false;
  /// Whether it was asked to start, and has not answered yet.
  #isStarting = false;
  /// One after the last frame that can be heard.
  #loud = 0;
  /// The pieces that the guard holds down.
  readonly #heldDown: Loud;
  /// Where the melody is at the beginning of each piece that can be heard.
  #places: Passed[] = [];
  /// By how many decibels it is louder with the effect. This is a mean over seconds, so it need not wait
  /// until it is heard.
  louder: number | null = null;

  constructor(listener: Listener) {
    this.#listener = listener;
    this.#heldDown = new Loud(this.#context.sampleRate);
    this.#volume.connect(this.#context.destination);
    this.#worker.onmessage = ({ data }: MessageEvent<FromWorker>) => this.#hear(data);
    this.#worker.onerror = (event) => listener.failure(event.message || "The engine did not start.");
    this.#context.addEventListener("statechange", () => {
      // The beginning of the last rest can be told after the next start.
      if (this.#isOn && this.#context.state !== "running" && !this.#isStarting) {
        this.#switch(false);
        listener.interrupted();
      }
    });
    document.addEventListener("visibilitychange", () => this.#tellOutput());
    this.#start().catch((error) => listener.failure(String(error)));
  }

  async #start() {
    const { port1: forWorker, port2: forSpeaker } = new MessageChannel();
    const rate = this.#context.sampleRate;
    this.#say({ kind: "start", rate, speaker: forWorker }, [forWorker]);
    await this.#context.audioWorklet.addModule(speakerAddress);
    const options = { numberOfInputs: 0, outputChannelCount: [2] };
    const speaker = new AudioWorkletNode(this.#context, "speaker", options);
    speaker.port.onmessage = ({ data }: MessageEvent<Taken>) => this.#take(data);
    speaker.port.postMessage(forSpeaker, [forSpeaker]);
    speaker.connect(this.#volume);
  }

  /// Sends a command to the engine. The answer is JSON.
  async ask<Answer>(command: Command): Promise<Answer> {
    this.#count += 1;
    const number = this.#count;
    const answer = await new Promise<string>((resolve) => {
      this.#waiting.set(number, resolve);
      this.#say({ kind: "command", number, command });
    });
    const parsed: Answer & { error?: string } = JSON.parse(answer);
    if (parsed.error !== undefined) throw new Error(parsed.error);
    return parsed;
  }

  /// Has to be called while a click or a key is handled, or the browser keeps the page silent.
  async play(): Promise<State> {
    // A phone would otherwise silence it with the switch for the ring tone.
    const { audioSession } = navigator as { audioSession?: { type: string } };
    if (audioSession) audioSession.type = "playback";
    // Also when it says that it runs: it may be about to rest.
    this.#isStarting = true;
    this.#context.resume().then(() => {
      this.#isStarting = false;
    }, (error) => {
      this.#isStarting = false;
      this.#switch(false);
      this.#listener.interrupted(String(error));
    });
    this.#switch(true);
    this.#isPlaying = true;
    return this.ask("play");
  }

  async stop(): Promise<State> {
    this.#isPlaying = false;
    return this.ask("stop");
  }

  /// In decibels.
  set volume(level: number) {
    this.#volume.gain.setTargetAtTime(10 ** (level / 20), this.#context.currentTime, GLIDE);
  }

  /// Sets it without a glide, before anything is heard.
  set firstVolume(level: number) {
    this.#volume.gain.value = 10 ** (level / 20);
  }

  /// What is heard at this moment, or nothing while the output is off.
  picture(shown: Shown, count: number): Picture | undefined {
    if (!this.#isOn) return undefined;
    const heard = this.#heard();
    const view = this.#scope.view(heard, shown);
    if (!view) return undefined;
    const points = drawn(this.#memory, view, count);
    if (shown === "strikes") {
      // The rest of the stroke is still to come.
      const seen = Math.max(0, Math.ceil(((heard - view.start) / view.length) * (count - 1)));
      points.fill(0, seen);
    }
    const peak = points.reduce((most, value) => Math.max(most, Math.abs(value)), 0);
    return { points, full: this.#height.fit(peak, heard / this.#context.sampleRate), view, moves: this.#scope.moves };
  }

  /// Whether the page says at this moment that the sound is held down. When the output is off, time stands
  /// still, and it would be said until the next Play.
  isHeldDown(): boolean {
    const isSaid = this.#heldDown.isSaid(this.#heard());
    return this.#isOn && isSaid;
  }

  /// Whether something can still be heard, or could a moment ago.
  get isOn(): boolean {
    return this.#isOn;
  }

  /// Whether there is still sound to come.
  isRinging(): boolean {
    return this.#isOn && this.#heard() < this.#loud;
  }

  /// How many frames are computed. What the engine has answered by now holds from there on.
  get computed(): number {
    return this.#memory.end;
  }

  /// Where the melody is that is heard at this moment.
  place(): Passed | undefined {
    const heard = this.#heard();
    const next = this.#places.findIndex(({ frame }) => frame > heard);
    this.#places.splice(0, (next < 0 ? this.#places.length : next) - 1);
    const [first] = this.#places;
    return first && first.frame <= heard ? first : undefined;
  }

  #heard(): number {
    const { currentTime, sampleRate, outputLatency } = this.#context;
    let time = currentTime - (outputLatency || 0);
    const { contextTime, performanceTime } = this.#context.getOutputTimestamp?.() ?? {};
    if (contextTime && performanceTime) {
      const said = contextTime + (performance.now() - performanceTime) / 1000;
      // Some browsers have nothing sensible to say at the beginning, or never.
      if (said <= currentTime + 0.05 && said > currentTime - 1) time = said;
    }
    return Math.min(this.#memory.end, this.#taken.frames + (time - this.#taken.time) * sampleRate);
  }

  #hear(message: FromWorker) {
    if (message.kind === "answer") {
      this.#waiting.get(message.number)?.(message.answer);
      this.#waiting.delete(message.number);
    } else if (message.kind === "piece") {
      const { piece } = message;
      this.#memory.add(piece);
      this.#scope.add(piece.events);
      this.#places.push({ frame: piece.frame, place: piece.place });
      if (!piece.isSilent) this.#loud = piece.frame + piece.mono.length;
      this.louder = piece.louder;
      if (piece.isHeldDown) this.#heldDown.add(piece.frame);
    } else if (message.kind === "missing") {
      console.warn(`${message.frames} samples were missing at the output`);
      this.#listener.missing();
    } else if (message.kind === "report") {
      console.warn(message.text);
    } else {
      console.error(message.text);
      this.#listener.failure(message.text);
    }
  }

  #take(taken: Taken) {
    this.#taken = taken;
    this.#scope.pass(this.#heard());
    // Nobody asks for these while the page is hidden, and their lists would grow all night.
    this.place();
    this.isHeldDown();
    if (this.#isOn && !this.#isPlaying && taken.frames > this.#loud + REST * this.#context.sampleRate) {
      this.#switch(false);
      this.#context.suspend().catch((error) => console.warn(error));
    }
  }

  #switch(isOn: boolean) {
    this.#isOn = isOn;
    this.#isPlaying &&= isOn;
    this.#tellOutput();
  }

  #tellOutput() {
    const ahead = document.hidden ? AHEAD_HIDDEN : AHEAD;
    this.#say({ kind: "output", isRunning: this.#isOn, ahead });
  }

  #say(message: ToWorker, transfer: Transferable[] = []) {
    this.#worker.postMessage(message, transfer);
  }
}

