/// Plays the built page in three browsers, without a sound from the loudspeaker. `npm run browsers`,
/// with the names of some browsers for only these. With `PICTURES`, the name of a folder, it leaves
/// pictures of the page there.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { join } from "node:path";
import { preview } from "vite";
import { midiFile, named, song } from "./midi-files.mjs";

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

/// Fails unless the place runs on. It stops when the thread of the sound hangs: what was computed ahead
/// lasts for a moment, and `peak` finds the last sound for ever. Firefox says nothing about such a thread
/// until the page is left.
async function assertRuns(page) {
  const place = await page.locator("#place").evaluate((slider) => slider.valueAsNumber);
  await page.waitForFunction((place) => Math.abs(document.querySelector("#place").valueAsNumber - place) > 1, place, { timeout: 10_000 })
    .catch(() => assert.fail(`the sound hangs at ${place} seconds`));
}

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

/// Where everything is that stays the same for all instruments.
const desk = (page) => page.evaluate(() => [...document.querySelectorAll(".desk *")]
  .filter((part) => !part.closest("svg, select, .track, [popover], [hidden]") && part.tagName !== "SPAN")
  .map((part) => ["x", "y", "height"].map((key) => Math.round(part.getBoundingClientRect()[key])).join()));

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

/// Runs in the page: the next time that it asks for its database, it gets it only at `answer()`.
function wait() {
  const open = IDBFactory.prototype.open;
  IDBFactory.prototype.open = function (...which) {
    IDBFactory.prototype.open = open;
    const late = {};
    globalThis.answer = () => {
      const request = open.apply(this, which);
      request.onsuccess = () => {
        late.result = request.result;
        late.onsuccess();
      };
    };
    return late;
  };
}

/// Fails with what the page has told, if it has told anything.
function assertQuiet(told) {
  assert(told.length === 0, `the page has told: ${told.join(" | ")}`);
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
    await testFiles(browser, name);
    await testEffects(browser, name);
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
  await page.locator("#stop:enabled").waitFor();
  await page.waitForTimeout(1000);

  // Every preset is heard, nothing is missing, and nothing on the page moves. For what is in a closed panel,
  // Chromium 149 says a wrong place when it is asked for the first time.
  const places = () => page.evaluate(() => [...document.querySelectorAll(".desk *, #presets label, summary")]
    .filter((part) => part.checkVisibility() && !part.closest("svg, select, .track") && part.tagName !== "SPAN")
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
  assertQuiet(told);
  // Without notes, there is no place that runs on.
  await page.locator('#instruments label:has(input[value="synthesizer"])').click();
  await assertRuns(page);
  console.log(`${name}: ${count} sounds, none missing`);

  // A steady note stands still.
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
  await page.locator("#play:enabled").waitFor();
  await page.waitForFunction(() => document.querySelector(".filled i").style.getPropertyValue("--at") === "0.000", undefined, { timeout: 2000 });
  await page.getByRole("button", { name: "Play" }).click();
  await page.locator("#stop:enabled").waitFor();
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
    return { held, after, text: document.querySelector("#passed").textContent, read: slider.ariaValueText };
  });
  assert.equal(seen.held, 12, "the melody takes the slider out of the hand");
  assert(seen.after.every((place, index) => place >= (seen.after[index - 1] ?? 12)), `the slider goes back: ${seen.after}`);
  assert(seen.after.at(-1) > 12.4 && seen.after.at(-1) < 13.5, `after a second it is at ${seen.after.at(-1)}`);
  assert.equal(seen.text, "0:12 of 0:20".replace("12", String(Math.floor(seen.after.at(-1)))));
  // With the focus there, a screen reader would read each second.
  assert.equal(seen.read, "0:12 of 0:20");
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

  await testNoise(page, { choose, message, name });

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
  await page.locator("#play:disabled").waitFor({ timeout: 60_000 });
  await page.waitForTimeout(1500);
  assert(await page.locator("#play").isDisabled() && await page.locator("#stop").isEnabled());
  assert(await peak(page) > 0.001, "it does not start while it goes to rest");
  assert.deepEqual(missing(), []);
  if (process.env.PICTURES) await take(browser, name);
  console.log(`${name}: passed`);
}

