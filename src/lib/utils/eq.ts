/** The sixteen-slot equaliser as the panel sees it (chapter 40 §4). */
import type { EqBand } from "../types";
import { todo } from "../todo";

/** First slot of the extra panel bands. */
export const EQ_FIRST_EXTRA = 8;
/** Most bands the EQ panel holds (4 fixed + 8 extra). */
export const EQ_MAX_USER_BANDS = 12;

/** Factory settings of the four fixed panel bands (slots 0–3), gain 0. */
export const EQ_PANEL_DEFAULTS: readonly EqBand[] = [
  { kind: "low_shelf", freqHz: 100, gainDb: 0, q: 0.7 },
  { kind: "peak", freqHz: 400, gainDb: 0, q: 1 },
  { kind: "peak", freqHz: 2500, gainDb: 0, q: 1 },
  { kind: "high_shelf", freqHz: 8000, gainDb: 0, q: 0.7 },
];

/** The slots the panel owns: those of 0–3 that exist, then 8 to the end. */
export function userBandIndices(_bands: EqBand[]): number[] {
  return todo("userBandIndices (chapter 40 §4.1)");
}

/** A new bell in the widest gap, appended; null when the panel is full. */
export function addPanelBand(_bands: EqBand[]): EqBand[] | null {
  return todo("addPanelBand (chapter 40 §4.4)");
}

/** Removes an extra band (slot ≥ 8); other slots leave the list unchanged. */
export function removePanelBand(_bands: EqBand[], _slot: number): EqBand[] {
  return todo("removePanelBand (chapter 40 §4.4)");
}
