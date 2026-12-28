/// Builds the program that measures, for the page, as `program/bin/tonemill-reports.wasm`.

import { execFileSync } from "node:child_process";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";

const folder = (path) => fileURLToPath(new URL(path, import.meta.url));
const root = folder("../..").replace(/[\\/]$/, "");
// Messages of the compiler name source files. Folders of the machine have no place in a public file.
const flags = [`--remap-path-prefix=${homedir()}=~`, `--remap-path-prefix=${root}=tonemill`];

execFileSync(
  "cargo",
  [
    ...["install", "--path", `${root}/crates/tonemill-reports`, "--locked", "--force", "--no-track"],
    ...["--target", "wasm32-wasip1", "--root", folder("program")],
    ...["--config", "profile.release.strip=true"],
    ...["--config", `target.wasm32-wasip1.rustflags=${JSON.stringify(flags)}`],
  ],
  { stdio: "inherit" },
);