/// What takes no notes sounds from Play to Stop, and what means nothing for it sleeps in its place.
async function testNoise(page, { choose, message, name }) {
  const instrument = (name) => page.locator(`#instruments label:has(input[value="${name}"])`).click();
  const says = (text) => message.filter({ hasText: text }).waitFor();
  const asleep = () => page.locator(".chosen .control.idle").evaluateAll((all) => all.filter((one) => !one.hidden)
    .flatMap((one) => [...one.querySelectorAll("input, select")]).map((input) => input.disabled));
  const melody = page.locator("#melody");
  await melody.selectOption("Low line");
  await page.locator("#midi").setInputFiles({ name: "Song.mid", mimeType: "audio/midi", buffer: Buffer.from(song()) });
  await says("2 of 3 parts");
  const before = await desk(page);
  await instrument("noise");
  await says("from Play to Stop. Your MIDI file waits");
  assert.equal(await melody.evaluate((list) => list.selectedOptions[0].textContent), "Without notes");
  // The melody, the place, the tempo with its slider, and the same for transposing.
  assert.deepEqual(await asleep(), [true, true, true, true, true, true]);
  for (const id of ["#remove", "#choose-parts"]) assert(await page.locator(id).isDisabled(), `${id} is awake`);
  assert.equal(await page.locator("#passed").textContent(), "");
  assert.equal(await page.locator("#span").textContent(), "50 ms at a time");
  assert.deepEqual(await desk(page), before, "something moved for a sound without notes");
  assert(await page.locator("#moves li:not(.idle)").count() === 0);
  if (process.env.PICTURES) await page.screenshot({ path: `${process.env.PICTURES}/${name}-noise.png` });

  // The picture shows what is heard, and does not run through.
  await choose("storm");
  await page.waitForTimeout(1500);
  assert(await peak(page) > 0.001, "silence instead of noise");
  const since = Date.now();
  const seen = (await pictures(page, 90)).map(String);
  const changes = seen.filter((one, index) => index > 0 && one !== seen[index - 1]).length;
  // There are 20 stretches of 50 ms in a second. A slow machine may miss some, but never sees more.
  const most = 20 * (Date.now() - since) / 1000 + 3;
  assert(changes > 5 && changes <= most, `the picture changed ${changes} times, not ${most}`);

  // After Stop, nothing that somebody chooses is heard, until Play. The output runs for a second longer.
  for (const preset of ["far-wind", "dry-leaves"]) {
    await page.getByRole("button", { name: "Stop" }).click();
    await page.waitForTimeout(300);
    await choose(preset);
    await page.waitForTimeout(2000);
    assert(await peak(page) < 1e-5, `${preset} is heard without Play`);
    await page.getByRole("button", { name: "Play" }).click();
    await page.waitForTimeout(1500);
    assert(await peak(page) > 0.001, "silence after Play");
  }

  // All that is said fits on a small phone.
  const size = page.viewportSize();
  await page.setViewportSize({ width: 320, height: 640 });
  const [needs, has] = await message.evaluate((text) => [text.scrollHeight, text.clientHeight]);
  assert(needs <= has + 1, `the message needs ${needs} pixels of ${has}`);
  await page.setViewportSize(size);

  // The others have their file and their melody again.
  await instrument("synthesizer");
  await says("2 of 3 parts");
  assert.deepEqual(await asleep(), []);
  assert.equal(await page.locator("#passed").filter({ hasText: "of 0:18" }).count(), 1);
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await page.waitForFunction(() => document.querySelector("#melody").value === "Low line");
  assert.deepEqual(await desk(page), before, "something moved on the way back");
  console.log(`${name}: noise passed`);
}

