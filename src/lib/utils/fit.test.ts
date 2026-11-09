import { describe, expect, it } from "vitest";
import { MIN_ZOOM, fitZoom, rackMinWidth, shouldCompact } from "./fit";

describe("fitZoom", () => {
  it("is 1 when the window is big enough (strips stretch instead)", () => {
    expect(fitZoom(1600, 900, 1136, 650)).toBe(1);
  });
  it("shrinks to the tighter of width and height", () => {
    expect(fitZoom(568, 900, 1136, 650)).toBe(0.5);
    expect(fitZoom(1600, 325, 1136, 650)).toBe(0.5);
    expect(fitZoom(852, 520, 1136, 650)).toBe(0.75);
  });
  it("floors so the content never overflows by a rounding pixel", () => {
    const z = fitZoom(1000, 900, 1136, 650);
    expect(1136 * z).toBeLessThanOrEqual(1000);
  });
  it("has a floor, and ignores nonsense sizes", () => {
    expect(fitZoom(50, 50, 1136, 650)).toBe(MIN_ZOOM);
    // The narrowest window still fits the default layout.
    expect(1216 * fitZoom(320, 900, 1216, 650)).toBeLessThanOrEqual(320);
    expect(fitZoom(0, 900, 1136, 650)).toBe(1);
  });
});

describe("shouldCompact", () => {
  it("compacts a small window even when width is the limit (535×295 seen live)", () => {
    expect(shouldCompact(535, 295, 1216, 650)).toBe(true);
    expect(shouldCompact(900, 900, 1216, 650)).toBe(true); // 0.74, width-bound
  });
  it("compacts a short window where height binds", () => {
    expect(shouldCompact(1600, 600, 1216, 650)).toBe(true); // 0.92, height-bound
  });
  it("stays full-size when there is room or only a slight squeeze on width", () => {
    expect(shouldCompact(1920, 1080, 1216, 650)).toBe(false);
    expect(shouldCompact(1100, 900, 1216, 650)).toBe(false); // 0.90, width-bound
  });
});

describe("rackMinWidth", () => {
  it("adds strips, gaps between strips and groups, and padding", () => {
    // Default layout: 2 hardware, 3 virtual (128 px), 4 buses (96 px).
    const w = rackMinWidth(
      [
        { strips: [128, 128], label: 70 },
        { strips: [128, 128, 128], label: 50 },
        { strips: [96, 96, 96, 96], label: 50 },
      ],
      8,
      16,
      16,
    );
    expect(w).toBe(264 + 400 + 408 + 2 * 16 + 2 * 16);
  });
  it("an empty group still takes its label's width", () => {
    expect(rackMinWidth([{ strips: [], label: 70 }], 8, 16, 16)).toBe(70 + 32);
  });
});
