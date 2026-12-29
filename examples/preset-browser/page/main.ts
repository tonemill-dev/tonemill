/// The page: chooses instruments, presets and melodies, and keeps what is seen in step with the engine.

import { button, element, slider } from "../../../docs/reports/page/controls.ts";
import type { NumberControl } from "../../../docs/reports/page/data.ts";
import type { Catalog, Reach, State } from "./messages.ts";
import { Drawing } from "./picture.ts";
import { Player } from "./player.ts";
import { Settings } from "./settings.ts";
import { Share, textOf } from "./share.ts";

/// It begins low. Full scale is the highest.
const VOLUME: NumberControl = {
  name: "volume", label: "Volume", unit: "dB", low: -48, high: 0, default: -12, isLogarithmic: false,
};
/// The name of an instrument at its defaults, for the list of presets.
const BASIC = "Basic sound";
/// How long a message about the sound stays, in milliseconds.
const SHORTLY = 4000;

function part<T extends Element = HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`The page has no ${id}`);
  return found as unknown as T;
}
const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/// The name of a key, where C4 is in the middle of a piano.
function named(key: number): string {
  const names = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
  return `${names[key % 12]}${Math.floor(key / 12) - 1}`;
}

function reached({ keys, leftOut, all }: Reach): string {
  if (!keys) return "No key is as low or as high as this melody, so it is silent.";
  const range = `From ${named(keys[0])} to ${named(keys[1])}.`;
  // A melody is not so wide that notes could be missing at both ends.
  const end = keys[0] < 127 - keys[1] ? "low" : "high";
  return leftOut === 0 ? range : `${range} ${leftOut} of ${all} notes are too ${end} for a key and left out.`;
}

/// The line beside the Play button has one message at a time: the first of these that there is.
const messages = { failure: "", error: "", missing: "", loud: "", usual: "The engine is loading." };
function say(kind: keyof typeof messages, text: string) {
  messages[kind] = text;
  const first = Object.values(messages).find((message) => message !== "") ?? "";
  const line = part("message");
  if (line.textContent !== first) line.textContent = first;
  line.classList.toggle("wrong", messages.failure !== "" || messages.error !== "" || messages.missing !== "");
}

let isPlaying = false;
let missingAt = Number.NEGATIVE_INFINITY;

const player = new Player({
  interrupted: (reason) => {
    void stop();
    if (reason) say("error", `The sound did not start. Try again. (${reason})`);
  },
  missing: () => {
    missingAt = performance.now();
    say("missing", "Sound was missing: this device was too busy to compute it in time.");
  },
  failure: (text) => {
    part<HTMLButtonElement>("play").disabled = true;
    say("failure", `The engine has stopped. Load the page again. (${text})`);
  },
});

/// Changes that wait for the one before them. Of two for the same thing only the later one counts, so
/// a slider never leaves a queue behind.
const waiting = new Map<string, string>();
let isAsking = false;

async function change(about: string, command: string) {
  waiting.set(about, command);
  if (isAsking) return;
  isAsking = true;
  while (waiting.size > 0) {
    const [[key, next]] = waiting as unknown as [[string, string]];
    waiting.delete(key);
    await run(next);
  }
  isAsking = false;
}

let state: State;
let show: (state: State) => void;

/// Sends a command that answers with the state, and shows it. What the engine refuses changes
/// nothing, and the page goes back to what is.
async function run(command: string) {
  try {
    state = await player.ask<State>(command);
    const lost = state.problems.length > 0 ? `Not there any more: ${state.problems.join(", ")}.` : "";
    say("error", command.startsWith("load") ? "" : lost);
  } catch (error) {
    say("error", capital(error instanceof Error ? error.message : String(error)));
  }
  if (waiting.size === 0) show(state);
}

async function play() {
  isPlaying = true;
  say("error", "");
  part("play").textContent = "Stop";
  await player.play();
}

async function stop() {
  isPlaying = false;
  part("play").textContent = "Play";
  await player.stop();
}

/// Radio buttons that look like a row or a field of keys.
function choice(group: string, value: string, label: string, choose: () => void) {
  const input = element("input", { type: "radio", name: group, value });
  input.addEventListener("change", choose);
  return element("label", {}, input, element("span", {}, label));
}

function check(group: string, value: string) {
  for (const input of document.querySelectorAll<HTMLInputElement>(`input[name="${group}"]`)) {
    input.checked = input.value === value;
  }
}

