/// The sound as text: out to the clipboard, a file or a link, and in again.
///
/// What comes in is from strangers. The engine reads it and says what it does not understand, and the
/// page shows all of that as text only.

import { element } from "../../../docs/reports/page/controls.ts";

/// The longest text that is read, in characters. The engine has the same bound in bytes.
const LONGEST = 64 * 1024;
/// The longest link that all usual programs still pass on.
const LONGEST_LINK = 8000;
const NAME = "settings";

/// A link to this page that has the text in it, or nothing if it would be too long.
export function linkTo(text: string, page: string): string | undefined {
  const lines = text.split("\n").filter((line) => line !== "" && !line.startsWith("#"));
  const link = `${page.split("#")[0]}#${new URLSearchParams([[NAME, lines.join("\n")]])}`;
  return link.length <= LONGEST_LINK ? link : undefined;
}

/// The text in the address of the page, if there is one.
export function textOf(hash: string): string | undefined {
  return new URLSearchParams(hash.replace(/^#/, "")).get(NAME) ?? undefined;
}

function part<T extends HTMLElement>(id: string): T {
  return document.getElementById(id) as T;
}

interface Sound {
  text: () => Promise<string>;
  /// Takes the sound of a text, and gives what of it does not count.
  use: (text: string) => Promise<string[]>;
  /// A name for the file.
  name: () => string;
}

export class Share {
  readonly #area = part<HTMLTextAreaElement>("text");
  readonly #use = part<HTMLButtonElement>("use");
  readonly #panel = part<HTMLDetailsElement>("share");
  readonly #sound: Sound;
  /// The text of the sound. A browser lets a page copy only at once after a click, without asking the
  /// engine first.
  #latest = "";
  /// Whether somebody wrote into the text and has not used it yet.
  #isEdited = false;

  constructor(sound: Sound) {
    this.#sound = sound;
    this.#panel.addEventListener("toggle", () => this.show());
    this.#area.addEventListener("input", () => this.#edited(true));
    this.#use.addEventListener("click", () => this.use(this.#area.value));
    part("copy").addEventListener("click", () => this.#copy(this.#area.value, "The text is copied."));
    part("link").addEventListener("click", () => {
      const link = linkTo(this.#latest, location.href);
      if (link) void this.#copy(link, "The link is copied.");
      else this.#say("This sound is too long for a link. Send the text or the file.");
    });
    part("save").addEventListener("click", () => {
      const address = URL.createObjectURL(new Blob([this.#area.value], { type: "text/plain" }));
      element("a", { href: address, download: `${sound.name()}.txt` }).click();
      setTimeout(() => URL.revokeObjectURL(address), 10_000);
    });
    const file = part<HTMLInputElement>("file");
    part("open").addEventListener("click", () => file.click());
    file.addEventListener("change", async () => {
      const [chosen] = file.files ?? [];
      file.value = "";
      if (!chosen) return;
      if (chosen.size > LONGEST) this.#say("The file is too long to be one of these texts.");
      else await this.use(await chosen.text());
    });
  }

  /// Shows the text of the sound, unless somebody is writing there.
  async show() {
    if (!this.#panel.open) return;
    this.#latest = await this.#sound.text();
    if (!this.#isEdited) this.#area.value = this.#latest;
  }

  /// Says how much of the text is in use.
  async use(text: string): Promise<"all" | "some" | "nothing"> {
    const problems = part("problems");
    let used: "all" | "some" | "nothing" = "nothing";
    try {
      const told = await this.#sound.use(text);
      problems.replaceChildren(...told.map((problem) => element("li", {}, problem)));
      used = told.length > 0 ? "some" : "all";
      this.#say(told.length > 0 ? "The sound is in use, except for this:" : "The sound is in use.");
      this.#edited(false);
      await this.show();
    } catch (error) {
      problems.replaceChildren();
      this.#say(error instanceof Error ? error.message : String(error));
      this.#area.value = text.slice(0, LONGEST);
      this.#edited(true);
      this.#panel.open = true;
    }
    if (problems.childElementCount > 0) this.#panel.open = true;
    return used;
  }

  #edited(isEdited: boolean) {
    this.#isEdited = isEdited;
    this.#use.disabled = !isEdited;
  }

  async #copy(text: string, done: string) {
    try {
      await navigator.clipboard.writeText(text);
      this.#say(done);
    } catch {
      // Browsers have a clipboard only for pages with a safe address. The old way works everywhere.
      const area = element("textarea", { class: "unseen", readonly: true });
      area.value = text;
      document.body.append(area);
      const before = document.activeElement as HTMLElement | null;
      area.select();
      const isDone = document.execCommand("copy");
      area.remove();
      before?.focus();
      this.#say(isDone ? done : "The browser did not allow to copy. Select the text above and copy it yourself.");
    }
  }

  #say(text: string) {
    part("shared").textContent = text;
  }
}
