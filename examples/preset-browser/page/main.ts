/// The page: chooses instruments, effects, presets and melodies, and keeps what is seen in step with the engine.

import { button, element, slider } from "../../../docs/reports/page/controls.ts";
import type { NumberControl } from "../../../docs/reports/page/data.ts";
import { Changes } from "./changes.ts";
import { Compare } from "./compare.ts";
import type { Catalog, Effect, Instrument, Reach, Sounding, State } from "./messages.ts";
import { MidiFiles, type MidiFile, about } from "./midi.ts";
import { Indicators } from "./moves.ts";
import { capital, part } from "./parts.ts";
import { Place } from "./place.ts";
import { Drawing } from "./picture.ts";
import { Player } from "./player.ts";
import type { Shown } from "./scope.ts";
import { Settings } from "./settings.ts";
import { Share, textOf } from "./share.ts";

/// It begins low. Full scale is the highest.
const VOLUME: NumberControl = {
  name: "volume", label: "Volume", unit: "dB", low: -48, high: 0, default: -12, isLogarithmic: false,
};
/// The names of an instrument and of an effect at their defaults, for the lists of presets.
const BASIC = "Basic sound";
const DEFAULTS = "Defaults";
/// How long a message about the sound stays, in milliseconds.
const SHORTLY = 4000;
/// How long the engine gets ready before the page says so, in milliseconds.
const SOON = 500;
/// How long something rings after Stop before the page says how to silence it, in milliseconds.
const RINGING = 700;

/// The name of a key, where C4 is in the middle of a piano.
function named(key: number): string {
  const names = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
  return `${names[key % 12]}${Math.floor(key / 12) - 1}`;
}

function reached({ keys, leftOut, all }: Reach, isLower: boolean): string {
  if (all === 0) return "No notes are played.";
  if (!keys) return "No key is as low or as high as this melody, so it is silent.";
  const range = `From ${named(keys[0])} to ${named(keys[1])}.`;
  const end = isLower ? "low" : "high";
  return leftOut === 0 ? range : `${range} ${leftOut} of ${all} notes are too ${end} for a key and left out.`;
}

function shown(instrument: Instrument | undefined): Shown {
  if (instrument?.takesNotes === false) return "time";
  return instrument?.isKit ? "strikes" : "cycles";
}

/// A control that means nothing for a sound sleeps in its place, so that nothing moves.
function sleep(control: HTMLElement, isIdle: boolean) {
  for (const input of control.querySelectorAll<HTMLInputElement | HTMLSelectElement>("input, select")) input.disabled = isIdle;
  control.classList.toggle("idle", isIdle);
}

/// The line beside the buttons for playing has one message at a time: the first of these that there is.
const messages = { failure: "", error: "", link: "", slow: "", missing: "", loud: "", ringing: "", usual: "The engine is loading." };
function say(kind: keyof typeof messages, text: string) {
  messages[kind] = text;
  const first = Object.values(messages).find((message) => message !== "") ?? "";
  const line = part("message");
  if (line.textContent !== first) line.textContent = first;
  line.classList.toggle("wrong", [messages.failure, messages.error, messages.link, messages.missing].some((text) => text !== ""));
}

let isPlaying = false;
let stoppedAt = Number.POSITIVE_INFINITY;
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
    say("failure", `The engine has stopped. Load the page again. (${text})`);
    showButtons();
  },
});

let state: State;
/// The file that is chosen, if it is not a melody. It waits while the instrument takes no notes.
let opened: MidiFile | undefined;
let show: (state: State) => void;

/// Sends a command that answers with the state, and shows it. What the engine refuses changes
/// nothing, and the page goes back to what is.
async function run(command: string | MidiFile) {
  try {
    const isFile = typeof command !== "string";
    state = await player.ask<State>(isFile ? { line: "file", file: command.bytes } : command);
    player.louder = state.louder;
    if (isFile) opened = command;
    if (!state.file) opened = undefined;
    say("error", state.problems.length > 0 ? `Not there any more: ${state.problems.join(", ")}.` : "");
  } catch (error) {
    say("error", capital(error instanceof Error ? error.message : String(error)));
  }
  if (changes.isLast) show(state);
}

const changes = new Changes(run);
const change = (about: string, command: string | MidiFile) => void changes.add(about, command);

const [playButton, stopButton] = [part<HTMLButtonElement>("play"), part<HTMLButtonElement>("stop")];
let isReady = false;

