/// A panel with everything that can be changed about an instrument or an effect. It is built from what the engine says about its
/// settings and parameters, and knows none of them by name.

import { button, element, track } from "../../../docs/reports/page/controls.ts";
import type { Amount, Control, Numbers, Sounding, Value } from "./messages.ts";
import { capital } from "./parts.ts";

/// Short forms of the units of the engine. All others are written as they are.
const UNITS: Record<string, string> = {
  hertz: "Hz", decibels: "dB", seconds: "s", degrees: "°", ratio: "", "plain number": "",
};
const BEATS = "quarter notes";
const SILENCE = "silence";
/// Where a slider ends that goes down to silence, in decibels below its upper end.
const DEPTH = 72;
const STEPS = 400;

/// Changes one value, or lets it go back if there is none. Both are given as in the text form.
export type Change = (key: string, value?: string) => void;

interface Row {
  part: HTMLElement;
  control: Control;
  /// Its place in the state.
  index: number;
  show: (present: Value, preset: Value) => void;
}

interface Group {
  part: HTMLDetailsElement;
  count: HTMLElement;
  rows: Row[];
  /// Chooses one of several, for the rows that have more than one.
  place: HTMLSelectElement | undefined;
}

const isSame = (one: Value, other: Value) => JSON.stringify(one) === JSON.stringify(other);

/// A number with as many digits as a person reads.
const digits = (value: number) => String(Number(value.toPrecision(5)));

/// A value with its unit, for people.
function written(value: Value, notes: [string, number][]): string {
  if (Array.isArray(value)) {
    const [number, unit] = value;
    if (number === null) return SILENCE;
    const note = unit === BEATS ? notes.find(([, length]) => length === number) : undefined;
    return note ? `${note[0]} note` : `${digits(number)} ${UNITS[unit] ?? unit}`.trim();
  }
  if (typeof value === "boolean") return value ? "on" : "off";
  return value === null || value === "" ? "nothing" : String(value);
}

export class Settings {
  readonly #place: HTMLElement;
  /// Says that nothing fits what somebody looks for.
  readonly #none: HTMLElement | undefined;
  readonly #change: Change;
  readonly #notes: [string, number][];
  /// Begins the ids of its parts in the page.
  readonly #id: string;
  #groups: Group[] = [];
  #state: Sounding | undefined;
  /// The controls for which the panel was built.
  #built = "";
  #find = "";
  #isOnlyChanged = false;

  constructor(id: string, place: HTMLElement, none: HTMLElement | undefined, notes: [string, number][], change: Change) {
    this.#id = id;
    this.#place = place;
    this.#none = none;
    this.#notes = notes;
    this.#change = change;
  }

  /// For a button that goes to sleep when all is back. The keyboard would start again at the top of the page.
  focus() {
    this.#place.querySelector<HTMLElement>(".group:not([hidden]) > summary")?.focus();
  }

  /// Shows a state, and says how many values differ from the preset.
  show(state: Sounding): number {
    // How many there are of something may change while its number is dragged. That needs no other rows.
    const kinds = state.controls.map((control) => ({ ...control, count: control.count !== null }));
    const controls = state.name + JSON.stringify(kinds);
    const isOther = controls !== this.#built;
    const isOtherPreset = state.preset !== this.#state?.preset;
    this.#state = state;
    if (isOther) {
      this.#built = controls;
      this.#build(state);
    }
    this.#fill();
    if (isOther || isOtherPreset) this.#filter();
    return state.values.flat().filter(([present, preset]) => !isSame(present, preset)).length;
  }

  filter(find: string, isOnlyChanged: boolean) {
    this.#find = find.trim().toLowerCase();
    this.#isOnlyChanged = isOnlyChanged;
    this.#filter();
  }

  #build(state: Sounding) {
    const wasOpen = new Set(this.#groups.filter(({ part }) => part.open).map(({ part }) => part.dataset.heading));
    const places = new Map(this.#groups.map(({ part, place }) => [part.dataset.heading, place?.selectedIndex ?? 0]));
    const headings = [...new Set(state.controls.map(({ heading }) => heading))];
    this.#groups = headings.map((heading) => {
      const rows = [...state.controls.entries()].filter(([, control]) => control.heading === heading)
        .map(([index, control]) => this.#row(index, control));
      const id = `${this.#id}-place-${headings.indexOf(heading)}`;
      const place = rows.some(({ control }) => control.count !== null) ? element("select", { id }) : undefined;
      const count = element("span", { class: "count" });
      const controls = element("div", { class: "rows" }, ...rows.map(({ part }) => part));
      const part = element("details", { class: "group", "data-heading": heading },
        element("summary", {}, element("span", {}, heading), " ", count));
      if (place) {
        // The rest of the choices come with the values.
        const last = places.get(heading) ?? 0;
        place.append(...Array.from({ length: last + 1 }, () => element("option")));
        place.selectedIndex = last;
        place.addEventListener("change", () => this.#fill());
        part.append(element("div", { class: "which" }, element("label", { for: id }, "Which one"), place));
      }
      part.append(controls);
      part.open = wasOpen.has(heading);
      return { part, count, rows, place };
    });
    this.#place.replaceChildren(...this.#groups.map(({ part }) => part));
  }

  #differs(index: number, place?: number): boolean {
    const values = this.#state?.values[index] ?? [];
    return values.some(([present, preset], at) => (place === undefined || at === place) && !isSame(present, preset));
  }

