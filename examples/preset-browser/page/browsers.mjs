/// Plays the built page in three browsers, without a sound from the loudspeaker. `npm run browsers`,
/// with the names of some browsers for only these. With `PICTURES`, the name of a folder, it leaves
/// pictures of the page there.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { join } from "node:path";
import { preview } from "vite";

const folder = process.env.PLAYWRIGHT
  ?? join(execFileSync("npm", ["root", "--global"], { encoding: "utf8" }).trim(), "playwright");
const playwright = createRequire(import.meta.url)(folder);
const names = process.argv.length > 2 ? process.argv.slice(2) : ["chromium", "firefox", "webkit"];

/// Runs in the page before anything else. The output goes on as usual, but at no volume, and the tests
/// can see what would be heard.
function silence() {
  const connect = AudioNode.prototype.connect;
  AudioNode.prototype.connect = function (target, ...rest) {
    if (target !== this.context.destination) return connect.call(this, target, ...rest);
    const nothing = new GainNode(this.context, { gain: 0 });
    globalThis.heard = new AnalyserNode(this.context, { fftSize: 32768 });
    connect.call(this, globalThis.heard);
    connect.call(this, nothing);
    return connect.call(nothing, target);
  };
}

/// The highest sample of the last 0.7 seconds, long enough for every melody to have a note.
const peak = (page) => page.evaluate(() => {
  const samples = new Float32Array(globalThis.heard.fftSize);
  globalThis.heard.getFloatTimeDomainData(samples);
  return samples.reduce((most, sample) => Math.max(most, Math.abs(sample)), 0);
});

/// So many pictures of the waveform in a row, as heights.
const pictures = (page, count) => page.evaluate(async (count) => {
  const line = document.querySelector(".trace");
  const all = [];
  while (all.length < count) {
    await new Promise(requestAnimationFrame);
    all.push(line.getAttribute("points").split(" ").map((point) => Number(point.split(",")[1])));
  }
  return all;
}, count);

/// By how many of its points a picture has moved sideways since the one before.
function moved(one, other) {
  const REACH = 60;
  let [best, least] = [0, Number.POSITIVE_INFINITY];
  for (let by = 0; by <= REACH; by += 1) {
    for (const shift of [by, -by]) {
      let off = 0;
      for (let at = REACH; at < one.length - REACH; at += 1) off += (one[at] - other[at + shift]) ** 2;
      if (off < 0.98 * least) [best, least] = [shift, off];
    }
  }
  return Math.abs(best);
}

const port = Number(process.env.PORT ?? 8150);
const server = await preview({ preview: { host: "127.0.0.1", port } });
const address = server.resolvedUrls.local[0];
let failed = 0;

for (const name of names) {
  const options = { chromium: { args: ["--mute-audio"] }, firefox: { firefoxUserPrefs: { "media.volume_scale": "0.0" } } };
  const browser = await playwright[name].launch(options[name]);
  try {
    await test(browser, name);
  } catch (error) {
    failed += 1;
    console.error(`${name}: ${error.stack}`);
  } finally {
    await browser.close();
  }
}
await server.close();
process.exit(failed);

