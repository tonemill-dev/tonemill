/// The few calls to an operating system with which a program in Rust reads its arguments and prints.
/// There are no files, so all others answer that they cannot be done.

const DONE = 0;
const BAD_FILE = 8;
const NOT_THERE = 52;

class Exit extends Error {
  readonly code: number;

  constructor(code: number) {
    super(`The program ended with ${code}`);
    this.code = code;
  }
}

/// Runs a program once and gives what it printed. What it says about an error is thrown.
export async function run(program: WebAssembly.Module, args: string[]): Promise<Uint8Array<ArrayBuffer>> {
  const words = ["tonemill-reports", ...args].map((word) => new TextEncoder().encode(`${word}\0`));
  const printed: Uint8Array[][] = [[], [], []];
  // Memory moves when it grows, so it is looked up each time.
  const view = () => new DataView(memory().buffer);
  const memory = () => instance.exports.memory as WebAssembly.Memory;

  const calls: Record<string, (...values: number[]) => number> = {
    args_sizes_get(count = 0, bytes = 0) {
      view().setUint32(count, words.length, true);
      view().setUint32(bytes, words.reduce((sum, word) => sum + word.length, 0), true);
      return DONE;
    },
    args_get(places = 0, bytes = 0) {
      for (const [index, word] of words.entries()) {
        view().setUint32(places + 4 * index, bytes, true);
        new Uint8Array(memory().buffer).set(word, bytes);
        bytes += word.length;
      }
      return DONE;
    },
    environ_sizes_get(count = 0, bytes = 0) {
      view().setUint32(count, 0, true);
      view().setUint32(bytes, 0, true);
      return DONE;
    },
    environ_get: () => DONE,
    fd_prestat_get: () => BAD_FILE,
    fd_write(file = 0, parts = 0, count = 0, written = 0) {
      let length = 0;
      for (let part = parts; part < parts + 8 * count; part += 8) {
        const from = view().getUint32(part, true);
        const bytes = view().getUint32(part + 4, true);
        printed[file]?.push(new Uint8Array(memory().buffer).slice(from, from + bytes));
        length += bytes;
      }
      view().setUint32(written, length, true);
      return DONE;
    },
    proc_exit(code = 0) {
      throw new Exit(code);
    },
  };
  const imports = Object.fromEntries(
    WebAssembly.Module.imports(program).map(({ name }) => [name, calls[name] ?? (() => NOT_THERE)]),
  );
  const instance = await WebAssembly.instantiate(program, { wasi_snapshot_preview1: imports });

  const all = async (file: number) => new Uint8Array(await new Blob(printed[file] as BlobPart[]).arrayBuffer());
  try {
    (instance.exports._start as () => void)();
  } catch (error) {
    if (!(error instanceof Exit && error.code === 0)) {
      throw new Error(new TextDecoder().decode(await all(2)) || String(error));
    }
  }
  return all(1);
}
