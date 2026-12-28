/// Plays two versions of a loop and switches between them at the same place.

import { button, element, fillControls, slider } from "./controls.ts";
import { type Comparison, LISTENING_RATE, type NumberControl, type Sounds, type Values } from "./data.ts";

/// It begins low. Full scale is the highest.
const LEVEL: NumberControl = {
  name: "level", label: "Level", unit: "dB", low: -48, high: 0, default: -18, isLogarithmic: false,
};
/// Every change of a gain follows a curve with this time constant, in seconds, so that none clicks.
const GLIDE = 0.005;

interface Playing {
  /// Both versions run all the time, and only one is heard.
  sources: AudioBufferSourceNode[];
  gains: GainNode[];
  /// Fades both in and out.
  whole: GainNode;
  /// When the loop began, or would have, had it always been these sounds.
  begin: number;
}

let context: AudioContext | undefined;
/// Ends what plays in another figure.
let stopOther: (() => void) | undefined;

const glide = (gain: AudioParam, to: number, from = 0) => gain.setTargetAtTime(to, from, GLIDE);
const gainOf = (level: number) => 10 ** (level / 20);

/// Fills a `<figure>` that has only a caption.
export function fillPlayer(place: HTMLElement, comparison: Comparison, make: (values: Values) => Promise<Sounds>) {
  const id = `sound-${place.dataset.comparison}`;
  place.id = id;
  const caption = place.querySelector("figcaption");
  if (!caption) throw new Error(`${id} has no caption`);
  caption.id = `${id}-caption`;

  let heard = 0;
  let level = LEVEL.default;
  let sounds: Sounds | undefined;
  let playing: Playing | undefined;
  let isWanted = false;
  let latest = 0;

  const { part: controls, values, back } = fillControls(id, comparison.controls, () => {
    sounds = undefined;
    // What is still being made is for the settings before.
    latest += 1;
    if (isWanted) load();
  });
  const play = button("Play", () => (isWanted ? stop() : start()));
  play.className = "play";
  play.setAttribute("aria-describedby", caption.id);
  const sides = comparison.sides.map((name, side) => {
    const input = element("input", { type: "radio", name: `${id}-side`, value: side, checked: side === 0 });
    input.addEventListener("change", () => {
      heard = side;
      mix();
    });
    return element("label", {}, input, element("span", {}, name));
  });
  const equal = element("input", { type: "checkbox", checked: true });
  equal.addEventListener("change", () => mix());
  const loudness = slider(id, LEVEL, (_, value) => {
    level = value;
    loudness.set(level);
    mix();
  });
  loudness.set(level);
  const note = element("p", { class: "note", role: "status" }, "Nothing plays yet.");

  function start() {
    stopOther?.();
    stopOther = stop;
    // A browser lets sound begin only while a click or a key is handled.
    context ??= new AudioContext({ sampleRate: LISTENING_RATE });
    context.resume();
    isWanted = true;
    play.textContent = "Stop";
    if (sounds) run(sounds);
    else load();
  }

  function stop() {
    isWanted = false;
    stopOther = undefined;
    play.textContent = "Play";
    place.dataset.state = "ready";
    note.textContent = "Stopped.";
    end();
  }

  async function load() {
    latest += 1;
    const mine = latest;
    place.dataset.state = "computing";
    note.textContent = "The engine plays the loop …";
    try {
      const made = await make({ ...values });
      if (mine !== latest) return;
      sounds = made;
      if (isWanted) run(made);
    } catch (error) {
      if (mine !== latest) return;
      stop();
      place.dataset.state = "failed";
      note.textContent = `This sound could not be computed. ${error instanceof Error ? error.message : error}`;
    }
  }

  /// Goes on with these sounds where the ones before are.
  function run({ sides, times }: Sounds) {
    if (!context) return;
    const now = context.currentTime + 0.02;
    const whole = new GainNode(context, { gain: 0 });
    whole.connect(context.destination);
    const gains = sides.map(() => new GainNode(context as AudioContext, { gain: 0 }));
    const length = (sides[0]?.[0]?.length ?? 0) / LISTENING_RATE;
    const begin = playing?.begin ?? now;
    const sources = sides.map((channels, side) => {
      const buffer = new AudioBuffer({
        length: channels[0]?.length ?? 0, numberOfChannels: channels.length, sampleRate: LISTENING_RATE,
      });
      for (const [index, channel] of channels.entries()) buffer.copyToChannel(channel, index);
      const source = new AudioBufferSourceNode(context as AudioContext, { buffer, loop: true });
      source.connect(gains[side] as GainNode).connect(whole);
      source.start(now, (now - begin) % length);
      return source;
    });
    end(now);
    playing = { sources, gains, whole, begin };
    // These begin where they belong. Only the fade from the sounds before is left, and both of its
    // parts always add up to the whole.
    mix((gain, to) => {
      gain.value = to;
    });
    glide(whole.gain, 1, now);
    place.dataset.state = "ready";
    const difference = 20 * Math.log10(times);
    const [first, second] = comparison.sides;
    note.textContent = Math.abs(difference) < 0.05
      ? "Both are equally loud."
      : `“${second}” is ${Math.abs(difference).toFixed(1)} dB ${difference > 0 ? "louder" : "softer"} than “${first}” by itself.`;
  }

  /// Fades out what plays.
  function end(from = context?.currentTime ?? 0) {
    if (!playing) return;
    glide(playing.whole.gain, 0, from);
    for (const source of playing.sources) source.stop(from + 20 * GLIDE);
    const { whole } = playing;
    playing.sources[0]?.addEventListener("ended", () => whole.disconnect());
    playing = undefined;
  }

  /// Sets how loud each version is heard. The louder one is lowered to the other, and both alike if
  /// they would go beyond full scale.
  function mix(set: (gain: AudioParam, to: number) => void = glide) {
    if (!playing || !sounds) return;
    const { times, sides } = sounds;
    const equally = equal.checked ? [Math.min(1, times), Math.min(1, 1 / times)] : [1, 1];
    const peaks = sides.map((channels, side) => (equally[side] ?? 1) * Math.max(...channels.map(peak)));
    const all = Math.min(gainOf(level), 0.98 / Math.max(...peaks));
    for (const [side, { gain }] of playing.gains.entries()) {
      set(gain, side === heard ? all * (equally[side] ?? 1) : 0);
    }
  }

  const choice = element("fieldset", { class: "sides" }, element("legend", { class: "unseen" }, "Which one is heard"), ...sides);
  place.prepend(
    controls,
    element("div", { class: "player" }, play, choice, loudness.part,
      element("label", { class: "equal" }, equal, "Equal loudness")),
    note,
    element("div", { class: "buttons" }, back),
  );
}

function peak(channel: Float32Array): number {
  let highest = 0;
  for (const sample of channel) highest = Math.max(highest, Math.abs(sample));
  return highest;
}
