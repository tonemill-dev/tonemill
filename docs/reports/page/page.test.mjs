/// Computes every graph of every report as the page does, with its first settings.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { globSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { LISTENING_RATE, defaults, request, sounds } from "./data.ts";
import { firstView, isPart, rulings, within, zoomed } from "./scale.ts";
import terms from "./terms.json" with { type: "json" };
import { run } from "./wasi.ts";

const folder = new URL("../", import.meta.url);
const read = (name) => readFileSync(new URL(name, folder));
const printed = async (args) => new TextDecoder().decode(await run(program, args));
const program = new WebAssembly.Module(read("program/bin/tonemill-reports.wasm"));

for (const name of globSync("*/measured.json", { cwd: folder })) {
  const { report, digest, graphs, curves } = JSON.parse(read(name));
  const { curves: costs } = JSON.parse(read(name.replace("measured.json", "cost.json")));

  // The program is tested where it was made to run fast. This shows that it gives the same numbers here.
  test(`${report}: the browser computes the digits that are stored`, async () => {
    const [graph, spec] = Object.entries(graphs)[0];
    let hash = 0xcbf29ce484222325n;
    for (const byte of new TextEncoder().encode(await printed(request(report, graph, defaults(spec.controls))))) {
      hash = BigInt.asUintN(64, (hash ^ BigInt(byte)) * 0x100000001b3n);
    }
    assert.equal(hash.toString(16).padStart(16, "0"), digest);
  });

  for (const [graph, spec] of Object.entries(graphs)) {
    test(`${report}: ${graph}`, async () => {
      const lines = curves[graph] ?? costs[graph] ?? JSON.parse(await printed(request(report, graph, defaults(spec.controls))));
      assert.ok(lines.length > 0);
      for (const { name: line, ink, x, y } of lines) {
        assert.equal(x.length, y.length, line);
        if (ink[0] === "kind") assert.ok(ink[1] < 6, `there is no color for ${line}`);
      }
      const places = {
        graph: [spec.x, spec.y],
        ...(spec.below ? { below: [spec.x, spec.below] } : {}),
        ...(spec.step ? { step: [spec.step.x, spec.step.y] } : {}),
      };
      const drawn = lines.filter(({ place }) => place in places);
      const points = lines.length - drawn.length;
      assert.equal(points > 0, spec.hasPlane, "points and no plane, or a plane and no points");
      for (const [place, [along, height]] of Object.entries(places)) {
        const own = drawn.filter((line) => line.place === place);
        assert.ok(own.length > 0, `nothing in ${place}`);
        const view = firstView(along, height, own, drawn.filter((line) => places[line.place][0] === along));
        for (const { name: line, x, y } of own) {
          assert.ok(
            y.some((value, index) => value >= view.y[0] && value <= view.y[1] && x[index] >= view.x[0] && x[index] <= view.x[1]),
            `${line} is out of sight`,
          );
          // A line in dB can fall forever, and a fixed axis says what it leaves out.
          if (height.unit === "dB" || height.isFixed) continue;
          assert.ok(
            y.every((value, index) => value === null || x[index] > view.x[1] || (value >= view.y[0] && value <= view.y[1])),
            `${line} leaves the graph`,
          );
        }
        for (const [axis, range] of [[along, view.x], [height, view.y]]) {
          const { strong } = rulings(range, axis.isLogarithmic, 8);
          assert.ok(strong.length >= 2 && strong.length <= 24, `${strong.length} numbers beside ${axis.label}`);
        }
      }
    });
  }
}

for (const name of globSync("*/measured.json", { cwd: folder })) {
  const { report, comparisons } = JSON.parse(read(name));
  for (const [comparison, spec] of Object.entries(comparisons)) {
    test(`${report}: ${comparison}`, async () => {
      const { times, sides } = sounds(await run(program, request(report, comparison, defaults(spec.controls))));
      assert.ok(times > 0.1 && times < 10, `${times} times as loud`);
      const all = sides.flat();
      assert.equal(all.length, 4);
      for (const channel of all) {
        assert.equal(channel.length, 4.8 * LISTENING_RATE);
        assert.ok(channel.every(Number.isFinite));
        assert.ok(channel.some((sample) => Math.abs(sample) > 0.01), "silence");
      }
    });
  }
}

