/** The sixteen-slot equaliser as the panel sees it (chapter 40 §4). */
import type { EqBand } from "../types";

/** First slot of the extra panel bands. */
export const EQ_FIRST_EXTRA = 8;
/** Most bands the EQ panel holds (4 fixed + 8 extra). */
export const EQ_MAX_USER_BANDS = 12;
/** Frequency limits of every band. */
export const EQ_MIN_HZ = 20;
export const EQ_MAX_HZ = 20000;

/** Factory settings of the four fixed panel bands (slots 0–3), gain 0. */
export const EQ_PANEL_DEFAULTS: readonly EqBand[] = [
  { kind: "low_shelf", freqHz: 100, gainDb: 0, q: 0.7 },
  { kind: "peak", freqHz: 400, gainDb: 0, q: 1 },
  { kind: "peak", freqHz: 2500, gainDb: 0, q: 1 },
  { kind: "high_shelf", freqHz: 8000, gainDb: 0, q: 0.7 },
];

/** Factory settings of the voice-colour slots 4–7. */
export const EQ_COLOR_DEFAULTS: readonly EqBand[] = [
  { kind: "low_shelf", freqHz: 300, gainDb: 0, q: 0.7 },
  { kind: "peak", freqHz: 400, gainDb: 0, q: 0.8 },
  { kind: "peak", freqHz: 3000, gainDb: 0, q: 0.8 },
  { kind: "high_shelf", freqHz: 3500, gainDb: 0, q: 0.7 },
];

/** A new strip's eight bands. */
export function defaultEqBands(): EqBand[] {
  return [...EQ_PANEL_DEFAULTS, ...EQ_COLOR_DEFAULTS].map((b) => ({ ...b }));
}

/** The slots the panel owns: those of 0–3 that exist, then 8 to the end. */
export function userBandIndices(bands: EqBand[]): number[] {
  const out: number[] = [];
  for (let i = 0; i < Math.min(4, bands.length); i++) out.push(i);
  for (let i = EQ_FIRST_EXTRA; i < bands.length; i++) out.push(i);
  return out;
}

/** A new bell in the widest gap, appended; null when the panel is full. */
export function addPanelBand(bands: EqBand[]): EqBand[] | null {
  const panel = userBandIndices(bands);
  if (panel.length >= EQ_MAX_USER_BANDS || bands.length < EQ_FIRST_EXTRA) return null;
  const freqs = [EQ_MIN_HZ, EQ_MAX_HZ, ...panel.map((i) => bands[i]!.freqHz)].sort((a, b) => a - b);
  let lo = freqs[0]!;
  let hi = freqs[1]!;
  for (let i = 1; i < freqs.length - 1; i++) {
    const a = freqs[i]!;
    const b = freqs[i + 1]!;
    // Strictly wider only, so a tie keeps the lower pair.
    if (b / a > hi / lo) [lo, hi] = [a, b];
  }
  return [...bands, { kind: "peak", freqHz: Math.round(Math.sqrt(lo * hi)), gainDb: 0, q: 1 }];
}

/** Removes an extra band (slot ≥ 8); other slots leave the list unchanged. */
export function removePanelBand(bands: EqBand[], slot: number): EqBand[] {
  if (slot < EQ_FIRST_EXTRA || slot >= bands.length) return bands;
  return bands.filter((_, i) => i !== slot);
}