async function test(browser, name) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 2000 } });
  const told = [];
  // Firefox remarks that the sound waits for a click, which is as it should be.
  page.on("console", (message) => message.text().includes("AudioContext") || told.push(message.text()));
  page.on("pageerror", (error) => told.push(`error: ${error.message}`));
  await page.addInitScript(silence);
  await page.goto(address);
  const message = page.locator("#message");
  const choose = (preset) => page.locator(`#presets label:has(input[value="${preset}"])`).click();
  const missing = () => told.filter((text) => text.includes("missing"));

  await page.getByRole("button", { name: "Play" }).click();
  await page.getByRole("button", { name: "Stop" }).waitFor();
  await page.waitForTimeout(1000);

  // Every preset is heard, nothing is missing, and nothing on the page moves.
  const places = () => page.evaluate(() => [...document.querySelectorAll(".desk *, #presets label, summary")]
    .filter((part) => !part.closest("svg, select, .track") && part.tagName !== "SPAN")
    .map((part) => ["x", "y", "height"].map((key) => Math.round(part.getBoundingClientRect()[key])).join()));
  let count = 0;
  for (const instrument of await page.locator("#instruments input").evaluateAll((all) => all.map(({ value }) => value))) {
    await page.locator(`#instruments label:has(input[value="${instrument}"])`).click();
    await page.waitForFunction((name) => document.querySelector("#instruments :checked").value === name, instrument);
    await page.waitForTimeout(300);
    const before = await places();
    for (const preset of await page.locator("#presets input").evaluateAll((all) => all.map(({ value }) => value))) {
      await choose(preset);
      await page.waitForTimeout(400);
      // Some begin slowly, and are heard only in the melody that suits them.
      const [, melody] = (await page.locator("#suits").textContent()).split(": ");
      if (melody) await page.locator("#melody").selectOption(melody);
      let waited = 0;
      do {
        await page.waitForTimeout(300);
        waited += 1;
        assert(waited < 15, `${instrument}, ${preset}: silence`);
      } while (await peak(page) < 0.001);
      assert.deepEqual(await places(), before, `${instrument}, ${preset}: something moved`);
      count += 1;
    }
  }
  assert.deepEqual(told, [], "messages");
  console.log(`${name}: ${count} sounds, none missing`);

  // A steady note stands still.
  await page.locator('#instruments label:has(input[value="synthesizer"])').click();
  // The defaults have two oscillators that beat, so their waveform changes all the time, and seems to
  // move a little.
  for (const [preset, limit] of [["sub-bass", 1], ["round-bass", 1], ["", 9]]) {
    await choose(preset);
    // The long note begins again for each, and lasts longer than the pictures take.
    await page.locator("#melody").selectOption("Chords");
    await page.locator("#melody").selectOption("Long note");
    // The picture needs a while to look closer after the loud drums.
    await page.waitForTimeout(3000);
    const all = await pictures(page, 60);
    assert(all.every((one) => Math.max(...one) - Math.min(...one) > 20), `${preset || "defaults"}: there is no picture`);
    const most = Math.max(...all.slice(1).map((one, index) => moved(all[index], one)));
    console.log(`${name}: ${preset || "defaults"}: moved by ${((100 * most) / all[0].length).toFixed(2)}% of the width`);
    assert(most <= limit, `${preset || "defaults"} moved by ${most} points`);
  }

  // A sound that moves changes the picture.
  await choose("warm-pad");
  await page.waitForTimeout(500);
  assert(new Set((await pictures(page, 30)).map(String)).size > 5, "the picture stands still for everything");

  // The indicators show what the melody moves, and none of them goes away or moves another.
  const around = await places();
  const indicators = (melody) => page.evaluate(async (melody) => {
    const select = document.querySelector("#melody");
    select.value = melody;
    select.dispatchEvent(new Event("change"));
    await new Promise((resolve) => setTimeout(resolve, 500));
    const rows = [...document.querySelectorAll("#moves li")].map((row) => ({ row, seen: new Set(), most: 0 }));
    const start = performance.now();
    while (performance.now() - start < 8000) {
      await new Promise(requestAnimationFrame);
      for (const one of rows) {
        const marks = [...one.row.querySelectorAll("i")];
        one.most = Math.max(one.most, marks.length);
        for (const mark of marks) one.seen.add(mark.style.getPropertyValue("--at"));
      }
    }
    return rows.map(({ row, seen, most }) => ({ isIdle: row.classList.contains("idle"), text: row.textContent, places: seen.size, most }));
  }, melody);
  const bent = await indicators("Bends and pressure");
  assert.deepEqual(bent.map(({ isIdle }) => isIdle), [false, false, false, true]);
  assert(bent.slice(0, 3).every(({ places }) => places > 10) && bent[3].most === 0, JSON.stringify(bent));
  const pressed = await indicators("Broken chords");
  assert.deepEqual(pressed.map(({ isIdle }) => isIdle), [true, true, true, false]);
  assert(pressed[3].places > 3 && pressed[3].text.includes("moves in this melody"), JSON.stringify(pressed));
  assert.deepEqual(await places(), around, "the indicators move something");
  // When something else stops the output, the pedal is up.
  await page.evaluate(() => globalThis.heard.context.suspend());
  await page.getByRole("button", { name: "Play" }).waitFor();
  await page.waitForFunction(() => document.querySelector(".filled i").style.getPropertyValue("--at") === "0.000", undefined, { timeout: 2000 });
  await page.getByRole("button", { name: "Play" }).click();
  await page.getByRole("button", { name: "Stop" }).waitFor();
  await page.waitForTimeout(500);

  // The place runs along with the melody. The keys take it elsewhere, and so does a hand once it lets go.
  const place = page.getByRole("slider", { name: "Place in the melody" });
  const second = async () => Number(await place.inputValue());
  await page.locator("#melody").selectOption("Broken chords");
  await page.waitForTimeout(1500);
  const early = await second();
  assert(early > 0.5 && early < 3, `the place is ${early} after 1.5 seconds`);
  const quiet = await places();
  // Of 20 seconds, these are 80 steps of a tenth.
  const seen = await place.evaluate(async (slider) => {
    slider.focus();
    slider.value = "12";
    slider.dispatchEvent(new Event("input"));
    await new Promise((resolve) => setTimeout(resolve, 400));
    const held = slider.valueAsNumber;
    slider.dispatchEvent(new Event("change"));
    const after = [];
    for (const start = performance.now(); performance.now() - start < 1000;) {
      await new Promise(requestAnimationFrame);
      after.push(slider.valueAsNumber);
    }
    return { held, after, text: document.querySelector("#passed").textContent };
  });
  assert.equal(seen.held, 12, "the melody takes the slider out of the hand");
  assert(seen.after.every((place, index) => place >= (seen.after[index - 1] ?? 12)), `the slider goes back: ${seen.after}`);
  assert(seen.after.at(-1) > 12.4 && seen.after.at(-1) < 13.5, `after a second it is at ${seen.after.at(-1)}`);
  assert.equal(seen.text, "0:12 of 0:20".replace("12", String(Math.floor(seen.after.at(-1)))));
  for (const _ of [1, 2, 3]) await page.keyboard.press("PageDown");
  await page.waitForTimeout(500);
  assert(await second() < 10, "the keys do not move the place");
  assert(await peak(page) > 0.001, "silence after a jump");
  // Without playing, it says where the melody will begin.
  await page.getByRole("button", { name: "Stop" }).click();
  await page.waitForFunction(() => document.querySelector("#place").value === "0");
  await place.focus();
  await page.keyboard.press("ArrowRight");
  await page.waitForTimeout(300);
  const [chosen] = [await second()];
  assert(chosen > 0, "the place does not wait for the melody");
  await page.getByRole("button", { name: "Play" }).click();
  await page.waitForTimeout(700);
  assert(await second() > chosen);
  assert.deepEqual(await places(), quiet, "the place moves something");

  // The melody moves by whole semitones, also with the keys, and back to 0. Drums have nothing to move.
  const transpose = page.getByRole("spinbutton", { name: "Transpose" });
  const back = page.getByRole("button", { name: "Back to 0" });
  const reach = (text) => page.locator("#reach").filter({ hasText: text }).waitFor();
  await page.locator("#melody").selectOption("Whole range");
  await reach("From C2 to C7.");
  const still = await places();
  await page.getByRole("slider", { name: "Transpose, slider" }).focus();
  await page.keyboard.press("ArrowRight");
  await reach("From C♯2 to C♯7.");
  assert.equal(await transpose.inputValue(), "1");
  await page.keyboard.press("End");
  await reach("3 of 36 notes are too high");
  assert.deepEqual(await places(), still, "something moved while transposing");
  await page.locator('#instruments label:has(input[value="drums"])').click();
  await reach("nothing to transpose");
  assert(await transpose.isDisabled() && await back.isDisabled());
  await page.locator('#instruments label:has(input[value="synthesizer"])').click();
  await reach("3 of 36 notes are too high");
  await back.click();
  await reach("From C2 to C7.");
  assert.equal(await transpose.inputValue(), "0");
  assert(await back.isDisabled());

  // The number of drums can be changed with the keys, one step after the other, and the values of
  // those that are gone go with them.
  await page.locator('#instruments label:has(input[value="drums"])').click();
  await page.locator("#settings > summary").click();
  await page.locator("#find").fill("tuning");
  await page.locator(".which select").selectOption({ index: 46 });
  await page.getByRole("textbox", { name: "Tuning" }).waitFor();
  await page.locator("#find").fill("places");
  const drums = page.getByRole("slider", { name: "Places" });
  await drums.focus();
  for (const _ of [1, 2, 3]) await page.keyboard.press("ArrowLeft");
  await page.waitForFunction(() => document.activeElement.type === "range" && document.activeElement.value === "43");
  await page.locator("#find").fill("tuning");
  await page.getByRole("textbox", { name: "Tuning" }).waitFor({ state: "hidden" });
  await page.locator("#settings > summary").click();
  await page.locator('#instruments label:has(input[value="synthesizer"])').click();

  // A value goes into the text and comes back, and a stranger's text stays a text.
  await choose("round-bass");
  await page.locator("#settings > summary").click();
  await page.locator("#find").fill("cutoff");
  const cutoff = page.getByRole("textbox", { name: "Cutoff", exact: true });
  await cutoff.fill("1234");
  await cutoff.press("Enter");
  await page.getByText("1 changed").first().waitFor();
  await cutoff.fill("5");
  await cutoff.press("Enter");
  await message.filter({ hasText: "not between" }).waitFor();
  assert.equal(await cutoff.inputValue(), "1234");
  await page.locator("#share > summary").click();
  await page.waitForFunction(() => document.querySelector("#text").value.includes("cutoff = 1234 hertz"));
  if (process.env.PICTURES) await page.screenshot({ path: `${process.env.PICTURES}/${name}-open.png`, fullPage: true });
  await page.locator("#text").fill("Tonemill settings 1\ninstrument = synthesizer\ncutoff = 777\n<img src=x onerror=alert(1)> = 1");
  await page.getByRole("button", { name: "Use the text" }).click();
  await page.locator("#problems li").filter({ hasText: "<img src" }).waitFor();
  assert.equal(await page.locator("#problems img").count(), 0);
  assert.equal(await cutoff.inputValue(), "777");

  // The same through a link.
  const link = `${address}#${new URLSearchParams([["settings", await page.locator("#text").inputValue()]])}`;
  const other = await browser.newPage();
  await other.addInitScript(silence);
  await other.goto(link);
  await other.locator("#chosen").filter({ hasText: "changed" }).waitFor();
  assert.equal(new URL(other.url()).hash, "");
  await other.close();

  // A link that is no such text says so.
  const broken = await browser.newPage();
  await broken.addInitScript(silence);
  await broken.goto(`${address}#settings=nonsense`);
  await broken.locator("#shared").filter({ hasText: "no settings" }).waitFor();
  const said = broken.locator("#message").filter({ hasText: "The link cannot be read" });
  await said.waitFor();
  // The page sends commands by itself, and none of them takes the message away. The next action does.
  await broken.waitForTimeout(1000);
  assert.equal(await said.count(), 1, "the message about the link does not stay");
  await broken.locator("#share > summary").click();
  await said.waitFor({ state: "detached" });
  await broken.close();

  // On a phone, the chosen preset stays in sight, below the strip, and a value that changes moves nothing.
  const phone = await browser.newPage({ viewport: { width: 320, height: 844 } });
  await phone.addInitScript(silence);
  await phone.goto(address);
  await phone.getByRole("button", { name: "Play" }).and(phone.locator(":enabled")).waitFor();
  await phone.locator("#presets input").first().focus();
  for (let press = 0; press < 30; press += 1) {
    await phone.keyboard.press("ArrowDown");
    // Some browsers take a moment to scroll there, and they scroll by whole pixels.
    await phone.waitForFunction(() => {
      const [strip, key] = [document.querySelector(".strip"), document.activeElement.parentElement]
        .map((part) => part.getBoundingClientRect());
      return key.top >= strip.bottom - 1 && key.bottom <= innerHeight + 1;
    }, undefined, { timeout: 2000 }).catch(() => assert.fail(`press ${press}: the chosen preset is out of sight`));
  }
  await phone.locator("#settings > summary").click();
  await phone.locator("details.group", { hasText: "Ring, modulation" }).locator("summary").click();
  const headings = () => phone.locator("details.group").evaluateAll((all) => all.map((group) => group.offsetHeight));
  const heights = await headings();
  await phone.getByRole("textbox", { name: "Ring level", exact: true }).fill("-3");
  await phone.keyboard.press("Enter");
  await phone.getByText("1 changed").first().waitFor();
  assert.deepEqual(await headings(), heights, "a count moves what is below it");
  // On its side there is room for more than the strip.
  await phone.setViewportSize({ width: 844, height: 390 });
  await phone.locator("#share").scrollIntoViewIfNeeded();
  assert(await phone.locator(".strip").evaluate((strip) => strip.getBoundingClientRect().bottom) < 0, "the strip stays");
  await phone.close();

  // After a stop it rings out, and the output rests.
  await page.getByRole("button", { name: "Stop" }).click();
  await page.waitForTimeout(3000);
  assert(await peak(page) < 0.001, "it goes on after a stop");
  await page.getByRole("button", { name: "Play" }).click();
  await page.waitForTimeout(1000);
  assert(await peak(page) > 0.001, "it does not start again");

  // Also in the moment in which the output begins to rest, which takes a while in some browsers.
  await page.evaluate(() => {
    const suspend = AudioContext.prototype.suspend;
    AudioContext.prototype.suspend = function () {
      AudioContext.prototype.suspend = suspend;
      const resting = suspend.call(this);
      document.querySelector("#play").click();
      return resting;
    };
  });
  await page.getByRole("button", { name: "Stop" }).click();
  await page.waitForFunction(() => document.querySelector("#play").textContent === "Stop", undefined, { timeout: 60_000 });
  await page.waitForTimeout(1500);
  assert.equal(await page.locator("#play").textContent(), "Stop");
  assert(await peak(page) > 0.001, "it does not start while it goes to rest");
  assert.deepEqual(missing(), []);
  if (process.env.PICTURES) await take(browser, name);
  console.log(`${name}: passed`);
}

async function take(browser, name) {
  for (const [size, viewport] of [["phone", { width: 390, height: 844 }], ["desktop", { width: 1280, height: 900 }]]) {
    for (const colorScheme of ["light", "dark"]) {
      const page = await browser.newPage({ viewport, colorScheme, deviceScaleFactor: 2 });
      await page.addInitScript(silence);
      await page.goto(address);
      await page.getByRole("button", { name: "Play" }).click();
      await page.locator('#presets label:has(input[value="singing-lead"])').click();
      await page.locator("#melody").selectOption("Bends and pressure");
      await page.waitForTimeout(1500);
      await page.screenshot({ path: `${process.env.PICTURES}/${name}-${size}-${colorScheme}.png` });
      await page.close();
    }
  }
}