  #fill() {
    const { values = [] } = this.#state ?? {};
    for (const { count, rows, place } of this.#groups) {
      const all = rows.flatMap(({ index }) => values[index] ?? []);
      const differing = all.filter(([present, preset]) => !isSame(present, preset)).length;
      count.textContent = differing > 0 ? `${differing} changed` : "";
      if (place) {
        const several = Math.max(...rows.map(({ index }) => values[index]?.length ?? 0));
        if (place.selectedIndex >= several) place.selectedIndex = several - 1;
        while (place.options.length > several) place.options[several]?.remove();
        while (place.options.length < several) place.append(element("option"));
      }
      // Named after what they are: the first of the choices, such as the wave of an oscillator.
      const naming = rows.find(({ control }) => control.count !== null && control.choices);
      for (const [at, option] of [...(place?.options ?? [])].entries()) {
        const name = naming ? `: ${values[naming.index]?.[at]?.[0]}` : "";
        const isChanged = rows.some(({ control, index }) => control.count !== null && this.#differs(index, at));
        option.textContent = `${at + 1}${name}${isChanged ? ", changed" : ""}`;
      }
      for (const { part, control, index, show } of rows) {
        const pair = values[index]?.[control.count === null ? 0 : (place?.selectedIndex ?? 0)];
        // There can be fewer of some things than of others in the same group.
        part.classList.toggle("absent", pair === undefined);
        if (pair) show(...pair);
      }
    }
  }

