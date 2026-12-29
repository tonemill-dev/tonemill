/// The controls with which a reader changes what a graph shows or what a player plays.

import type { ChoiceControl, Control, NumberControl, Values } from "./data.ts";
import { defaults } from "./data.ts";
import { share, valueAt } from "./scale.ts";

export function element<K extends keyof HTMLElementTagNameMap>(
  name: K,
  properties: Partial<Record<string, string | number | boolean>> = {},
  ...children: (Node | string)[]
): HTMLElementTagNameMap[K] {
  const made = document.createElement(name);
  for (const [key, value] of Object.entries(properties)) {
    if (value === undefined || value === false) continue;
    made.setAttribute(key, value === true ? "" : String(value));
  }
  made.append(...children);
  return made;
}

export function button(text: string, action: () => void) {
  const made = element("button", { type: "button" }, text);
  made.addEventListener("click", action);
  return made;
}

/// All controls in one part, their values, and a button that goes back to the first ones. `id` begins
/// the names of their parts in the page.
export function fillControls(id: string, controls: Control[], changed: () => void) {
  const first = defaults(controls);
  const values: Values = { ...first };
  const setters: (() => void)[] = [];
  const part = element("div", { class: "controls" });
  const back = button("Back to the settings of the text", () => {
    Object.assign(values, first);
    show();
    changed();
  });

  function show() {
    for (const set of setters) set();
    back.disabled = Object.entries(first).every(([name, value]) => values[name] === value);
  }
  function change(control: Control, value: string | number) {
    values[control.name] = value;
    show();
    changed();
  }

  for (const control of controls) {
    const made = "choices" in control ? choice(id, control, change) : slider(id, control, change);
    const isIdle = () => {
      const [other, choices] = control.needs ?? [];
      return other !== undefined && values[other] !== undefined && !choices?.includes(String(values[other]));
    };
    setters.push(() => {
      made.set(values[control.name] as never);
      for (const input of made.part.querySelectorAll<HTMLInputElement>("input, select")) input.disabled = isIdle();
      made.part.classList.toggle("idle", isIdle());
    });
    part.append(made.part);
  }
  show();
  return { part, values, back };
}

interface Part<T> {
  part: HTMLElement;
  set: (value: T) => void;
}

function choice(id: string, control: ChoiceControl, change: (control: Control, value: string) => void): Part<string> {
  const name = `${id}-${control.name}`;
  const select = element("select", { id: name },
    ...control.choices.map((choice) => element("option", { value: choice }, choice)));
  select.addEventListener("change", () => change(control, select.value));
  return {
    part: element("div", { class: "control" }, element("label", { for: name }, control.label), select),
    set: (value) => {
      select.value = value;
    },
  };
}

/// A slider between two values, with so many steps on its way.
export function track(
  { range, isLogarithmic, steps, rounded }:
    { range: [number, number]; isLogarithmic: boolean; steps: number; rounded: (value: number) => number },
  change: (value: number) => void,
): Part<number> {
  const input = element("input", { type: "range", min: 0, max: steps, step: 1 });
  // It stays where it was put. At the place of the rounded value, it would never leave it in the small
  // steps of the arrow keys.
  let put: number | undefined;
  input.addEventListener("input", () => {
    put = rounded(valueAt(Number(input.value) / steps, range, isLogarithmic));
    change(put);
  });
  return {
    part: input,
    set: (value) => {
      if (value === put) return;
      put = undefined;
      input.value = String(Math.round(steps * share(value, range, isLogarithmic)));
    },
  };
}

export function slider(id: string, control: NumberControl, change: (control: Control, value: number) => void): Part<number> {
  const STEPS = control.step ? (control.high - control.low) / control.step : 400;
  const name = `${id}-${control.name}`;
  const range: [number, number] = [control.low, control.high];
  // As many digits as tell one step from the next.
  const digits = Math.max(0, Math.round(-Math.log10((control.high - control.low) / STEPS)));
  const rounded = (value: number) => {
    const short = control.isLogarithmic ? value.toPrecision(value >= 100 ? 3 : 2) : value.toFixed(digits);
    return Math.max(control.low, Math.min(control.high, Number(short)));
  };
  let last = control.default;
  const input = element("input", {
    id: name, type: "number", step: control.step ?? "any", min: control.low, max: control.high, inputmode: "decimal",
  });
  const slide = track({ range, isLogarithmic: control.isLogarithmic, steps: STEPS, rounded }, (value) =>
    change(control, value));
  slide.part.setAttribute("aria-label", `${control.label}, slider`);
  input.addEventListener("change", () => {
    const value = input.valueAsNumber;
    // What is no number goes back to what it was.
    change(control, Number.isFinite(value) ? Math.max(control.low, Math.min(control.high, value)) : last);
  });
  return {
    part: element("div", { class: "control" },
      element("label", { for: name }, control.label),
      element("span", { class: "number" }, input, element("span", { class: "unit" }, control.unit)), slide.part),
    set: (value) => {
      last = value;
      input.value = String(value);
      slide.set(value);
      slide.part.setAttribute("aria-valuetext", `${value} ${control.unit}`.trim());
    },
  };
}
