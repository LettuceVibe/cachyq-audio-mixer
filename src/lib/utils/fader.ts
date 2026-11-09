/** Fader taper, readout, scale and steps (chapter 40 §5). */
import { SNAP_PX, stepTo } from "./detent";
import { clamp } from "./round";

/** The value sent for silence: JSON cannot carry −∞ (chapter 30 §1). */
export const SILENCE_WIRE_DB = -72;
/** At or below this the engine treats a gain as silence and the readout
 *  shows −∞. */
export const SILENT_DB = -71;
/** Bottom and top of travel in dB. */
export const FADER_MIN_DB = -72;
export const FADER_MAX_DB = 12;
/** Fader position of 0 dB. */
export const UNITY_POS = 0.78;
/** Position change per wheel notch. */
export const WHEEL_STEP = 0.5 / 84;

/** Breakpoints of the piecewise-linear taper: [position, dB]. */
const TAPER: ReadonlyArray<readonly [number, number]> = [
  [0, -72],
  [0.08, -50],
  [0.3, -30],
  [0.55, -12],
  [0.78, 0],
  [1, 12],
];

/** Position 0…1 → gain in dB (−∞ at or below 0). */
export function dbFromPos(p: number): number {
  if (!(p > 0)) return -Infinity;
  if (p >= 1) return 12;
  for (let i = 1; i < TAPER.length; i++) {
    const [p1, d1] = TAPER[i]!;
    if (p === p1) return d1;
    if (p < p1) {
      const [p0, d0] = TAPER[i - 1]!;
      return d0 + ((d1 - d0) * (p - p0)) / (p1 - p0);
    }
  }
  return 12;
}

/** Gain in dB → position 0…1. */
export function posFromDb(db: number): number {
  if (Number.isNaN(db) || db <= FADER_MIN_DB) return 0;
  if (db >= FADER_MAX_DB) return 1;
  for (let i = 1; i < TAPER.length; i++) {
    const [p1, d1] = TAPER[i]!;
    if (db === d1) return p1;
    if (db < d1) {
      const [p0, d0] = TAPER[i - 1]!;
      return p0 + ((p1 - p0) * (db - d0)) / (d1 - d0);
    }
  }
  return 1;
}

/** True when a gain is heard as silence. */
export function isSilent(db: number): boolean {
  return !(db > SILENT_DB);
}

/** A gain as sent to the backend: always finite. */
export function wireDb(db: number): number {
  return Number.isFinite(db) ? db : SILENCE_WIRE_DB;
}

/** The readout text: `-∞`, `-6.3`, `0.0`, `+3.0` … */
export function formatGain(db: number): string {
  if (isSilent(db)) return "-∞";
  return (db > 0 ? "+" : "") + db.toFixed(1);
}

export interface ScaleTick {
  db: number;
  /** Distance from the scale's top, in px. */
  y: number;
  label: string;
}

const SCALE_DB = [12, 6, 0, -6, -12, -20, -30, -40, -60];

/** The ticks beside a vertical fader of the given height. */
export function scaleTicks(height: number): ScaleTick[] {
  return SCALE_DB.map((db) => ({ db, y: (1 - posFromDb(db)) * height, label: String(Math.abs(db)) }));
}

export type FaderKey = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "PageUp" | "PageDown" | "Home" | "End";

/** Keeps arithmetic noise out of stepped values (−2.7000000000000002). */
const tidy = (db: number) => Math.round(db * 1e6) / 1e6 || 0;

/** The gain after a key press on a fader. */
export function keyStepDb(db: number, key: FaderKey, shift: boolean): number {
  if (key === "Home") return 0;
  if (key === "End") return -Infinity;
  const fine = shift ? 0.1 : 0.5;
  const delta =
    key === "PageUp" ? 3 : key === "PageDown" ? -3 : key === "ArrowUp" || key === "ArrowRight" ? fine : -fine;
  const from = Number.isFinite(db) ? db : FADER_MIN_DB;
  const to = clamp(stepTo(from, from + delta, 0), FADER_MIN_DB, FADER_MAX_DB);
  return tidy(to);
}

/** The gain after wheel notches (positive = up) at the given gain. */
export function wheelStepDb(db: number, notches: number, shift: boolean): number {
  const from = posFromDb(db);
  const to = clamp(from + notches * (shift ? WHEEL_STEP / 5 : WHEEL_STEP), 0, 1);
  const p = stepTo(from, to, UNITY_POS);
  return p === UNITY_POS ? 0 : dbFromPos(p);
}

/** Position for a press `offset` px into a track `length` px long (from the
 *  top for vertical faders, from the left for horizontal ones). */
export function trackPressPos(offset: number, length: number, horizontal: boolean): number {
  if (!(length > 0)) return UNITY_POS;
  const p = horizontal ? offset / length : 1 - offset / length;
  if (Math.abs(p - UNITY_POS) * length < SNAP_PX) return UNITY_POS;
  return clamp(p, 0, 1);
}

/** The gain for a press on the track: `offset` px from the top (or from the
 *  left, horizontal) of a track `length` px long, both in screen px. */
export function trackPressDb(offset: number, length: number, horizontal: boolean): number {
  const p = trackPressPos(offset, length, horizontal);
  return p === UNITY_POS ? 0 : dbFromPos(p);
}
