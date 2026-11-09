/** Chapter 90 D-05: knob value ↔ position ↔ angle (chapter 40 §6). */
import { describe, expect, it } from "vitest";
import { KNOBS, knobAngle, knobT, knobValue, storeKnobValue, type KnobName } from "./knob";

describe("D-05 knobs", () => {
  it("maps values to positions and angles", () => {
    const rows: Array<[KnobName, number, number, number]> = [
      ["compThreshold", -18, 0.7, 54],
      ["gateThreshold", -40, 0.4286, -19.29],
      ["limiterThreshold", -1, 0.9167, 112.5],
      ["compMakeup", 0, 0.3333, -45],
      ["compRatio", 4, 0.4628, -10.06],
      ["compRatio", 2, 0.2314, -72.53],
      ["compAttack", 20, 0.6221, 32.96],
      ["gateAttack", 1, 0.2703, -62.01],
      ["compRelease", 100, 0.4346, -17.66],
      ["gateHold", 50, 0.5663, 17.91],
    ];
    for (const [name, value, t, angle] of rows) {
      const got = knobT(KNOBS[name], value);
      expect(Math.abs(got - t), `t of ${name} ${value}: ${got}`).toBeLessThanOrEqual(5e-5);
      const theta = knobAngle(got);
      expect(Math.abs(theta - angle), `angle of ${name} ${value}: ${theta}`).toBeLessThanOrEqual(5e-3);
    }
  });

  it("puts the ends of travel at ±135°", () => {
    expect(knobAngle(0)).toBe(-135);
    expect(knobAngle(1)).toBe(135);
  });

  it("maps positions back to values and rounds what it stores", () => {
    const rows: Array<[KnobName, number, number, number]> = [
      ["compRatio", 0.5, 4.4721, 4.5],
      ["compAttack", 0.5, 7.0711, 7.1],
      ["compRelease", 0.25, 37.606, 38],
    ];
    for (const [name, t, raw, stored] of rows) {
      const v = knobValue(KNOBS[name], t);
      expect(Math.abs(v - raw), `${name} at t ${t}: ${v}`).toBeLessThanOrEqual(5e-4);
      expect(storeKnobValue(KNOBS[name], v)).toBe(stored);
    }
  });
});
