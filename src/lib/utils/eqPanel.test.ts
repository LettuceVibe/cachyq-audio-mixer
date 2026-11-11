/** Chapter 90 D-10 (EQ panel numbers, chapter 40 §11.3) and the pure parts
 *  of P-03 to P-06 and P-08 (chapter 10 rules for the EQ panel). */
import { describe, expect, it } from "vitest";
import type { EqBand, EqPreset } from "../types";
import { bell, defaultBands, eqOff } from "../../test/fixtures";
import {
  addBand,
  bandChip,
  canAddBand,
  deleteSelected,
  dragBand,
  dragFrequency,
  fixedBandRange,
  freqText,
  presetSaveLabel,
  removeBand,
  resetAllBands,
  sortFixedBands,
  wheelBand,
  wheelQ,
  zeroBandGain,
} from "./eqPanel";

describe("D-10 EQ panel numbers", () => {
  it("steps Q with the wheel", () => {
    const rows: Array<[number, number, number]> = [
      [1, 1.15, 0.87],
      [0.7, 0.81, 0.61],
      [9.5, 10, 8.26],
      [0.1, 0.12, 0.1],
      [10, 10, 8.7],
    ];
    for (const [q, up, down] of rows) {
      expect(wheelQ(q, true), `Q ${q} up`).toBe(up);
      expect(wheelQ(q, false), `Q ${q} down`).toBe(down);
    }
  });

  it("prints frequencies", () => {
    const rows: Array<[number, string]> = [
      [20, "20"],
      [45, "45"],
      [999, "999"],
      [1000, "1.0k"],
      [2500, "2.5k"],
      [4472, "4.5k"],
      [9999, "10.0k"],
      [10000, "10k"],
      [12649, "13k"],
      [20000, "20k"],
    ];
    for (const [f, text] of rows) expect(freqText(f), `${f} Hz`).toBe(text);
  });

  it("writes the band chip", () => {
    expect(bandChip({ kind: "low_shelf", freqHz: 100, gainDb: 0, q: 0.7 })).toEqual({ kind: "LOW", detail: "100Hz 0.0dB Q0.7" });
    expect(bandChip(bell(400, 3, 1))).toEqual({ kind: "PEAK", detail: "400Hz +3.0dB Q1.0" });
    expect(bandChip({ kind: "high_shelf", freqHz: 800, gainDb: -2.25, q: 0.7 }).kind).toBe("HIGH");
    expect(bandChip(bell(400, -2.26, 1.26)).detail).toBe("400Hz -2.3dB Q1.3");
  });

  it("writes the band chip's frequency as the frequency text plus Hz", () => {
    expect(bandChip(bell(2500, 0, 1)).detail).toBe("2.5kHz 0.0dB Q1.0");
    expect(bandChip(bell(10000, 0, 1)).detail).toBe("10kHz 0.0dB Q1.0");
    expect(bandChip(bell(999, 0, 1)).detail).toBe("999Hz 0.0dB Q1.0");
    expect(bandChip({ kind: "high_shelf", freqHz: 12649, gainDb: 1.5, q: 0.7 }).detail).toBe("13kHz +1.5dB Q0.7");
  });

  it("limits a fixed band between its neighbours", () => {
    const bands = defaultBands();
    const [lo, hi] = fixedBandRange(bands, 1);
    expect(lo).toBeCloseTo(110, 6);
    expect(hi).toBeCloseTo(2272.73, 2);
    expect(dragFrequency(bands, 1, 50)).toBe(110);
    expect(fixedBandRange(bands, 0)[0]).toBe(20);
    expect(fixedBandRange(bands, 3)[1]).toBe(20000);
  });

  it("lets the lower limit win when the limits cross", () => {
    const bands = defaultBands();
    bands[0] = { ...bands[0]!, freqHz: 1000 };
    bands[2] = { ...bands[2]!, freqHz: 1100 };
    const [lo, hi] = fixedBandRange(bands, 1);
    expect(lo).toBeCloseTo(1100, 6);
    expect(hi).toBeGreaterThanOrEqual(lo);
  });

  it("re-sorts out-of-order fixed bands on opening", () => {
    const shuffled: EqBand[] = [
      { kind: "low_shelf", freqHz: 2500, gainDb: 1, q: 0.7 },
      { kind: "peak", freqHz: 400, gainDb: 2, q: 1.5 },
      { kind: "peak", freqHz: 100, gainDb: 3, q: 2 },
      { kind: "high_shelf", freqHz: 8000, gainDb: 4, q: 0.7 },
      ...defaultBands().slice(4),
    ];
    const out = sortFixedBands(shuffled);
    expect(out.slice(0, 4).map((b) => b.freqHz)).toEqual([100, 400, 2500, 8000]);
    // Each slot keeps its kind, gain and Q.
    out.slice(0, 4).forEach((b, i) => {
      expect(b.kind).toBe(shuffled[i]!.kind);
      expect(b.gainDb).toBe(shuffled[i]!.gainDb);
      expect(b.q).toBe(shuffled[i]!.q);
    });
    expect(out.slice(4)).toEqual(shuffled.slice(4));
  });

  it("rounds a drag's result", () => {
    const eq = eqOff([...defaultBands(), bell(1000)]);
    const out = dragBand(eq, 8, 1234.6, 19.37).bands[8]!;
    expect(out.freqHz).toBe(1235);
    expect(out.gainDb).toBe(18);
    expect(dragBand(eq, 8, 5, -3.14).bands[8]!).toMatchObject({ freqHz: 20, gainDb: -3.1 });
  });
});

