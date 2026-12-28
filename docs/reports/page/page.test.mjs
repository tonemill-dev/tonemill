/// Computes every graph of every report as the page does, with its first settings.

import assert from "node:assert/strict";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { defaults, request } from "./data.ts";
import { firstView, rulings } from "./scale.ts";
import { run } from "./wasi.ts";

const folder = new URL("../", import.meta.url);
const read = (name) => readFileSync(new URL(name, folder));
const program = new WebAssembly.Module(read("program/bin/tonemill-reports.wasm"));

for (const name of globSync("*/measured.json", { cwd: folder })) {
  const { report, graphs, curves } = JSON.parse(read(name));
  for (const [graph, spec] of Object.entries(graphs)) {
    if (spec.source === "timed") continue;
    test(`${report}: ${graph}`, async () => {
      const lines = curves[graph] ?? JSON.parse(await run(program, request(report, graph, defaults(spec))));
      assert.ok(lines.length > 0);
      const view = firstView(spec.x, spec.y, lines);
      for (const { name: line, x, y } of lines) {
        assert.equal(x.length, y.length, line);
        assert.ok(
          y.some((value, index) => value >= view.y[0] && value <= view.y[1] && x[index] >= view.x[0] && x[index] <= view.x[1]),
          `${line} is out of sight`,
        );
      }
      for (const axis of ["x", "y"]) {
        const { strong } = rulings(view[axis], spec[axis].isLogarithmic, 8);
        assert.ok(strong.length >= 2 && strong.length <= 24, `${strong.length} numbers beside ${axis}`);
      }
    });
  }
}

test("what the program says about a mistake reaches the page", async () => {
  await assert.rejects(run(program, ["equalizer", "magnitude", "frequency=high"]), /frequency/);
});