/// One effect behind the instrument: chosen, changed, left out, and ringing out.
async function testEffects(browser, name) {
  const page = await browser.newPage({ viewport: { width: 1280, height: 1400 } });
  const told = [];
  page.on("console", (message) => message.text().includes("AudioContext") || told.push(message.text()));
  page.on("pageerror", (error) => told.push(`error: ${error.message}`));
  await page.addInitScript(silence);
  await page.goto(address);
  const [play, stop] = ["Play", "Stop"].map((name) => page.getByRole("button", { name, exact: true }));
  await play.click();
  const click = (group, value) => page.locator(`label:has(input[name="${group}"][value="${value}"])`).click();
  await click("preset", "sub-bass");
  await page.locator("#melody").selectOption("Slow line");
  const places = () => page.evaluate(() => [...document.querySelectorAll(".desk *, main *, footer")]
    .filter((part) => part.checkVisibility({ visibilityProperty: true }) && !part.closest("svg, select, .track, #effect-presets, #effect-settings, #share") && part.tagName !== "SPAN")
    .map((part) => ["x", "y", "width", "height"].map((key) => Math.round(part.getBoundingClientRect()[key])).join()));

  // The two parts of the sound are in one place. Nothing in it moves, whatever is chosen.
  await click("panel", "effect");
  assert(await page.locator("#presets").isHidden());
  await page.locator("#louder").filter({ hasText: "no effect" }).waitFor();
  await page.evaluate(() => document.fonts.ready.then(() => {}));
  const before = await places();
  const effects = await page.locator("#effects input").evaluateAll((all) => all.map(({ value }) => value).filter(Boolean));
  let count = 0;
  for (const effect of effects) {
    await click("effect", effect);
    await page.locator("#now-effect").filter({ hasText: new RegExp(effect, "i") }).waitFor();
    const presets = page.locator(`input[name="preset of ${effect}"]`);
    assert(await presets.first().isChecked(), `${effect}: the first preset is not chosen`);
    for (const preset of await presets.evaluateAll((all) => all.map(({ value }) => value))) {
      await click(`preset of ${effect}`, preset);
      await page.waitForTimeout(250);
      assert.deepEqual(await places(), before, `${effect}, ${preset}: something moved`);
      count += 1;
    }
  }
  assert(await peak(page) > 0.001, "silence behind an effect");
  assertQuiet(told);

  // Another effect has another loudness, also before anything is computed again.
  await click("effect", "saturation");
  await click("preset of saturation", "fuzz");
  await page.locator("#louder").filter({ hasText: "dB louder" }).waitFor();
  await stop.click();
  await page.locator("#stop:disabled").waitFor();
  await click("effect", "limiter");
  await page.locator("#louder").filter({ hasText: "Play it" }).waitFor();
  await play.click();
  // This sound stays below the ceiling.
  await page.locator("#louder").filter({ hasText: "As loud with the effect as without it." }).waitFor();

  // With it and without it, while the music goes on. A value of it is changed as that of an instrument.
  await click("effect", "reverb");
  await click("preset of reverb", "endless-space");
  await page.locator("#louder").filter({ hasText: "dB louder" }).waitFor();
  await click("with", "off");
  await page.locator("#now-effect").filter({ hasText: "left out" }).waitFor();
  await page.getByRole("checkbox", { name: "At equal loudness" }).check();
  await page.locator("#louder").filter({ hasText: "This is evened out" }).waitFor();
  const room = page.locator("#effect-settings summary").filter({ hasText: "Room" });
  await room.click();
  await page.getByRole("textbox", { name: "Decay", exact: true }).fill("33");
  await page.keyboard.press("Enter");
  await room.click();
  await page.locator("#now-effect").filter({ hasText: "changed" }).waitFor();
  await click("with", "on");
  assert.deepEqual(await places(), before, "comparing moves something");
  // The button goes to sleep, and the keyboard stays near it.
  await page.locator("#effect-back").focus();
  await page.keyboard.press("Enter");
  await page.locator("#effect-back:disabled").waitFor();
  assert.equal(await page.evaluate(() => document.activeElement.tagName), "SUMMARY");
  await room.click();
  await page.getByRole("textbox", { name: "Decay", exact: true }).fill("33");
  await page.keyboard.press("Enter");
  await room.click();
  await assertRuns(page);

  // It goes with a link, and an old one brings none.
  await page.locator("#share > summary").click();
  await page.waitForFunction(() => document.querySelector("#text").value.includes("decay = 33 seconds"));
  const text = await page.locator("#text").inputValue();
  assert(text.includes("[effect]\neffect = reverb\npreset = endless-space\nway = beside"), text);
  const other = await browser.newPage();
  await other.addInitScript(silence);
  await other.goto(`${address}#${new URLSearchParams([["settings", text]])}`);
  await other.locator("#now-effect").filter({ hasText: "Endless space, changed" }).waitFor();
  assert.equal(await other.locator("#message.wrong").count(), 0);
  await other.goto(`${address}#${new URLSearchParams([["settings", "Tonemill settings 1\ninstrument = drums"]])}`);
  await other.locator("#now-effect").filter({ hasText: "None" }).waitFor();
  await other.close();
  await page.locator("#share > summary").click();

  // The room rings out after Stop, and the next press ends it. With the keyboard, both are at the same key.
  await stop.focus();
  await page.keyboard.press("Space");
  await page.waitForTimeout(2500);
  const ringing = await peak(page);
  assert(ringing > 0.001, "nothing rings out");
  await page.locator("#message").filter({ hasText: "Press Stop again" }).waitFor();
  assert(await play.isEnabled() && await stop.isEnabled());
  assert.deepEqual(await places(), before, "ringing out moves something");
  await page.keyboard.press("Space");
  await page.waitForTimeout(1200);
  assert(await peak(page) < 1e-6, "it cannot be silenced");
  // Nothing is left to stop, and the key plays again.
  await page.locator("#stop:disabled").waitFor();
  assert.equal(await page.evaluate(() => document.activeElement.id), "play");
  await page.keyboard.press("Space");
  await page.waitForTimeout(1500);
  assert(await peak(page) > 0.001, "silence after Play");
  assert.equal(await page.evaluate(() => document.activeElement.id), "stop");

  // What takes no notes goes through an effect as well, and that rings out after it.
  await click("effect", "reverb");
  for (const instrument of ["noise", "surf", "stream"]) {
    await click("panel", "instrument");
    await click("instrument", instrument);
    await click("panel", "effect");
    await click("preset of reverb", "endless-space");
    await page.locator("#now-instrument").filter({ hasText: new RegExp(instrument, "i") }).waitFor();
    await page.locator("#louder").filter({ hasText: "dB louder" }).waitFor();
    // A wave takes a while to come.
    await page.waitForTimeout(4000);
    assert(await peak(page) > 0.001, `${instrument}: silence`);
    await stop.click();
    await page.waitForTimeout(1500);
    assert(await peak(page) > 1e-4, `${instrument}: nothing rings out`);
    await stop.click();
    await page.waitForTimeout(1200);
    assert(await peak(page) < 1e-6, `${instrument}: it cannot be silenced`);
    await play.click();
  }
  await click("panel", "instrument");
  await click("instrument", "synthesizer");
  await click("panel", "effect");

  // All that is said fits, at the widths where there is least room for it.
  await click("effect", "reverb");
  await click("preset of reverb", "light-ambience");
  await page.locator("#louder").filter({ hasText: "This is evened out" }).waitFor();
  const fits = async (part, about) => {
    const [needs, has] = await page.locator(part).evaluate((text) => [text.scrollHeight, text.clientHeight]);
    assert(needs <= has + 1, `${about}: ${part} needs ${needs} pixels of ${has}`);
  };
  for (const width of [320, 390, 768, 992, 1280]) {
    await page.setViewportSize({ width, height: 640 });
    await fits("#louder", width);
    assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `the page is wider than ${width}`);
    const cut = await page.locator("#effects span, #effect-presets span").evaluateAll((all) => all
      .filter((key) => key.scrollWidth > key.clientWidth).map((key) => key.textContent));
    assert.deepEqual(cut, [], `cut off at ${width}`);
  }
  await page.setViewportSize({ width: 320, height: 640 });
  for (const effect of effects) {
    await click("effect", effect);
    await page.locator("#now-effect").filter({ hasText: new RegExp(effect, "i") }).waitFor();
    for (const part of ["#effect", "#about-effect"]) await fits(part, effect);
  }
  await click("panel", "instrument");
  for (const melody of await page.locator("#melody option").evaluateAll((all) => all.map(({ value }) => value))) {
    await page.locator("#melody").selectOption(melody);
    await page.waitForFunction((name) => document.querySelector("#melody").value === name, melody);
    await page.waitForTimeout(100);
    await fits("#message", melody);
  }
  assertQuiet(told);
  await page.close();
  console.log(`${name}: ${count} effects passed`);
}