/// Play sleeps while the music runs, and Stop while there is nothing to end. The keyboard goes on with the
/// other one, or it would start again at the top of the page.
function showButtons() {
  const works = isReady && messages.failure === "";
  const buttons: [HTMLButtonElement, boolean][] = [[playButton, works && !isPlaying], [stopButton, works && (isPlaying || player.isOn)]];
  const hadFocus = buttons.some(([button, isAwake]) => button === document.activeElement && !isAwake);
  for (const [button, isAwake] of buttons) {
    if (isAwake) button.disabled = false;
    if (isAwake && hadFocus) button.focus({ preventScroll: true });
  }
  for (const [button, isAwake] of buttons) button.disabled = !isAwake;
}

async function play() {
  isPlaying = true;
  stoppedAt = Number.POSITIVE_INFINITY;
  say("error", "");
  showButtons();
  state = await player.play();
  if (changes.isLast) show(state);
}

/// Ends the music, and what sounds rings out. The next time, it ends that as well.
async function stop() {
  stoppedAt = isPlaying ? performance.now() : Number.POSITIVE_INFINITY;
  isPlaying = false;
  showButtons();
  state = await player.stop();
  if (changes.isLast) show(state);
}

/// Radio buttons that look like a row or a field of keys.
function choice(group: string, value: string, label: string, choose: () => void) {
  const input = element("input", { type: "radio", name: group, value });
  const key = element("label", {}, input, element("span", {}, label));
  input.addEventListener("change", () => {
    // Not every browser does this by itself when somebody walks through them with the arrow keys.
    key.scrollIntoView({ block: "nearest" });
    choose();
  });
  return key;
}

function check(group: string, value: string) {
  for (const input of document.querySelectorAll<HTMLInputElement>(`input[name="${group}"]`)) {
    input.checked = input.value === value;
  }
}

