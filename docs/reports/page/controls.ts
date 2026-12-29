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
  const slide = element("input", {
    type: "range", min: 0, max: STEPS, step: 1, "aria-label": `${control.label}, slider`,
  });
  // The slider stays where it was put. At the place of the rounded value, it would never leave it
  // in the small steps of the arrow keys.
  let slidTo: number | undefined;
  slide.addEventListener("input", () => {
    slidTo = rounded(valueAt(Number(slide.value) / STEPS, range, control.isLogarithmic));
    change(control, slidTo);
  });
  input.addEventListener("change", () => {
    const value = input.valueAsNumber;
    // What is no number goes back to what it was.
    change(control, Number.isFinite(value) ? Math.max(control.low, Math.min(control.high, value)) : last);
  });
  return {
    part: element("div", { class: "control" },
      element("label", { for: name }, control.label),
      element("span", { class: "number" }, input, element("span", { class: "unit" }, control.unit)), slide),
    set: (value) => {
      last = value;
      input.value = String(value);
      if (value !== slidTo) slide.value = String(Math.round(STEPS * share(value, range, control.isLogarithmic)));
      slide.setAttribute("aria-valuetext", `${value} ${control.unit}`.trim());
    },
  };
}
