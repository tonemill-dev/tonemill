/// The MIDI files that somebody opens: from a button or dropped on the page, in the list of melodies, with
/// their parts, until they are removed.
///
/// They come from strangers. The engine checks each one, and the page shows their names as text only.

import { button, element } from "../../../docs/reports/page/controls.ts";
import type { MidiPart, OpenedFile } from "./messages.ts";
import { part } from "./parts.ts";
import { allKept, forget, isKept, keep, type Kept } from "./store.ts";

/// The most files in the list. All of them are in memory.
const MOST = 100;
/// The longest name that is kept, in characters.
const LONGEST_NAME = 100;
/// How long somebody waits for a file before the page says that it reads it, in milliseconds.
const SOON = 500;
const PRIVATE = "MIDI files stay in this browser and are never sent anywhere.";

/// A file in the list. Its value is the one of its line there.
export interface MidiFile extends Kept {
  value: string;
  /// The key with which the browser keeps it, once it does, or nothing if it did not.
  key: Promise<IDBValidKey | undefined>;
}

function notKept(error: unknown): undefined {
  console.warn(error);
}

function isSame(one: Kept, other: Kept): boolean {
  return one.name === other.name && one.bytes.length === other.bytes.length
    && one.bytes.every((byte, at) => byte === other.bytes[at]);
}

/// How the list calls a file.
export function shownName(name: string): string {
  const short = name.replace(/\.(midi?|kar)$/i, "").trim();
  return (short || name || "Without a name").slice(0, LONGEST_NAME);
}

/// Names that differ: those that are there already have a number behind them.
export function apart(names: string[]): string[] {
  const taken = new Set<string>();
  return names.map((name) => {
    let shown = name;
    for (let count = 2; taken.has(shown); count += 1) shown = `${name} (${count})`;
    taken.add(shown);
    return shown;
  });
}

/// What tells a part from the others of its file.
export function partName({ name, track, channel, isDrums, notes }: MidiPart, all: MidiPart[]): string {
  const isAlone = all.filter((other) => other.track === track).length === 1;
  const places = [
    ...(name ? [] : [`Track ${track}`]),
    ...(isAlone ? [] : [`channel ${channel}`]),
    ...(isDrums ? ["drums"] : []),
    notes === 1 ? "1 note" : `${notes} notes`,
  ];
  return [...(name ? [name] : []), ...places].join(", ");
}

/// What the page says about a file while it is chosen.
export function about({ isDamaged, parts }: OpenedFile, isKit: boolean): string {
  const played = parts.filter(({ isChosen }) => isChosen);
  if (played.length === 0) {
    const fits = parts.some(({ isDrums }) => isDrums === isKit);
    if (fits) return "No part of this file is chosen, so it is silent.";
    return isKit
      ? "This file has no part for drums. With “Parts” you can let the kit play the others."
      : "This file has only a part for drums. With “Parts” you can hear it all the same.";
  }
  const notes = played.reduce((sum, part) => sum + part.notes, 0);
  const all = parts.length === 1 ? "" : ` in ${played.length} of ${parts.length} parts`;
  const damaged = isDamaged ? "This file is damaged or cut off, and plays as far as it can be read. " : "";
  return `${damaged}${damaged ? "It has" : "Your file, with"} ${notes === 1 ? "1 note" : `${notes} notes`}${all}.`;
}

interface Page {
  /// The largest file that the engine reads, in bytes.
  mostBytes: number;
  /// Says why the engine cannot play a file, by an error.
  check: (bytes: Uint8Array<ArrayBuffer>) => Promise<void>;
  choose: (file: MidiFile) => void;
  /// Plays something else than this file, if it is chosen.
  leave: (file: MidiFile) => void;
  /// Plays only these parts.
  play: (parts: number[]) => void;
  /// The list of files is another one.
  listed: () => void;
}

export class MidiFiles {
  readonly #page: Page;
  readonly #parts = part("parts");
  readonly #choice = part<HTMLButtonElement>("choose-parts");
  readonly #remove = part<HTMLButtonElement>("remove");
  #files: MidiFile[] = [];
  /// What the browser has from earlier visits, by the files in the list. Nothing is kept before this is
  /// known, so that a file that was there already has only one copy, which is on the disk.
  readonly #earlier: Promise<WeakMap<MidiFile, IDBValidKey>>;
  /// Those that somebody removes before that. They stay away when the browser finds them.
  #removed: MidiFile[] | undefined = [];
  #count = 0;
  /// How often something was said.
  #said = 0;
  /// The one that is chosen.
  #present: MidiFile | undefined;
  /// The parts that the panel shows.
  #shown = "";

