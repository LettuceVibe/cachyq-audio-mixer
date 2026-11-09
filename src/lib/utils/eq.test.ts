/** Chapter 90 D-07 and D-08: adding and removing panel bands (chapter 40 §4). */
import { describe, expect, it } from "vitest";
import { bell, defaultBands } from "../../test/fixtures";
import { addPanelBand, removePanelBand, userBandIndices } from "./eq";

describe("D-07 add band", () => {
  it("fills the widest gaps in order, then refuses", () => {
    const colour = defaultBands().slice(4, 8);
    let bands = defaultBands();
    expect(userBandIndices(bands)).toEqual([0, 1, 2, 3]);

    const expected = [1000, 45, 200, 4472, 632, 1581, 12649, 30];
    expected.forEach((freq, i) => {
      const next = addPanelBand(bands);
      expect(next, `add #${i + 1}`).not.toBeNull();
      bands = next!;
      expect(bands).toHaveLength(9 + i);
      expect(bands[8 + i]).toEqual(bell(freq, 0, 1));
      expect(bands.slice(4, 8), "slots 4–7 unchanged").toEqual(colour);
      if (i === 0) expect(userBandIndices(bands)).toEqual([0, 1, 2, 3, 8]);
    });

    expect(bands).toHaveLength(16);
    expect(userBandIndices(bands)).toHaveLength(12);
    expect(addPanelBand(bands), "ninth add").toBeNull();
  });
});

describe("D-08 remove band", () => {
  const ten = () => [...defaultBands(), bell(1000, 3), bell(45, -2)];

  it("removes an extra band and closes the gap", () => {
    const out = removePanelBand(ten(), 8);
    expect(out).toHaveLength(9);
    expect(out[8]).toEqual(bell(45, -2));
  });

  it("leaves fixed and colour slots alone", () => {
    expect(removePanelBand(ten(), 2)).toEqual(ten());
    expect(removePanelBand(ten(), 5)).toEqual(ten());
  });
});
