/** The meters' shared state and render loop (chapter 50 §8): one bank of
 *  meter ballistics fed by the backend's frames, one idle-driven loop, and
 *  the draw function each meter canvas registers under its key. Kept outside
 *  the reactive state on purpose. */
import { MeterBank, RedrawLoop, type Meter, type RequestFrame } from "../utils/meters";
import { onPaletteChange } from "./theme";
import type { MixerStore } from "./mixer.svelte";

export const meterBank = new MeterBank();

const draws = new Map<string, (m: Meter) => void>();

const requestFrame: RequestFrame = (cb) => {
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(cb);
  else setTimeout(() => cb(performance.now()), 16);
};

export const redrawLoop = new RedrawLoop(meterBank, requestFrame, (key, m) => draws.get(key)?.(m));

/** A meter canvas appeared under `key`; returns the function that removes it. */
export function registerMeter(key: string, draw: (m: Meter) => void): () => void {
  draws.set(key, draw);
  meterBank.register(key);
  return () => {
    if (draws.get(key) === draw) {
      draws.delete(key);
      meterBank.unregister(key);
    }
  };
}

/** The meter came on screen again (or its canvas was cleared): draw it. */
export function markMeter(key: string, onScreen = true): void {
  if (!draws.has(key)) return;
  if (onScreen) meterBank.register(key);
  else meterBank.unregister(key);
}

let started = false;

/** Connects the bank to the mixer's frames, the page's visibility and the
 *  palette. Called once by the root. */
export function startMeters(mixer: MixerStore): void {
  if (started) return;
  started = true;
  mixer.meterListener = (frame) => {
    meterBank.applyFrame(
      frame,
      mixer.strips.map((s) => s.id),
      mixer.buses.map((b) => b.id),
    );
  };
  if (typeof document !== "undefined") {
    const sync = () => {
      redrawLoop.setHidden(document.hidden);
      if (!document.hidden) redrawLoop.wake();
    };
    document.addEventListener("visibilitychange", sync);
    sync();
  }
  onPaletteChange(() => meterBank.markAll());
}