  constructor(page: Page) {
    this.#page = page;
    const input = part<HTMLInputElement>("midi");
    part("open-midi").addEventListener("click", () => input.click());
    input.addEventListener("change", () => {
      const files = [...(input.files ?? [])];
      input.value = "";
      void this.add(files);
    });
    this.#remove.addEventListener("click", () => void this.#removePresent());
    this.#takeDrops();
    this.#say(PRIVATE);
    this.#earlier = this.#bringBack();
  }

  /// The files as lines of the list of melodies.
  options(): HTMLOptGroupElement[] {
    if (this.#files.length === 0) return [];
    const names = this.#names();
    const options = this.#files.map(({ value }, index) => element("option", { value }, names[index] ?? ""));
    return [element("optgroup", { label: "Your MIDI files" }, ...options)];
  }

  /// How the list calls its files.
  #names(): string[] {
    return apart(this.#files.map(({ name }) => shownName(name)));
  }

  /// Of a file that is in the list.
  #nameOf(file: MidiFile): string {
    return this.#names()[this.#files.indexOf(file)] ?? shownName(file.name);
  }

  /// The file with this value in the list.
  find(value: string): MidiFile | undefined {
    return this.#files.find((file) => file.value === value);
  }

  /// Checks files, puts them into the list, and chooses the first good one. The browser keeps them behind
  /// that, so none of them waits for the disk.
  async add(files: File[]) {
    const [added, problems]: [MidiFile[], string[]] = [[], []];
    const quoted = (names: string[]) => names.map((name) => `“${name}”`).join(", ");
    // The engine may still be getting ready.
    const reading = quoted(files.map(({ name }) => shownName(name)));
    const waiting = setTimeout(() => this.#say(`Reading ${reading}…`), SOON);
    for (const file of files) {
      try {
        const read = await this.#read(file);
        added.push(read);
        if (added.length > 1) continue;
        // The others need not be read before it plays.
        this.#page.listed();
        this.#page.choose(read);
      } catch (error) {
        problems.push(`“${shownName(file.name)}”: ${error instanceof Error ? error.message : error}`);
      }
    }
    clearTimeout(waiting);
    this.#say(problems.length > 0 ? problems.join(" ") : PRIVATE, problems.length > 0);
    if (added.length === 0) return;
    this.#page.listed();
    const said = this.#said;
    const keys = await Promise.all(added.map(({ key }) => key));
    // One that has been removed since is no loss.
    const lost = added.filter((file, index) => keys[index] === undefined && this.#files.includes(file));
    if (lost.length > 0) {
      const names = quoted(lost.map((file) => this.#nameOf(file)));
      problems.push(`This browser did not let the page keep ${names}. You can play it until you close the page.`);
      this.#say(problems.join(" "), true);
    } else if (problems.length === 0 && said === this.#said) {
      // Unless something else has been said since.
      this.#say("Kept in this browser until you remove it, and never sent anywhere.");
    }
  }

  /// Shows what is chosen, a file or not.
  show(present: MidiFile | undefined, opened: OpenedFile | null) {
    this.#present = present;
    this.#remove.disabled = !present;
    const parts = opened?.parts ?? [];
    this.#choice.disabled = parts.length < 2;
    // It can be open while somebody chooses an instrument with the keyboard.
    if (this.#choice.disabled && this.#parts.matches(":popover-open")) this.#parts.hidePopover();
    const count = parts.filter(({ isChosen }) => isChosen).length;
    this.#choice.textContent = parts.length < 2 ? "Parts" : `Parts: ${count} of ${parts.length}`;
    const names = parts.map((one) => partName(one, parts));
    const shown = JSON.stringify(names);
    // The boxes stay while one of them has the focus.
    if (shown !== this.#shown) {
      this.#shown = shown;
      const boxes = names.map((name, index) => {
        const box = element("input", { type: "checkbox", value: index });
        box.addEventListener("change", () => this.#play());
        return element("li", {}, element("label", {}, box, element("span", {}, name)));
      });
      const all = (isChosen: boolean) => () => {
        for (const box of this.#boxes()) box.checked = isChosen;
        this.#play();
      };
      this.#parts.querySelector("ul")?.replaceChildren(...boxes);
      this.#parts.querySelector(".tools")?.replaceChildren(button("All", all(true)), button("None", all(false)));
    }
    for (const [index, box] of this.#boxes().entries()) box.checked = parts[index]?.isChosen ?? false;
  }

  #boxes(): HTMLInputElement[] {
    return [...this.#parts.querySelectorAll<HTMLInputElement>("li input")];
  }

  #play() {
    this.#page.play(this.#boxes().flatMap((box, index) => (box.checked ? [index] : [])));
  }

  async #read(file: File): Promise<MidiFile> {
    if (file.size > this.#page.mostBytes) {
      throw new Error(`Files of more than ${this.#page.mostBytes / 1e6} MB are too large.`);
    }
    const buffer = await file.arrayBuffer().catch(() => {
      throw new Error("This cannot be read as a file.");
    });
    const bytes = new Uint8Array(buffer);
    await this.#page.check(bytes);
    const name = file.name.slice(-LONGEST_NAME);
    const kept: Kept = { name, bytes };
    const same = this.#files.find((other) => isSame(other, kept));
    if (same) {
      // Another window of this page may have removed it since.
      same.key = same.key.then(async (key) => (key !== undefined && await isKept(key) ? key : keep(kept)))
        .catch(notKept);
      return same;
    }
    if (this.#files.length >= MOST) throw new Error(`There are ${MOST} files already. Remove one of them first.`);
    const key = this.#earlier.then((earlier) => earlier.get(listed) ?? keep(kept)).catch(notKept);
    const listed: MidiFile = this.#numbered(kept, key);
    this.#files.push(listed);
    return listed;
  }

  #numbered(file: Kept, key: MidiFile["key"]): MidiFile {
    this.#count += 1;
    return { ...file, value: `file ${this.#count}`, key };
  }

  async #bringBack(): Promise<WeakMap<MidiFile, IDBValidKey>> {
    const earlier = new WeakMap<MidiFile, IDBValidKey>();
    try {
      const others: MidiFile[] = [];
      for (const [key, file] of await allKept()) {
        // Somebody may have opened it again in this moment.
        let listed = [...this.#files, ...others, ...(this.#removed ?? [])].find((other) => isSame(other, file));
        if (!listed) {
          listed = this.#numbered(file, Promise.resolve(key));
          others.push(listed);
        }
        // Or in two windows of this page, before.
        if (earlier.has(listed)) void forget(key).catch(console.warn);
        else earlier.set(listed, key);
      }
      this.#files.unshift(...others);
    } catch (error) {
      // Somebody who opens a file is told.
      console.warn(error);
    }
    this.#removed = undefined;
    if (this.#files.length > 0) this.#page.listed();
    return earlier;
  }

  async #removePresent() {
    const file = this.#present;
    if (!file) return;
    const name = this.#nameOf(file);
    this.#files = this.#files.filter((other) => other !== file);
    this.#removed?.push(file);
    this.#page.leave(file);
    this.#page.listed();
    // The button goes to sleep, and the keyboard would start again at the top of the page.
    part("melody").focus();
    this.#say(`“${name}” is removed.`);
    const key = await file.key;
    if (key === undefined) return;
    try {
      // This comes first, as somebody may close the page while it looks for other copies.
      await forget(key);
    } catch (error) {
      this.#say(`“${name}” cannot be removed for good, and comes back with the page. (${error})`, true);
      return;
    }
    await this.#forgetCopies(file).catch(console.warn);
  }

  /// Another window of this page may have kept a copy of its own.
  async #forgetCopies(file: Kept) {
    const copies = (await allKept()).filter(([, kept]) => isSame(kept, file));
    // Somebody may have opened it again since.
    const again = await this.#files.find((other) => isSame(other, file))?.key;
    for (const [key] of copies) if (key !== again) await forget(key);
  }

  #takeDrops() {
    const isFiles = (event: DragEvent) => event.dataTransfer?.types.includes("Files") ?? false;
    const mark = (isOver: boolean) => document.body.classList.toggle("dropping", isOver);
    document.addEventListener("dragover", (event) => {
      if (!isFiles(event)) return;
      event.preventDefault();
      mark(true);
    });
    document.addEventListener("dragleave", (event) => {
      if (!event.relatedTarget) mark(false);
    });
    document.addEventListener("drop", (event) => {
      mark(false);
      if (!isFiles(event)) return;
      // The browser would go to the file, away from the page.
      event.preventDefault();
      void this.add([...(event.dataTransfer?.files ?? [])]);
    });
  }

  #say(text: string, isWrong = false) {
    this.#said += 1;
    const line = part("filed");
    line.textContent = text;
    line.classList.toggle("wrong", isWrong);
    line.scrollTop = 0;
  }
}