async function begin() {
  const { instruments, effects, notes, tempos, speeds, mostBytes, transpositions } = await player.ask<Catalog>("catalog");
  const now = () => instruments.find(({ name }) => name === state.instrument.name) ?? instruments[0];
  /// What was last chosen for each instrument.
  const melodies = new Map<string, string>();

  const melody = part<HTMLSelectElement>("melody");
  const choose = (value: string) => {
    const file = files.find(value);
    if (!file) melodies.set(state.instrument.name, value);
    change("melody", file ?? `melody ${value}`);
  };
  melody.addEventListener("change", () => choose(melody.value));
  const files = new MidiFiles({
    mostBytes,
    check: async (file) => void await player.ask({ line: "look", file }),
    choose: (file) => change("melody", file),
    leave: () => choose(melodies.get(state.instrument.name) ?? now()?.melodies[0]?.name ?? ""),
    play: (parts) => change("parts", `parts ${parts.join(" ")}`),
    // Before the engine has said what it plays, there is no list yet. It comes with the files.
    listed: () => void (listed && fillMelodies()),
  });
  function fillMelodies() {
    const all = now()?.melodies ?? [];
    const groups = [...new Set(all.map(({ group }) => group))];
    const own = now()?.takesNotes ? files.options() : [];
    melody.replaceChildren(...own, ...groups.map((group) => element("optgroup", { label: group },
      ...all.filter((one) => one.group === group).map(({ name }) => element("option", { value: name }, name)))));
    melody.value = state.melody ?? opened?.value ?? "";
  }

  const drawing = new Drawing(part("picture"), part("full"), part("span"));
  const place = new Place(part("place"), part("passed"), (seconds) => change("place", `seek ${seconds}`));
  const indicators = new Indicators(part("moves"));
  const setting = (of: string) => (key: string, value?: string) =>
    change(`${of} ${key}`, value === undefined ? `reset ${of} ${key}` : `set ${of} ${key} = ${value}`);
  const settings = new Settings("instrument", part("groups"), part("none"), notes, setting("instrument"));
  const ofEffect = new Settings("effect", part("effect-groups"), undefined, notes, setting("effect"));
  const compare = new Compare((command) => change(command.split(" ")[0] ?? "", command));
  const share = new Share({
    text: async () => (await player.ask<{ text: string }>("text")).text,
    use: async (text) => {
      state = await player.ask<State>(`load\n${text}`);
      say("error", "");
      show(state);
      return state.problems;
    },
    name: () => [state.instrument, state.effect].map((one) => one && (one.preset || one.name)).filter(Boolean).join("-"),
  });

  part("instruments").append(...instruments.map(({ name }) => choice("instrument", name, capital(name), () =>
    change("sound", `select ${name}\n`))));

  // The first preset, as the defaults of many effects change nothing.
  const apply = (effect?: Effect) => () => change("effect", effect ? `effect ${effect.name}\n${effect.presets[0]?.id ?? ""}` : "effect");
  part("effects").append(choice("effect", "", "None", apply()),
    ...effects.map((effect) => choice("effect", effect.name, capital(effect.name), apply(effect))));
  // All of them lie in one place, so that it is always as high as the highest.
  const byEffect = new Map(effects.map(({ name, presets }) => {
    const select = (id: string) => () => change("effect", `effect ${name}\n${id}`);
    const group = `preset of ${name}`;
    return [name, element("fieldset", { class: "keys-of" }, element("legend", { class: "unseen" }, `Presets of ${name}`),
      ...presets.map(({ id, name }) => choice(group, id, name, select(id))), choice(group, "", DEFAULTS, select("")))];
  }));
  part("effect-presets").append(...byEffect.values());

  for (const input of document.querySelectorAll<HTMLInputElement>("input[name=panel]")) {
    input.addEventListener("change", () => {
      for (const which of ["instrument", "effect"]) part(`panel-${which}`).hidden = which !== input.value;
    });
  }

  let listed = "";
  function list() {
    const instrument = now();
    if (!instrument || listed === instrument.name) return;
    listed = instrument.name;
    part("instrument").textContent = instrument.text;
    const select = (preset: string) => () => change("sound", `select ${instrument.name}\n${preset}`);
    const categories = [...new Set(instrument.presets.map(({ category }) => category))];
    part("presets").replaceChildren(
      element("fieldset", { class: "keys-of" }, element("legend", {}, "Defaults"), choice("preset", "", BASIC, select(""))),
      ...categories.map((category) => element("fieldset", { class: "keys-of" },
        element("legend", {}, capital(category)),
        ...instrument.presets.filter((preset) => preset.category === category)
          .map(({ id, name }) => choice("preset", id, name, select(id))))),
    );
    fillMelodies();
    drawing.rule(shown(instrument));
    const chosen = melodies.get(instrument.name);
    // A file stays, whatever plays it.
    if (chosen && !state.file && chosen !== state.melody) change("melody", `melody ${chosen}`);
  }

  const called = ({ preset }: Sounding, presets: { id: string; name: string }[], changes: number, usual: string) =>
    (presets.find(({ id }) => id === preset)?.name ?? usual) + (changes > 0 ? ", changed" : "");

  function showEffect() {
    const { effect } = state;
    const one = effects.find(({ name }) => name === effect?.name);
    check("effect", effect?.name ?? "");
    part("effect").textContent = one ? `${one.text} ${one.note}` : "The instrument is heard as it is.";
    for (const [name, presets] of byEffect) presets.classList.toggle("away", name !== effect?.name);
    if (effect) check(`preset of ${effect.name}`, effect.preset);
    compare.show(state);
    part("effect-settings").classList.toggle("away", !effect);
    const changes = effect ? ofEffect.show(effect) : 0;
    part<HTMLButtonElement>("effect-back").disabled = changes === 0;
    const preset = one?.presets.find(({ id }) => id === effect?.preset);
    part("about-effect").textContent = !one ? "" : preset?.text ?? "The effect as it is without a preset.";
    const name = effect && one ? `${capital(one.name)}: ${called(effect, one.presets, changes, DEFAULTS)}` : "None";
    // On a phone, the end of it may not fit.
    part("now-effect").textContent = effect && !state.isWith ? `Left out (${name})` : name;
  }

  show = () => {
    list();
    const instrument = now();
    const [isKit, takesNotes] = [instrument?.isKit ?? false, instrument?.takesNotes ?? true];
    // What takes no notes leaves the file to the other instruments.
    const file = takesNotes ? state.file : null;
    const preset = instrument?.presets.find(({ id }) => id === state.instrument.preset);
    check("instrument", state.instrument.name);
    check("preset", state.instrument.preset);
    melody.value = state.melody ?? opened?.value ?? "";
    files.show(file ? opened : undefined, file);
    const changes = settings.show(state.instrument);
    part("changes").textContent = changes > 0 ? `${changes} changed` : "";
    part<HTMLButtonElement>("back").disabled = changes === 0;
    const name = called(state.instrument, instrument?.presets ?? [], changes, BASIC);
    part("chosen").textContent = name;
    part("now-instrument").textContent = `${capital(state.instrument.name)}: ${name}`;
    showEffect();
    part("about").textContent = preset?.text ?? "The instrument as it is without a preset.";
    const suiting = (preset ?? instrument)?.melody;
    part("suits").textContent = suiting ? `Suits this sound: ${suiting}` : "";
    for (const control of [melody.parentElement as HTMLElement, part("placed"), tempo.part, speed.part]) sleep(control, !takesNotes);
    sleep(transposition.part, isKit || !takesNotes);
    unmoved.disabled = semitones === 0 || isKit || !takesNotes;
    part("reach").textContent = !takesNotes ? "There are no notes, so there is nothing to transpose."
      : isKit ? "Each key is another drum, so there is nothing to transpose."
      : reached(state.reach, semitones < 0);
    const played = instrument?.melodies.find(({ name }) => name === state.melody);
    const waiting = state.file && !takesNotes ? " Your MIDI file waits." : "";
    say("usual", file ? about(file, isKit) : `${played?.text ?? ""}${waiting}`);
    indicators.use(file?.uses ?? played?.uses ?? []);
    tempo.part.hidden = state.file !== null;
    speed.part.hidden = state.file === null;
    place.show(state.length, state.place, player.computed);
    void share.show();
  };

  const find = part<HTMLInputElement>("find");
  const only = part<HTMLInputElement>("only");
  for (const input of [find, only]) {
    input.addEventListener("input", () => settings.filter(find.value, only.checked));
  }
  part("back").addEventListener("click", () => {
    settings.focus();
    change("sound", `select ${state.instrument.name}\n${state.instrument.preset}`);
  });
  part("effect-back").addEventListener("click", () => {
    ofEffect.focus();
    change("effect", `effect ${state.effect?.name}\n${state.effect?.preset}`);
  });

  const [slowest, fastest] = tempos;
  const TEMPO: NumberControl = {
    name: "tempo", label: "Tempo", unit: "bpm", low: slowest, high: fastest, default: 96, isLogarithmic: false,
  };
  // A file has tempos of its own. This makes all of them slower or faster.
  const SPEED: NumberControl = {
    name: "speed", label: "Tempo", unit: "%", low: speeds[0], high: speeds[1], default: 100, isLogarithmic: false,
  };
  const volume = slider("play", VOLUME, (_, value) => {
    volume.set(value);
    player.volume = value;
  });
  const pace = (control: NumberControl) => {
    const made = slider("play", control, (_, value) => {
      made.set(Math.round(value));
      change(control.name, `${control.name} ${Math.round(value)}`);
    });
    made.set(control.default);
    return made;
  };
  const [tempo, speed] = [pace(TEMPO), pace(SPEED)];
  const [lowest, highest] = transpositions;
  const transpose: NumberControl = {
    name: "transpose", label: "Transpose", unit: "semitones",
    low: lowest, high: highest, default: 0, isLogarithmic: false, step: 1,
  };
  let semitones = transpose.default;
  const move = (value: number) => {
    semitones = Math.round(value);
    transposition.set(semitones);
    change("transpose", `transpose ${semitones}`);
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
  part("playback").append(volume.part, tempo.part, speed.part, transposition.part);

  await run(`select ${instruments[0]?.name}\n`);
  await run(`tempo ${TEMPO.default}`);
  async function useAddress() {
    const text = textOf(location.hash);
    if (text === undefined) return;
    // From here on, the address says nothing about what the sound has become.
    history.replaceState(null, "", location.pathname + location.search);
    say("link", "");
    const used = await share.use(text);
    // The panel with the reasons is far below.
    if (used === "nothing") say("link", "The link cannot be read. “Share or keep this sound” says why.");
    if (used === "some") say("link", "Some of the link does not count. “Share or keep this sound” says what.");
  }
  await useAddress();
  // The commands that the page sends by itself leave this message alone. The next action ends it.
  for (const action of ["input", "click"]) document.addEventListener(action, () => say("link", ""));
  window.addEventListener("hashchange", () => void useAddress());

  playButton.addEventListener("click", () => void play());
  stopButton.addEventListener("click", () => void stop());
  // The keyboard goes from one to the other, so a key that is held would press both in turn.
  part("transport").addEventListener("keydown", (event) => {
    if (event.repeat && event.target instanceof HTMLButtonElement) event.preventDefault();
  });
  isReady = true;
  showButtons();

  function frame(time: number) {
    drawing.draw(time, (count) => {
      const picture = player.picture(shown(now()), count);
      indicators.draw(picture?.moves ?? { held: [], pedal: 0 });
      return picture;
    });
    place.follow(player.place());
    compare.tell(player.louder, isPlaying, time);
    showButtons();
    // Between two echoes there is silence, so it is said until the end.
    const isRinging = messages.ringing !== "" ? player.isOn : player.isRinging();
    say("ringing", isRinging && time - stoppedAt > RINGING ? "It rings out. Press Stop again to silence it." : "");
    say("loud", player.isHeldDown() ? "This is very loud, so it is held down." : "");
    if (messages.missing !== "" && time - missingAt > SHORTLY) say("missing", "");
    requestAnimationFrame(frame);
  }
  requestAnimationFrame(frame);

  // This takes a moment, so the page is there before it. A slow device needs seconds, and until then the
  // engine hears nothing else.
  const waiting = setTimeout(() => say("slow", "The engine is still getting ready. What you choose comes in a moment."), SOON);
  try {
    await player.ask("prepare");
  } catch (error) {
    say("error", capital(String(error)));
  }
  clearTimeout(waiting);
  say("slow", "");
}

begin().catch((error) => say("failure", `The page cannot start. (${error instanceof Error ? error.message : error})`));
