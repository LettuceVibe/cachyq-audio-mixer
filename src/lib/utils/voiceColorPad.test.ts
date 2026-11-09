/** Chapter 90 D-06: the voice-colour pad's vectors (chapter 40 §7.5), the
 *  rows the carried-over voiceColor.test.ts does not cover. */
import { describe, expect, it } from "vitest";
import { defaultBands } from "../../test/fixtures";
import { COLOR_SLOTS, colorReadout, isNeutralColor, voiceColorXY, withVoiceColor } from "./voiceColor";

type Row = { xy: [number, number]; gains: [number, number, number, number]; back: [number, number]; readout: [number, number] };

const rows: Row[] = [
  { xy: [0, 0], gains: [0, 0, 0, 0], back: [0, 0], readout: [0, 0] },
  { xy: [1, 0], gains: [-10, 0, 0, 10], back: [1, 0], readout: [10, 0] },
  { xy: [-1, 0], gains: [10, 0, 0, -10], back: [-1, 0], readout: [-10, 0] },
  { xy: [0, 1], gains: [0, -5, 10, 0], back: [0, 1], readout: [0, 10] },
  { xy: [0, -1], gains: [0, 5, -10, 0], back: [0, -1], readout: [0, -10] },
  { xy: [0.5, 0.5], gains: [-5, -2.5, 5, 5], back: [0.5, 0.5], readout: [5, 5] },
  { xy: [0.123, -0.456], gains: [-1.2, 2.3, -4.6, 1.2], back: [0.12, -0.46], readout: [1.2, -4.6] },
  { xy: [-0.33, 0.77], gains: [3.3, -3.8, 7.7, -3.3], back: [-0.33, 0.77], readout: [-3.3, 7.7] },
  { xy: [2, -3], gains: [-10, 5, -10, 10], back: [1, -1], readout: [10, -10] },
  { xy: [0.125, 0], gains: [-1.2, 0, 0, 1.3], back: [0.125, 0], readout: [1.3, 0] },
];

const close = (a: number, b: number, what: string) => expect(Math.abs(a - b), `${what}: ${a} vs ${b}`).toBeLessThanOrEqual(1e-6);
const notNegZero = (v: number, what: string) => expect(Object.is(v, -0), `${what} is −0`).toBe(false);

describe("D-06 voice-colour pad", () => {
  it.each(rows)("position $xy", ({ xy, gains, back, readout }) => {
    const out = withVoiceColor(defaultBands(), xy[0], xy[1]);
    const slots = [COLOR_SLOTS.lowTilt, COLOR_SLOTS.mud, COLOR_SLOTS.presence, COLOR_SLOTS.highTilt];
    slots.forEach((slot, i) => {
      close(out[slot]!.gainDb, gains[i]!, `slot ${slot}`);
      notNegZero(out[slot]!.gainDb, `slot ${slot}`);
    });
    // The panel bands are untouched.
    expect(out.slice(0, 4)).toEqual(defaultBands().slice(0, 4));

    const read = voiceColorXY(out);
    close(read.x, back[0], "read-back x");
    close(read.y, back[1], "read-back y");

    const text = colorReadout(read.x, read.y);
    close(text.tiltDb, readout[0], "TONE");
    close(text.presenceDb, readout[1], "PRESENCE");
    notNegZero(text.tiltDb, "TONE");
    notNegZero(text.presenceDb, "PRESENCE");
  });

  it("is neutral only when both axes are within 0.02 of the centre", () => {
    expect(isNeutralColor(0.019, -0.019)).toBe(true);
    expect(isNeutralColor(0.02, 0)).toBe(false);
    expect(isNeutralColor(0, -0.02)).toBe(false);
  });
});
