/** The EQ panel's response curve and its axes (chapter 40 §11.1–§11.2).
 *  Cookbook biquads at a fixed 48 kHz, for display only. */
import type { EqBand } from "../types";

export const EQ_CANVAS = { width: 436, height: 180 } as const;

const FS = 48000;
/** Gain range of the graph and its headroom in px. */
export const EQ_GRAPH_DB = 18;
const HEADROOM_PX = 8;

/** One band's response in dB at frequency f. */
export function bandDb(band: EqBand, f: number): number {
  if (band.gainDb === 0) return 0;
  const a = Math.pow(10, band.gainDb / 40);
  const w0 = (2 * Math.PI * Math.min(band.freqHz, FS / 2 - 1)) / FS;
  const q = Math.max(0.1, band.q);
  const alpha = Math.sin(w0) / (2 * q);
  const c = Math.cos(w0);
  const sa = 2 * Math.sqrt(a) * alpha;
  let b0: number, b1: number, b2: number, a0: number, a1: number, a2: number;
  if (band.kind === "low_shelf") {
    b0 = a * (a + 1 - (a - 1) * c + sa);
    b1 = 2 * a * (a - 1 - (a + 1) * c);
    b2 = a * (a + 1 - (a - 1) * c - sa);
    a0 = a + 1 + (a - 1) * c + sa;
    a1 = -2 * (a - 1 + (a + 1) * c);
    a2 = a + 1 + (a - 1) * c - sa;
  } else if (band.kind === "high_shelf") {
    b0 = a * (a + 1 + (a - 1) * c + sa);
    b1 = -2 * a * (a - 1 + (a + 1) * c);
    b2 = a * (a + 1 + (a - 1) * c - sa);
    a0 = a + 1 - (a - 1) * c + sa;
    a1 = 2 * (a - 1 - (a + 1) * c);
    a2 = a + 1 - (a - 1) * c - sa;
  } else {
    b0 = 1 + alpha * a;
    b1 = -2 * c;
    b2 = 1 - alpha * a;
    a0 = 1 + alpha / a;
    a1 = -2 * c;
    a2 = 1 - alpha / a;
  }
  const w = (2 * Math.PI * f) / FS;
  const mag = (x0: number, x1: number, x2: number) => {
    // |x0 + x1 e^{-jw} + x2 e^{-2jw}|
    const re = x0 + x1 * Math.cos(w) + x2 * Math.cos(2 * w);
    const im = -(x1 * Math.sin(w) + x2 * Math.sin(2 * w));
    return Math.hypot(re, im);
  };
  const h = mag(b0, b1, b2) / mag(a0, a1, a2);
  return 20 * Math.log10(Math.max(1e-6, h));
}

/** The curve's value at f: the sum in dB of every band. */
export function curveDb(bands: EqBand[], f: number): number {
  let sum = 0;
  for (const b of bands) sum += bandDb(b, f);
  return sum;
}

/** The sampled curve: n log-spaced points from 20 Hz to 20 kHz. */
export function curveSamples(bands: EqBand[], n = 160): { f: number; db: number }[] {
  const out: { f: number; db: number }[] = [];
  for (let k = 0; k < n; k++) {
    const f = 20 * Math.pow(1000, k / (n - 1));
    out.push({ f, db: curveDb(bands, f) });
  }
  return out;
}

export function xForFreq(f: number): number {
  return (EQ_CANVAS.width * Math.log10(f / 20)) / 3;
}
export function freqForX(x: number): number {
  return 20 * Math.pow(1000, x / EQ_CANVAS.width);
}
export function yForGain(db: number): number {
  const mid = EQ_CANVAS.height / 2;
  return mid - (db / EQ_GRAPH_DB) * (mid - HEADROOM_PX);
}
export function gainForY(y: number): number {
  const mid = EQ_CANVAS.height / 2;
  return (EQ_GRAPH_DB * (mid - y)) / (mid - HEADROOM_PX);
}