  /// Hides what is not asked for. A change of a value does not, so that no row vanishes under a finger
  /// when its value goes back.
  #filter() {
    const isAll = this.#find === "" && !this.#isOnlyChanged;
    for (const { part, rows } of this.#groups) {
      let seen = 0;
      for (const { part: row, control, index } of rows) {
        const words = `${control.name} ${control.text} ${control.heading}`.toLowerCase();
        row.hidden = !(words.includes(this.#find) && (!this.#isOnlyChanged || this.#differs(index)));
        if (!row.hidden) seen += 1;
      }
      part.hidden = seen === 0;
      if (!isAll && seen > 0) part.open = true;
    }
    if (this.#none) this.#none.hidden = this.#groups.some(({ part }) => !part.hidden);
  }

  #row(index: number, control: Control): Row {
    const notes = this.#notes;
    const id = `${this.#id}-value-${index}`;
    const place = () => {
      const group = this.#groups.find(({ rows }) => rows.some((row) => row.index === index));
      return group?.place?.selectedIndex ?? 0;
    };
    const key = () => (control.count === null ? control.name : `${control.name} ${place() + 1}`);
    const { parts, show } = editor(id, control, notes, (value) => this.#change(key(), value));
    const back = button("Back", () => {
      // The button vanishes, and the keyboard would start again at the top of the page.
      const fields = [...part.querySelectorAll<HTMLElement>("input, select")];
      fields.find((field) => getComputedStyle(field).visibility === "visible")?.focus();
      this.#change(key());
    });
    back.className = "back";
    const part = element("div", { class: "row", role: "group", "aria-labelledby": `${id}-name` },
      element("label", { for: id, id: `${id}-name` }, capital(control.name)), back, ...parts,
      element("p", { class: "note", id: `${id}-text` }, control.text));
    part.querySelector(`#${id}`)?.setAttribute("aria-describedby", `${id}-text`);
    return {
      part, control, index,
      show(present, preset) {
        show(present);
        const differs = !isSame(present, preset);
        part.classList.toggle("differs", differs);
        const words = `Back to ${written(preset, notes)}`;
        back.title = words;
        back.setAttribute("aria-label", `${capital(control.name)}: ${words.toLowerCase()}`);
      },
    };
  }
}

interface Editor {
  parts: HTMLElement[];
  show: (value: Value) => void;
}

/// What changes a value of this kind.
function editor(id: string, control: Control, notes: [string, number][], change: (value: string) => void): Editor {
  const { units, whole, choices, isSwitch, list } = control;
  if (choices) {
    const select = element("select", { id }, ...choices.map((choice) => element("option", { value: choice }, choice)));
    select.addEventListener("change", () => change(select.value));
    return { parts: [select], show: (value) => { select.value = String(value); } };
  }
  if (isSwitch) {
    const input = element("input", { id, type: "checkbox" });
    input.addEventListener("change", () => change(input.checked ? "on" : "off"));
    return { parts: [input], show: (value) => { input.checked = value === true; } };
  }
  if (list !== undefined) {
    const input = element("input", { id, type: "text", class: "list", placeholder: "1, 0.5, 0.25", title: list });
    input.addEventListener("change", () => change(input.value));
    return { parts: [input], show: (value) => { input.value = String(value ?? ""); } };
  }
  if (whole) {
    const [low, high] = whole;
    const { parts, show } = numberEditor(id, { unit: "", low, high, isLogarithmic: false, step: 1 }, change);
    return { parts, show: (value) => show([Number(value), ""]) };
  }
  const [own, other] = units ?? [];
  if (!own) return { parts: [], show: () => {} };
  const seconds = numberEditor(id, own, change);
  if (other?.unit !== BEATS) {
    return { parts: seconds.parts, show: (value) => seconds.show(value as Amount) };
  }

  // This can also follow the tempo, as the length of a note.
  const length = element("select", { "aria-label": `${control.name}, as the length of a note` });
  length.addEventListener("change", () => change(`${length.value} ${BEATS}`));
  const possible = notes.filter(([, beats]) => beats >= (other.low ?? 0) && beats <= other.high);
  const follows = element("input", { type: "checkbox" });
  follows.addEventListener("change", () => {
    const usual = possible.find(([name]) => name === "1/8") ?? possible[0];
    change(follows.checked && usual ? `${usual[1]} ${BEATS}` : `${last} ${own.unit}`);
  });
  let last = own.isLogarithmic ? Number(Math.sqrt((own.low ?? 0) * own.high).toPrecision(2)) : own.high / 2;
  return {
    parts: [...seconds.parts, element("label", { class: "follows" }, follows, " Follows the tempo"), length],
    show(value) {
      const [number, unit] = value as Amount;
      const isFollowing = unit === BEATS;
      follows.checked = isFollowing;
      length.classList.toggle("idle", !isFollowing);
      for (const part of seconds.parts) part.classList.toggle("idle", isFollowing);
      if (isFollowing) {
        const known = possible.map(([name, beats]) => element("option", { value: beats }, `${name} note`));
        const isKnown = possible.some(([, beats]) => beats === number);
        if (!isKnown) known.push(element("option", { value: number ?? 0 }, `${digits(number ?? 0)} beats`));
        length.replaceChildren(...known);
        length.value = String(number);
      } else {
        last = number ?? last;
        seconds.show(value as Amount);
      }
    },
  };
}

function numberEditor(id: string, numbers: Numbers, change: (value: string) => void) {
  const { unit, high, isLogarithmic, step } = numbers;
  const goesToSilence = numbers.low === null;
  const low = numbers.low ?? high - DEPTH;
  const range: [number, number] = [low, high];
  const say = (value: string) => change(`${value} ${value === SILENCE ? "" : unit}`.trim());
  const near = (value: number) => {
    if (step !== null && step > 0) return Number((Math.round(value / step) * step).toPrecision(6));
    if (isLogarithmic) return Number(value.toPrecision(3));
    return Number(value.toFixed(Math.max(0, Math.round(-Math.log10((high - low) / STEPS)))));
  };
  const rounded = (value: number) => Math.max(low, Math.min(high, near(value)));
  const input = element("input", { id, type: "text", inputmode: "decimal", autocomplete: "off" });
  const steps = step === null ? STEPS : Math.min(STEPS, Math.round((high - low) / step));
  const slide = track({ range, isLogarithmic, steps, rounded }, (value) => {
    // Where there is silence, it is at the lower end.
    const slid = goesToSilence && value <= low ? null : value;
    show([slid, unit]);
    say(slid === null ? SILENCE : String(slid));
  });
  slide.part.setAttribute("aria-labelledby", `${id}-name`);
  let shown: number | null = null;
  const show = ([value]: Amount) => {
    shown = value;
    if (document.activeElement !== input || !input.dataset.typing) input.value = value === null ? SILENCE : digits(value);
    slide.set(value ?? low);
    slide.part.setAttribute("aria-valuetext", value === null ? SILENCE : `${digits(value)} ${UNITS[unit] ?? unit}`.trim());
  };
  input.addEventListener("input", () => { input.dataset.typing = "yes"; });
  const finish = () => {
    if (!input.dataset.typing) return;
    delete input.dataset.typing;
    const typed = input.value.trim().replace(",", ".").replace("−", "-");
    // What the engine refuses comes back as it was.
    show([shown, unit]);
    if (typed !== "") say(typed);
  };
  input.addEventListener("change", finish);
  input.addEventListener("blur", finish);
  const field = element("span", { class: "number" }, input, element("span", { class: "unit" }, UNITS[unit] ?? unit));
  return { parts: [field, slide.part], show };
}
