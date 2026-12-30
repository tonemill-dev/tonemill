/// Changes that wait for the one before them. Of two for the same thing only the later one counts, so
/// a slider never leaves a queue behind, and it comes after everything that was asked for before it.
export class Changes<Command> {
  readonly #waiting = new Map<string, Command>();
  readonly #run: (command: Command) => Promise<void>;
  #isRunning = false;

  constructor(run: (command: Command) => Promise<void>) {
    this.#run = run;
  }

  /// Whether nothing else waits.
  get isLast(): boolean {
    return this.#waiting.size === 0;
  }

  async add(about: string, command: Command) {
    // A map would leave it at the place of the earlier one.
    this.#waiting.delete(about);
    this.#waiting.set(about, command);
    if (this.#isRunning) return;
    this.#isRunning = true;
    for (const [key, next] of this.#waiting) {
      this.#waiting.delete(key);
      await this.#run(next);
    }
    this.#isRunning = false;
  }
}
