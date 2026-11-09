/** The voice-colour pad: a dot on a dark–bright × soft–present plane driving
 *  the gains of EQ slots 4–7 (chapter 40 §7). */
import type { EqBand } from "../types";
import { clamp, roundTo } from "./round";

export const COLOR_SLOTS = { lowTilt: 4, mud: 5, presence: 6, highTilt: 7 } as const;

/** Tilt span, presence and mud cut, in dB at full deflection. */
const TILT_DB = 10;
const PRESENCE_DB = 10;
const MUD_DB = 5;
const NEUTRAL_WITHIN = 0.02;

const r1 = (v: number) => roundTo(v, 0.1);

export function withVoiceColor(bands: EqBand[], x: number, y: number): EqBand[] {
  const cx = clamp(x, -1, 1);
  const cy = clamp(y, -1, 1);
  const gains: Record<number, number> = {
    [COLOR_SLOTS.lowTilt]: r1(-TILT_DB * cx),
    [COLOR_SLOTS.mud]: r1(-MUD_DB * cy),
    [COLOR_SLOTS.presence]: r1(PRESENCE_DB * cy),
    [COLOR_SLOTS.highTilt]: r1(TILT_DB * cx),
  };
  return bands.map((b, i) => (i in gains ? { ...b, gainDb: gains[i]! } : b));
}

export function voiceColorXY(bands: EqBand[]): { x: number; y: number } {
  const g = (slot: number) => bands[slot]?.gainDb ?? 0;
  const x = clamp((g(COLOR_SLOTS.highTilt) - g(COLOR_SLOTS.lowTilt)) / (2 * TILT_DB), -1, 1);
  const y = clamp(g(COLOR_SLOTS.presence) / PRESENCE_DB, -1, 1);
  return { x: x || 0, y: y || 0 };
}

export function isNeutralColor(x: number, y: number): boolean {
  return Math.abs(x) < NEUTRAL_WITHIN && Math.abs(y) < NEUTRAL_WITHIN;
}

export function colorReadout(x: number, y: number): { tiltDb: number; presenceDb: number } {
  return { tiltDb: r1(TILT_DB * x), presenceDb: r1(PRESENCE_DB * y) };
}
