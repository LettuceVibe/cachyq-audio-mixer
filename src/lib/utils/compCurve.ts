/** The compressor curve panel (chapter 40 §12). */
import type { CompParams } from "../types";
import { snapPx } from "./detent";
import { clamp, roundTo } from "./round";

export const COMP_CANVAS = 150;
/** Layout px per dB on both axes. */
export const COMP_PX_PER_DB = 2.5;
export const COMP_DEFAULTS = { thresholdDb: -18, ratio: 4, makeupDb: 0 } as const;

/** The displayed transfer function (hard knee, peak level). */
export function compOut(inDb: number, thresholdDb: number, ratio: number, makeupDb: number): number {
  if (inDb <= thresholdDb) return inDb + makeupDb;
  return thresholdDb + (inDb - thresholdDb) / Math.max(1, ratio) + makeupDb;
}

export function compX(db: number): number {
  return (db + 60) * COMP_PX_PER_DB;
}
export function compY(db: number): number {
  return COMP_CANVAS - (db + 60) * COMP_PX_PER_DB;
}
export function compDbAtX(x: number): number {
  return x / COMP_PX_PER_DB - 60;
}
export function compDbAtY(y: number): number {
  return (COMP_CANVAS - y) / COMP_PX_PER_DB - 60;
}

/** The ratio whose curve passes through the pointer at (lx, ly) dB, before
 *  any snapping to the default ratio. */
export function ratioFromPointer(lx: number, ly: number, thresholdDb: number, makeupDb: number): number {
  const input = Math.max(thresholdDb + 2, lx);
  const r = (input - thresholdDb) / Math.max(0.15, ly - thresholdDb - makeupDb);
  return roundTo(clamp(r, 1, 20), 0.1);
}

/** The ratio a slope drag stores: the formula, or 4 when the pointer is
 *  within the snap distance of the 4:1 curve. `scale` is screen px per
 *  layout px (the UI zoom). */
export function slopeDragRatio(lx: number, ly: number, thresholdDb: number, makeupDb: number, scale = 1): number {
  const input = Math.max(thresholdDb + 2, lx);
  const onDefault = compOut(input, thresholdDb, COMP_DEFAULTS.ratio, makeupDb);
  const px = COMP_PX_PER_DB * scale;
  if (snapPx(ly * px, onDefault * px)) return COMP_DEFAULTS.ratio;
  return ratioFromPointer(lx, ly, thresholdDb, makeupDb);
}

/** A knee drag: the marker moved to (lx, ly) dB (pointer minus the offset
 *  kept from the press). Snaps the threshold to −18 dB and the makeup to 0
 *  within the snap distance (screen px). */
export function kneeDrag(lx: number, ly: number, scale = 1): { thresholdDb: number; makeupDb: number } {
  const px = COMP_PX_PER_DB * scale;
  const t = clamp(lx, -60, 0);
  const thresholdDb = snapPx(t * px, COMP_DEFAULTS.thresholdDb * px) ? COMP_DEFAULTS.thresholdDb : Math.round(t) || 0;
  // The diagonal under the marker is where output equals the threshold.
  const makeupDb = snapPx(ly * px, thresholdDb * px) ? 0 : roundTo(clamp(ly - thresholdDb, -12, 24), 0.5);
  return { thresholdDb, makeupDb };
}

/** Double-click: −18 dB, 4:1, 0 dB makeup, on/off unchanged. */
export function resetCurve(comp: CompParams): CompParams {
  return { ...comp, ...COMP_DEFAULTS };
}
