import { describe, expect, it } from "vitest";
import type { EqBand } from "../types";
import { COLOR_SLOTS, colorReadout, isNeutralColor, voiceColorXY, withVoiceColor } from "./voiceColor";

/** The engine's default 8 bands: four panel bands, then the pad's four. */
const bands = (): EqBand[] => [
  { kind: "low_shelf", freqHz: 100, gainDb: 1, q: 0.7 },
  { kind: "peak", freqHz: 400, gainDb: 2, q: 1 },
  { kind: "peak", freqHz: 2500, gainDb: 3, q: 1 },
  { kind: "high_shelf", freqHz: 8000, gainDb: 4, q: 0.7 },
  { kind: "low_shelf", freqHz: 300, gainDb: 0, q: 0.7 },
  { kind: "peak", freqHz: 400, gainDb: 0, q: 0.8 },
  { kind: "peak", freqHz: 3000, gainDb: 0, q: 0.8 },
  { kind: "high_shelf", freqHz: 3500, gainDb: 0, q: 0.7 },
];

describe("voice color pad", () => {
  it("starts in the centre", () => {
    const { x, y } = voiceColorXY(bands());
    expect(isNeutralColor(x, y)).toBe(true);
  });

  it("bright (right) lifts the highs and dips the lows by the same amount", () => {
    const out = withVoiceColor(bands(), 1, 0);
    expect(out[COLOR_SLOTS.highTilt]!.gainDb).toBe(10);
    expect(out[COLOR_SLOTS.lowTilt]!.gainDb).toBe(-10);
    expect(out[COLOR_SLOTS.presence]!.gainDb).toBe(0);
  });

  it("present (up) boosts 3 kHz and cuts the 400 Hz mud half as much", () => {
    const out = withVoiceColor(bands(), 0, 1);
    expect(out[COLOR_SLOTS.presence]!.gainDb).toBe(10);
    expect(out[COLOR_SLOTS.mud]!.gainDb).toBe(-5);
  });

  it("reads back the position it was set to", () => {
    for (const [x, y] of [[0.5, -0.3], [-1, 1], [0.1, 0.9], [0, 0]] as const) {
      const back = voiceColorXY(withVoiceColor(bands(), x, y));
      expect(back.x).toBeCloseTo(x, 1);
      expect(back.y).toBeCloseTo(y, 1);
    }
  });

  it("clamps a drag that leaves the square", () => {
    const out = withVoiceColor(bands(), 5, -9);
    expect(out[COLOR_SLOTS.highTilt]!.gainDb).toBe(10);
    expect(out[COLOR_SLOTS.presence]!.gainDb).toBe(-10);
  });

  /** The pad must never disturb the EQ panel's own bands, nor their frequencies. */
  it("touches only the pad's four gains", () => {
    const before = bands();
    const out = withVoiceColor(before, 0.7, -0.4);
    for (const i of [0, 1, 2, 3]) expect(out[i]).toEqual(before[i]);
    for (const i of [4, 5, 6, 7]) {
      expect(out[i]!.freqHz).toBe(before[i]!.freqHz);
      expect(out[i]!.q).toBe(before[i]!.q);
      expect(out[i]!.kind).toBe(before[i]!.kind);
    }
    expect(before[7]!.gainDb).toBe(0); // input not mutated
  });

  it("rounds to a tenth of a dB and never emits -0", () => {
    const out = withVoiceColor(bands(), 0.12345, 0);
    expect(out[COLOR_SLOTS.highTilt]!.gainDb).toBe(1.2);
    expect(Object.is(out[COLOR_SLOTS.lowTilt]!.gainDb, -1.2)).toBe(true);
    const centre = withVoiceColor(bands(), 0, 0);
    for (const i of [4, 5, 6, 7]) expect(Object.is(centre[i]!.gainDb, 0), `band ${i}`).toBe(true);
  });

  it("copes with a strip that has no pad bands yet", () => {
    expect(voiceColorXY(bands().slice(0, 4))).toEqual({ x: 0, y: 0 });
    expect(withVoiceColor(bands().slice(0, 4), 1, 1)).toHaveLength(4);
  });

  it("reports the dot in decibels", () => {
    expect(colorReadout(0.35, -0.5)).toEqual({ tiltDb: 3.5, presenceDb: -5 });
    expect(colorReadout(0, 0)).toEqual({ tiltDb: 0, presenceDb: 0 });
  });
});