for (const name of globSync("*/index.html", { cwd: folder, exclude: ["dist", "node_modules"] })) {
  const text = String(read(name));
  const ids = [...text.matchAll(/ id="([^"]+)"/g)].map(([, id]) => id);

  test(`${name} begins with what matters most`, () => {
    const sections = [...text.matchAll(/<section id="([^"]+)"/g)].map(([, id]) => id);
    assert.deepEqual(sections.slice(0, 3), ["key", "path", "listen"]);
    const [, key] = text.split("<section");
    assert.match(key, /class="key-figures"/);
    const graphs = key.match(/data-graph=/g) ?? [];
    assert.ok(graphs.length === 1 || graphs.length === 2, `${graphs.length} graphs`);
  });

  test(`${name} names words that are explained`, () => {
    const lists = [...text.matchAll(/data-terms="([^"]+)"/g)].map(([, names]) => names);
    assert.equal(lists.length, 1);
    for (const word of lists[0].split(";")) assert.ok(word.trim() in terms, word);
  });

  test(`${name} draws a path that is whole`, () => {
    const { grounds = {}, parts, edges } = JSON.parse(read(name.replace("index.html", "path.json")));
    const names = parts.map((part) => part.name);
    for (const { from, to } of edges) {
      assert.ok(names.includes(from), from);
      assert.ok(names.includes(to), to);
    }
    assert.ok(Object.keys(grounds).length <= 3, "three grounds can be told apart");
    for (const part of parts) {
      assert.ok(!part.ground || part.ground in grounds, part.ground);
      assert.ok(edges.some(({ from, to }) => [from, to].includes(part.name)), `nothing leads to ${part.name}`);
      if (part.section) assert.ok(ids.includes(part.section), `${part.section} is no part of the page`);
    }
    for (const arrangement of ["wide", "narrow"]) {
      const places = new Set(parts.map((part) => String(part[arrangement])));
      assert.equal(places.size, parts.length, `two parts share a place on a ${arrangement} page`);
    }
  });
}

test("a view over time zooms in at its start, and never leaves what there is", () => {
  const whole = [-10, 80];
  assert.deepEqual(zoomed(whole, whole, 0.5), [-10, 35]);
  assert.deepEqual(zoomed([20, 40], whole, 0.5), [20, 30]);
  // Back again: to the right first, and at the end also to the left.
  assert.deepEqual(zoomed([20, 30], whole, 2), [20, 40]);
  assert.deepEqual(zoomed([50, 70], whole, 2), [40, 80]);
  assert.deepEqual(zoomed([20, 70], whole, 2), whole);
  assert.deepEqual(zoomed([0.18749999999999997, 0.25], [0, 0.25], 4), [0, 0.25]);
  assert.deepEqual(within([-30, -10], whole), [-10, 10]);
  assert.deepEqual(within([75, 95], whole), [60, 80]);
  let view = whole;
  for (let times = 0; times < 50; times += 1) view = zoomed(view, whole, 0.5);
  assert.ok(view[0] === -10 && view[1] > -10 && isPart(view, whole));
  // What is seen of a long tail is beyond the end of a short one, and too little of a much longer one.
  assert.ok(isPart([0, 5], [0, 20]));
  assert.ok(!isPart([0, 5], [0, 4]));
  assert.ok(!isPart([0, 0.1], [0, 2_000]));
});

test("what the program says about a mistake reaches the page", async () => {
  await assert.rejects(run(program, ["equalizer", "bode", "frequency=high"]), /frequency/);
});

test("the license of every library in the programs is there", () => {
  const licenses = String(read("public/licenses/rust.txt"));
  const tree = execFileSync("cargo", [
    ...["tree", "--package", "tonemill-reports", "--package", "preset-browser"],
    ...["--target", "wasm32-wasip1", "--locked"],
    ...["--edges", "normal", "--prefix", "none", "--format", "{p}"],
  ], { cwd: folder, encoding: "utf8" });
  const names = new Set(tree.split("\n").filter((line) => line !== "").map((line) => line.split(" ")[0]));
  const isOurs = (name) => /^(tonemill(-.*)?|preset-browser)$/.test(name);
  for (const name of names) {
    if (!isOurs(name)) assert.match(licenses, new RegExp(`^${name}$`, "m"));
  }
  assert.ok(names.has("tonemill-core") && names.has("midly"));
});
