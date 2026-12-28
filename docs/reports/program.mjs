/// Builds a program for a page, as `program/bin/<name>.wasm` in the folder where npm runs it. The
/// argument is the folder of its crate, from the root of the repository.

import { execFileSync } from "node:child_process";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";

const folder = (path) => fileURLToPath(new URL(path, import.meta.url));
const root = folder("../..").replace(/[\\/]$/, "");
const [crate] = process.argv.slice(2);
if (!crate) throw new Error("The folder of the crate is missing");
// Messages of the compiler name source files. Folders of the machine have no place in a public file.
const flags = [`--remap-path-prefix=${homedir()}=~`, `--remap-path-prefix=${root}=tonemill`];

execFileSync(
  "cargo",
  [
    ...["install", "--path", `${root}/${crate}`, "--locked", "--force", "--no-track"],
    ...["--target", "wasm32-wasip1", "--root", "program"],
    ...["--config", "profile.release.strip=true"],
    ...["--config", `target.wasm32-wasip1.rustflags=${JSON.stringify(flags)}`],
  ],
  { stdio: "inherit" },
);