describe("P-03 the reset icon (RESET until 2026-11-11)", () => {
  it("restores the four main bands only", () => {
    const bands = defaultBands();
    bands[1] = bell(700, 5, 3);
    bands[5] = { ...bands[5]!, gainDb: -2.5 };
    const eq = eqOff([...bands, bell(1000, 2), bell(45, -3)]);
    const out = resetAllBands(eq);
    expect(out.enabled).toBe(false);
    expect(out.bands).toHaveLength(8);
    expect(out.bands.slice(0, 4)).toEqual(defaultBands().slice(0, 4));
    expect(out.bands.slice(4)).toEqual(bands.slice(4));
  });
});

describe("P-04 which edits switch the EQ on", () => {
  const withExtra = () => eqOff([...defaultBands(), bell(1000)]);

  it("drag, wheel and double-click switch it on", () => {
    expect(dragBand(withExtra(), 1, 500, 2).enabled).toBe(true);
    expect(wheelBand(withExtra(), 1, true).enabled).toBe(true);
    expect(zeroBandGain(withExtra(), 1).enabled).toBe(true);
  });

  it("adding and removing leave it off", () => {
    expect(addBand(withExtra())!.enabled).toBe(false);
    expect(removeBand(withExtra(), 8).enabled).toBe(false);
  });
});

describe("P-05 the Delete key", () => {
  const eq = () => eqOff([...defaultBands(), bell(1000, 1), bell(45, 2)]);

  it("removes the selected extra band and selects the one before", () => {
    const out = deleteSelected(eq(), 9, false);
    expect(out.eq.bands).toHaveLength(9);
    expect(out.eq.bands[8]).toEqual(bell(1000, 1));
    expect(out.selected).toBe(8);
  });

  it("does nothing while typing or with a main band selected", () => {
    expect(deleteSelected(eq(), 9, true)).toEqual({ eq: eq(), selected: 9 });
    expect(deleteSelected(eq(), 2, false)).toEqual({ eq: eq(), selected: 2 });
  });
});

describe("P-06 + BAND with 12 panel bands", () => {
  it("is disabled", () => {
    const full = [...defaultBands(), ...[1000, 45, 200, 4472, 632, 1581, 12649, 30].map((f) => bell(f))];
    expect(canAddBand(full)).toBe(false);
    expect(canAddBand(full.slice(0, 15))).toBe(true);
  });
});

describe("P-08 preset save over an existing name", () => {
  it("reads REPLACE for a name taken in another case", () => {
    const presets: EqPreset[] = Array.from({ length: 100 }, (_, i) => ({ name: `Preset ${i}`, bands: defaultBands().slice(0, 4) }));
    expect(presetSaveLabel("preset 42", presets)).toBe("REPLACE");
    expect(presetSaveLabel("Brand new", presets)).toBe("SAVE");
  });
});
