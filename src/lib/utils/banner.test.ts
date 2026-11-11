/** Chapter 90 P-36 (b): the wordmark's place in the banner; and the skyline. */
import { describe, expect, it } from "vitest";
import { placeWordmark, skyline } from "./banner";

const W = { left: 92, leftNoDials: 38, right: 200, mark: 72, gap: 8 };

describe("P-36 the wordmark's place", () => {
  it("is centred on a wide banner", () => {
    expect(placeWordmark(1700, W)).toEqual({ x: 814, dials: true });
  });
  it("is centred between the artwork and the cluster when the centre is taken", () => {
    expect(placeWordmark(400, W)).toEqual({ x: 110, dials: true });
  });
  it("hides the dials when it does not fit beside them", () => {
    expect(placeWordmark(330, W)).toEqual({ x: 48, dials: false });
  });
  it("is hidden, with the dials, when it fits nowhere; the logo stays", () => {
    expect(placeWordmark(300, W)).toEqual({ x: null, dials: false });
  });
});

describe("the skyline", () => {
  it("is the same every time, covers the width and stays inside its height", () => {
    const a = skyline();
    expect(skyline()).toEqual(a);
    expect(a.width).toBe(4200);
    expect(a.path.startsWith("M0 30V")).toBe(true);
    const tops = [...a.path.matchAll(/V(\d+)H/g)].map((m) => Number(m[1]));
    expect(tops.length).toBeGreaterThan(100);
    // From a quarter to four fifths of the height.
    for (const t of tops) expect(t >= 6 && t <= 23, String(t)).toBe(true);
    for (const w of a.windows) {
      expect(w.y >= 0 && w.y < 30 && w.x >= 0).toBe(true);
      expect(w.o >= 0.3 && w.o <= 0.8).toBe(true);
    }
  });
});