/// Files that somebody opens, in a browser that keeps them and in one that does not.
async function testFiles(browser, name) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 1400 } });
  const page = await context.newPage();
  const told = [];
  // When a page is left while it plays, Firefox stops the thread of the sound, and sometimes remarks on it.
  // It says the same of one that hangs, so whoever leaves a page looks before whether it runs.
  let isLeaving = false;
  const isUsual = (text) => text.includes("AudioContext") || (isLeaving && text.includes("Script terminated"));
  page.on("console", (message) => isUsual(message.text()) || told.push(message.text()));
  const reload = async () => {
    isLeaving = true;
    await page.reload();
    // The remark may come a little later. The page that is there by then does not play yet.
    await page.waitForTimeout(100);
    isLeaving = false;
  };
  page.on("pageerror", (error) => told.push(`error: ${error.message}`));
  // Nothing may leave the browser, and the page needs nothing more once it is there.
  const asked = [];
  page.on("request", (request) => asked.push(`${request.method()} ${request.url()}`));
  await page.addInitScript(silence);
  await page.goto(address);
  const on = (page) => ({
    open: (...files) => page.locator("#midi").setInputFiles(files.map(([name, bytes]) => ({ name, mimeType: "audio/midi", buffer: Buffer.from(bytes) }))),
    said: (text) => page.locator("#filed").filter({ hasText: text }).waitFor(),
    message: (text) => page.locator("#message").filter({ hasText: text }).waitFor(),
    listed: () => page.locator('#melody optgroup[label="Your MIDI files"] option').allTextContents(),
    chosen: () => page.locator("#melody").evaluate((list) => list.selectedOptions[0].textContent),
    instrument: (name) => page.locator(`#instruments label:has(input[value="${name}"])`).click(),
  });
  const { open, said, message, listed, chosen, instrument } = on(page);
  const places = () => desk(page);
  /// Waits until the browser keeps so many files.
  const holds = async (count) => {
    let held;
    for (let tries = 0; tries < 50 && held !== count; tries += 1) {
      await page.waitForTimeout(100);
      held = await page.evaluate(async () => {
        const answer = (request) => new Promise((resolve) => { request.onsuccess = () => resolve(request.result); });
        const database = await answer(indexedDB.open("tonemill-preset-browser"));
        const all = await answer(database.transaction("midi files").objectStore("midi files").count());
        database.close();
        return all;
      });
    }
    assert.equal(held, count, "so many files are kept");
  };
  const parts = page.getByRole("button", { name: /^Parts/ });
  const remove = page.getByRole("button", { name: "Remove", exact: true });
  await page.locator("#play:enabled").waitFor();
  await said("stay in this browser and are never sent anywhere");
  await message("A calm melody");
  assert(await parts.isDisabled() && await remove.isDisabled());
  const before = await places();
  asked.length = 0;

  // Several files at once: the first good one is chosen, and the others say what is wrong with them. A
  // name is only a text.
  const evil = "<img src=x onerror=alert(1)>";
  await open(["Song.mid", song()], [`${evil}.mid`, song(evil).slice(0, -30)], [`${evil}.txt`, [60, 33]], ["empty.mid", midiFile([[named("Nothing")]])], ["huge.mid", new Uint8Array(2_000_001)]);
  await said("too large");
  const problems = await page.locator("#filed").textContent();
  for (const text of [`“${evil}.txt”: This is no MIDI file.`, "“empty”: There are no notes", "“huge”: Files of more than 2 MB"]) {
    assert(problems.includes(text), problems);
  }
  assert.deepEqual(await listed(), ["Song", evil]);
  assert.equal(await page.locator("#instruments ~ * img, .desk img").count(), 0);
  assert.equal(await chosen(), "Song");
  await message("Your file, with 160 notes in 2 of 3 parts.");
  assert.deepEqual(await places(), before, "a file moves something");
  assert.equal(await page.locator("#passed").textContent(), "0:00 of 0:18");

  // It plays with everything, and moves the indicators.
  await page.getByRole("button", { name: "Play" }).click();
  await page.waitForTimeout(1500);
  assert(await peak(page) > 0.001, "a file is silent");
  assert.deepEqual(await page.locator("#moves li").evaluateAll((rows) => rows.map((row) => row.classList.contains("idle"))), [false, false, true, false]);
  await instrument("drums");
  await message("Your file, with 64 notes in 1 of 3 parts.");
  assert.equal(await chosen(), "Song");
  await page.waitForTimeout(1000);
  assert(await peak(page) > 0.001, "a file is silent in the kit");
  await instrument("piano");
  await message("2 of 3 parts");

  // Its parts can be chosen with the keyboard, also none of them.
  await parts.focus();
  await page.keyboard.press("Enter");
  const bass = page.getByRole("checkbox", { name: "Bass, 32 notes" });
  await bass.press("Space");
  await message("128 notes in 1 of 3 parts");
  assert.equal(await parts.textContent(), "Parts: 1 of 3");
  await page.getByRole("button", { name: "None", exact: true }).click();
  await message("No part of this file is chosen");
  await page.locator("#reach").filter({ hasText: "No notes" }).waitFor();
  await page.getByRole("button", { name: "All", exact: true }).click();
  await message("224 notes in 3 of 3 parts");
  if (process.env.PICTURES) await page.screenshot({ path: `${process.env.PICTURES}/${name}-parts.png` });
  await page.keyboard.press("Escape");
  assert(await bass.isHidden());

  // It has tempos of its own, so the slider says how much faster. That of the melodies stays as it was.
  const tempo = page.getByRole("spinbutton", { name: "Tempo" });
  assert.equal(await tempo.inputValue(), "100");
  await tempo.fill("200");
  await tempo.press("Enter");
  await page.locator("#passed").filter({ hasText: "of 0:09" }).waitFor();
  await page.getByRole("slider", { name: "Place in the melody" }).focus();
  await page.keyboard.press("End");
  await page.waitForTimeout(700);
  assert(await page.locator("#place").evaluate((slider) => slider.valueAsNumber) < 3, "it does not begin again");
  assert.deepEqual(await places(), before, "a file that plays moves something");
  await page.locator("#melody").selectOption("Long note");
  await page.waitForFunction(() => document.querySelector("#remove").disabled);
  assert.equal(await tempo.inputValue(), "96");

  // A hand that brings the slider back to where it was lets go of it as well.
  await assertRuns(page);
  await page.getByRole("button", { name: "Stop" }).click();
  const track = await page.locator("#place").boundingBox();
  const across = await page.locator("#place").evaluate((slider) => slider.valueAsNumber / slider.max);
  const [x, y] = [track.x + 10 + across * (track.width - 20), track.y + track.height / 2];
  await page.mouse.move(x, y);
  await page.mouse.down();
  await page.mouse.move(x + 60, y, { steps: 5 });
  await page.mouse.move(x, y, { steps: 5 });
  await page.mouse.up();
  await page.locator("#melody").selectOption({ label: "Song" });
  await page.locator("#passed").filter({ hasText: "0:00 of 0:09" }).waitFor();

  // The damaged one plays as far as it goes, and what is shared has nothing of it.
  await page.locator("#melody").selectOption({ label: evil });
  await message("damaged or cut off");
  await parts.click();
  await page.getByRole("checkbox", { name: `${evil}, 32 notes` }).waitFor();
  assert.equal(await page.locator("#parts img").count(), 0);
  await page.keyboard.press("Escape");
  await page.locator("#share > summary").click();
  await page.waitForFunction(() => document.querySelector("#text").value.includes("piano"));
  assert(!(await page.locator("#text").inputValue()).includes("img"));
  assert.deepEqual(asked, [], "something was sent");

  // They are there after a reload, until they are removed.
  await page.getByRole("button", { name: "Play" }).click();
  await assertRuns(page);
  await reload();
  await page.locator('#melody optgroup[label="Your MIDI files"]').waitFor({ state: "attached" });
  assert.deepEqual(await listed(), ["Song", evil]);
  await page.locator("#play:enabled").waitFor();
  await page.locator("#melody").selectOption({ label: evil });
  await remove.click();
  await said("is removed");
  assert.deepEqual(await listed(), ["Song"]);
  assert.equal(await page.evaluate(() => document.activeElement.id), "melody");
  await page.waitForFunction(() => document.querySelector("#remove").disabled && document.querySelector("#melody").value !== "");
  await reload();
  await page.locator('#melody optgroup[label="Your MIDI files"]').waitFor({ state: "attached" });
  assert.deepEqual(await listed(), ["Song"]);
  await page.locator("#play:enabled").waitFor();

  // One that is dropped anywhere on the page, and the same one again.
  const drag = (type) => page.evaluate(([type, bytes]) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([Uint8Array.from(bytes)], "Dropped.mid"));
    const event = new DragEvent(type, { dataTransfer, bubbles: true, cancelable: true });
    document.querySelector("#presets").dispatchEvent(event);
    return [event.defaultPrevented, document.body.classList.contains("dropping")];
  }, [type, [...song()]]);
  const undropped = await places();
  assert.deepEqual(await drag("dragover"), [true, true]);
  assert.deepEqual(await places(), undropped, "a file over the page moves something");
  await Promise.all([drag("drop"), drag("drop")]);
  await said("Kept in this browser");
  assert.equal(await chosen(), "Dropped");
  assert.deepEqual(await drag("drop"), [true, false]);
  await page.waitForTimeout(500);
  assert.deepEqual(await listed(), ["Song", "Dropped"]);
  assertQuiet(told);

  // One that is opened again before the browser has found it, where there is no room for another copy.
  const again = await context.newPage();
  await again.addInitScript(silence);
  await again.addInitScript(wait);
  await again.addInitScript(() => {
    IDBObjectStore.prototype.add = () => {
      throw new DOMException("No room", "QuotaExceededError");
    };
  });
  await again.goto(address);
  await again.locator("#play:enabled").waitFor();
  await on(again).open(["Song.mid", song()]);
  await on(again).message("2 of 3 parts");
  await again.evaluate(() => globalThis.answer());
  await on(again).said("Kept in this browser");
  assert.deepEqual(await on(again).listed(), ["Dropped", "Song"]);
  await reload();
  await page.locator('#melody optgroup[label="Your MIDI files"]').waitFor({ state: "attached" });
  assert.deepEqual(await listed(), ["Song", "Dropped"]);

  // One that is opened and removed again before the browser has found it stays away.
  await again.reload();
  await again.locator("#play:enabled").waitFor();
  await on(again).open(["Song.mid", song()]);
  await on(again).message("2 of 3 parts");
  await again.getByRole("button", { name: "Remove", exact: true }).click();
  await again.evaluate(() => globalThis.answer());
  await again.locator('#melody optgroup[label="Your MIDI files"]').waitFor({ state: "attached" });
  assert.deepEqual(await on(again).listed(), ["Dropped"]);
  await holds(1);

  // Two windows keep one copy each. The next visit leaves one, and somebody who removes it removes both.
  await reload();
  const other = await context.newPage();
  await other.addInitScript(silence);
  await other.goto(address);
  const both = async (name) => {
    // Neither of them finds the copy of the other.
    for (const one of [page, other]) {
      await one.locator('#melody optgroup[label="Your MIDI files"]').waitFor({ state: "attached" });
      await one.locator("#play:enabled").waitFor();
    }
    for (const one of [page, other]) {
      await on(one).open([name, song("Both")]);
      await on(one).said("Kept in this browser");
    }
  };
  await both("Dropped.mid");
  assert.deepEqual(await listed(), ["Dropped", "Dropped (2)"]);
  await holds(3);
  for (const one of [page, other]) await one.reload();
  await holds(2);
  await both("Both.mid");
  await holds(4);
  await remove.click();
  await said("is removed");
  await holds(2);

  // One that is opened again while the browser still forgets it stays.
  await page.evaluate(wait);
  await page.locator("#melody").selectOption({ label: "Dropped" });
  await page.waitForFunction(() => !document.querySelector("#remove").disabled);
  await remove.click();
  await said("is removed");
  await open(["Dropped.mid", song()]);
  await said("Kept in this browser");
  await page.evaluate(() => globalThis.answer());
  await holds(2);
  await page.waitForTimeout(500);
  await holds(2);

  // One that is removed is gone also when the page finds no time to look for other copies.
  await page.evaluate(() => {
    IDBObjectStore.prototype.getAll = () => {
      throw new DOMException("The page is closed", "AbortError");
    };
  });
  await remove.click();
  await holds(1);
  // The other window still has it in its list, and keeps it again when somebody opens it there.
  await on(other).open(["Dropped.mid", song()]);
  await holds(2);
  await context.close();

  // Where the browser forbids to keep something, or has no room, files play all the same.
  for (const [where, method] of [["IDBFactory", "open"], ["IDBObjectStore", "add"]]) {
    const other = await browser.newPage({ viewport: { width: 1280, height: 1400 } });
    await other.addInitScript(silence);
    await other.addInitScript(([where, method]) => {
      globalThis[where].prototype[method] = () => {
        throw new DOMException("No room", "QuotaExceededError");
      };
    }, [where, method]);
    await other.goto(address);
    await other.locator("#play:enabled").waitFor();
    const { open, said, message, listed } = on(other);
    await open(["Song.mid", song()]);
    await said("did not let the page keep “Song”");
    await message("2 of 3 parts");
    await other.getByRole("button", { name: "Play" }).click();
    await other.waitForTimeout(1500);
    assert(await peak(other) > 0.001, "a file that is not kept is silent");
    await assertRuns(other);
    await other.getByRole("button", { name: "Remove", exact: true }).click();
    await said("is removed");
    assert.deepEqual(await listed(), []);
    await open(["Song.mid", song()], ["Song.mid", song("Another")]);
    await said("did not let the page keep “Song”, “Song (2)”");
    await open(...Array.from({ length: 101 }, (_, index) => [`${index}.mid`, song()]));
    await said("“100”: There are 100 files already.");
    assert.equal((await listed()).length, 100);
    // One of them can be opened all the same.
    await open(["50.mid", song()]);
    await other.waitForFunction(() => document.querySelector("#melody").selectedOptions[0].textContent === "50");
    assert.equal((await listed()).length, 100);
    await other.close();
  }

  // A file waits neither for the disk nor, without a word, for an engine that is slow to get ready.
  const slow = await browser.newPage({ viewport: { width: 1280, height: 1400 } });
  await slow.addInitScript(silence);
  await slow.addInitScript(() => {
    // The disk does not answer until it fails, and the Worker hears nothing for a while from when it gets
    // ready.
    let requests = [];
    IDBFactory.prototype.open = () => {
      const request = { error: new DOMException("The disk is gone") };
      requests.push(request);
      return request;
    };
    globalThis.fail = async () => {
      while (requests.length > 0) {
        const failing = requests;
        requests = [];
        for (const request of failing) request.onerror();
        await new Promise((resolve) => setTimeout(resolve, 100));
      }
    };
    const post = Worker.prototype.postMessage;
    let waiting;
    Worker.prototype.postMessage = function (message, transfer) {
      if (message.command === "prepare") {
        waiting = [];
        setTimeout(() => {
          for (const one of waiting) post.apply(this, one);
          waiting = undefined;
        }, 3000);
      }
      if (waiting) waiting.push([message, transfer]);
      else post.call(this, message, transfer);
    };
  });
  await slow.goto(address);
  await slow.locator("#play:enabled").waitFor();
  const waits = on(slow);
  await waits.open(["Song.mid", song()]);
  await slow.getByRole("button", { name: "Play" }).click();
  await waits.said("Reading “Song”");
  await waits.message("getting ready");
  await waits.message("2 of 3 parts");
  assert.equal(await waits.chosen(), "Song");
  await slow.waitForTimeout(1500);
  assert(await peak(slow) > 0.001, "a file waits for the disk");
  await assertRuns(slow);
  // It is gone again before the disk has answered.
  await slow.getByRole("button", { name: "Remove", exact: true }).click();
  await waits.said("is removed");
  assert.deepEqual(await waits.listed(), []);
  // Then nobody misses it.
  await slow.evaluate(() => globalThis.fail());
  assert.equal(await slow.locator("#filed").textContent(), "“Song” is removed.");
  await slow.close();

  // If the engine cannot compute any more, the page says why.
  const broken = await browser.newPage();
  await broken.route("**/worker-*.js", async (route) => {
    const answer = await route.fetch();
    await route.fulfill({ response: answer, body: (await answer.text()).replace("compute 512", "compute x") });
  });
  await broken.goto(address);
  await on(broken).message("The engine has stopped. Load the page again. (“x” is no number.)");
  await broken.close();
  console.log(`${name}: files passed`);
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
      await page.locator('label:has(input[name="panel"][value="effect"])').click();
      await page.locator('label:has(input[name="effect"][value="reverb"])').click();
      await page.locator("#louder").filter({ hasText: "dB" }).waitFor();
      await page.screenshot({ path: `${process.env.PICTURES}/${name}-${size}-${colorScheme}-effect.png` });
      await page.close();
    }
  }
}