async function begin() {
  const { instruments, notes, tempos, transpositions } = await player.ask<Catalog>("catalog");
  const now = () => instruments.find(({ name }) => name === state.instrument) ?? instruments[0];
  /// What was last chosen for each instrument.
  const melodies = new Map<string, string>();

  const melody = part<HTMLSelectElement>("melody");
  melody.addEventListener("change", () => {
    melodies.set(state.instrument, melody.value);
    void change("melody", `melody ${melody.value}`);
  });

  const drawing = new Drawing(part("picture"), part("full"), part("span"));
  const settings = new Settings(part("groups"), part("none"), notes, (key, value) =>
    void change(`value ${key}`, value === undefined ? `reset ${key}` : `set ${key} = ${value}`));
  const share = new Share({
    text: async () => (await player.ask<{ text: string }>("text")).text,
    use: async (text) => {
      state = await player.ask<State>(`load\n${text}`);
      say("error", "");
      show(state);
      return state.problems;
    },
    name: () => (state.preset || state.instrument).toLowerCase().replaceAll(/[^a-z0-9]+/g, "-"),
  });

  part("instruments").append(...instruments.map(({ name }) => choice("instrument", name, capital(name), async () => {
    await change("sound", `select ${name}\n`);
    const chosen = melodies.get(name);
    // Somebody may have gone on to another one meanwhile.
    if (state.instrument === name && chosen && chosen !== state.melody) await change("melody", `melody ${chosen}`);
  })));

  let listed = "";
  function list() {
    const instrument = now();
    if (!instrument || listed === instrument.name) return;
    listed = instrument.name;
    part("instrument").textContent = instrument.text;
    const select = (preset: string) => () => void change("sound", `select ${instrument.name}\n${preset}`);
    const categories = [...new Set(instrument.presets.map(({ category }) => category))];
    part("presets").replaceChildren(
      element("fieldset", { class: "keys-of" }, element("legend", {}, "Defaults"), choice("preset", "", BASIC, select(""))),
      ...categories.map((category) => element("fieldset", { class: "keys-of" },
        element("legend", {}, capital(category)),
        ...instrument.presets.filter((preset) => preset.category === category)
          .map(({ name }) => choice("preset", name, name, select(name))))),
    );
    const groups = [...new Set(instrument.melodies.map(({ group }) => group))];
    melody.replaceChildren(...groups.map((group) => element("optgroup", { label: group },
      ...instrument.melodies.filter((one) => one.group === group)
        .map(({ name }) => element("option", { value: name }, name)))));
    drawing.rule(instrument.isStruck);
  }

  show = () => {
    list();
    const instrument = now();
    const preset = instrument?.presets.find(({ name }) => name === state.preset);
    check("instrument", state.instrument);
    check("preset", state.preset);
    melody.value = state.melody;
    const changes = settings.show(state);
    part("changes").textContent = changes > 0 ? `${changes} changed` : "";
    part<HTMLButtonElement>("back").disabled = changes === 0;
    part("chosen").textContent = (preset?.name ?? BASIC) + (changes > 0 ? ", changed" : "");
    part("about").textContent = preset?.text ?? "Every setting at its default.";
    part("suits").textContent = preset?.melody ? `Suits this preset: ${preset.melody}` : "";
    for (const input of transposition.part.querySelectorAll("input")) input.disabled = instrument?.isStruck ?? false;
    unmoved.disabled = semitones === 0 || (instrument?.isStruck ?? false);
    transposition.part.classList.toggle("idle", instrument?.isStruck ?? false);
    part("reach").textContent = instrument?.isStruck
      ? "Each key is another drum, so there is nothing to transpose."
      : reached(state.reach);
    say("usual", instrument?.melodies.find(({ name }) => name === state.melody)?.text ?? "");
    void share.show();
  };

  const find = part<HTMLInputElement>("find");
  const only = part<HTMLInputElement>("only");
  for (const input of [find, only]) {
    input.addEventListener("input", () => settings.filter(find.value, only.checked));
  }
  part("back").addEventListener("click", () => void change("sound", `select ${state.instrument}\n${state.preset}`));

  const [slowest, fastest] = tempos;
  const tempo: NumberControl = {
    name: "tempo", label: "Tempo", unit: "bpm", low: slowest, high: fastest, default: 96, isLogarithmic: false,
  };
  const volume = slider("play", VOLUME, (_, value) => {
    volume.set(value);
    player.volume = value;
  });
  const speed = slider("play", tempo, (_, value) => {
    speed.set(Math.round(value));
    void change("tempo", `tempo ${Math.round(value)}`);
  });
  const [lowest, highest] = transpositions;
  const transpose: NumberControl = {
    name: "transpose", label: "Transpose", unit: "semitones",
    low: lowest, high: highest, default: 0, isLogarithmic: false, step: 1,
  };
  let semitones = transpose.default;
  const move = (value: number) => {
    semitones = Math.round(value);
    transposition.set(semitones);
    void change("transpose", `transpose ${semitones}`);
  };
  const transposition = slider("play", transpose, (_, value) => move(value));
  const unmoved = button("Back to 0", () => {
    // The button goes to sleep, and the keyboard would start again at the top of the page.
    transposition.part.querySelector("input")?.focus();
    move(0);
  });
  transposition.part.classList.add("wide");
  transposition.part.querySelector("label")?.after(unmoved);
  transposition.set(semitones);
  volume.set(VOLUME.default);
  player.firstVolume = VOLUME.default;
  speed.set(tempo.default);
  part("playback").append(volume.part, speed.part, transposition.part);

  await run(`select ${instruments[0]?.name}\n`);
  await run(`tempo ${tempo.default}`);
  async function useAddress() {
    const text = textOf(location.hash);
    if (text === undefined) return;
    // From here on, the address says nothing about what the sound has become.
    history.replaceState(null, "", location.pathname + location.search);
    await share.use(text);
  }
  await useAddress();
  window.addEventListener("hashchange", () => void useAddress());

  const playing = part<HTMLButtonElement>("play");
  playing.addEventListener("click", () => void (isPlaying ? stop() : play()));
  playing.disabled = messages.failure !== "";

  function frame(time: number) {
    const isStruck = now()?.isStruck ?? false;
    drawing.draw(time, (count) => player.picture(isStruck, count));
    say("loud", player.isHeldDown() ? "This is very loud, so it is held down." : "");
    if (messages.missing !== "" && time - missingAt > SHORTLY) say("missing", "");
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);
}

begin().catch((error) => say("failure", `The page cannot start. (${error instanceof Error ? error.message : error})`));
