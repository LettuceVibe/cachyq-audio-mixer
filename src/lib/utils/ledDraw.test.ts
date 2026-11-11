import { describe, expect, it } from "vitest";
import { LED_COUNT, classicPalette, withAlpha } from "./led";
import { MIN_PITCH, blockLeds, drawLedBar, ledGrid, type LedBar, type LedLook } from "./ledDraw";

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
  color: string;
}

/** A canvas stand-in that remembers every rectangle with the colour it was drawn in. */
function record(bar: LedBar, look: LedLook): Rect[] {
  const rects: Rect[] = [];
  const ctx = {
    fillStyle: "" as string,
    fillRect(x: number, y: number, w: number, h: number) {
      rects.push({ x, y, w, h, color: this.fillStyle });
    },
  };
  drawLedBar(ctx as unknown as CanvasRenderingContext2D, bar, look);
  return rects;
}

const lit = classicPalette();
const dim = lit.map((c) => withAlpha(c, 0.32));
const look: LedLook = { lit, dim, hold: "#FFFFFF" };
const vertical = (over: Partial<LedBar> = {}): LedBar => ({
  x: 4,
  y: 10,
  w: 8,
  h: 300,
  vertical: true,
  rms: -90,
  peak: -90,
  hold: -90,
  ...over,
});

describe("drawLedBar", () => {
  it("draws exactly 75 lights", () => {
    expect(record(vertical(), look)).toHaveLength(LED_COUNT);
    expect(record(vertical({ vertical: false, w: 300, h: 3 }), look)).toHaveLength(LED_COUNT);
  });

  it("a silent meter shows every light dim", () => {
    const rects = record(vertical(), look);
    expect(rects.every((r, i) => r.color === dim[i])).toBe(true);
  });

  it("lights as many from the quiet end as the level reaches", () => {
    const rects = record(vertical({ rms: -30, peak: -30, hold: -30 }), look); // 37 lights
    const colours = rects.map((r) => r.color);
    expect(colours.slice(0, 36)).toEqual(lit.slice(0, 36));
    expect(colours[36]).toBe("#FFFFFF"); // the held peak sits on the top lit light
    expect(colours.slice(37)).toEqual(dim.slice(37));
  });

  it("each light keeps its own colour", () => {
    const custom = Array.from({ length: LED_COUNT }, (_, i) => `#${(i + 16).toString(16).padStart(2, "0")}0000`);
    const rects = record(vertical({ rms: 0, peak: 0, hold: -90 }), { lit: custom, dim, hold: "#FFFFFF" });
    expect(rects.map((r) => r.color)).toEqual(custom);
  });

  it("shows a peak above the body as one separate lit light", () => {
    const rects = record(vertical({ rms: -50, peak: -20, hold: -90 }), look);
    const litIdx = rects.map((r, i) => (r.color === lit[i] ? i : -1)).filter((i) => i >= 0);
    expect(litIdx.slice(0, -1)).toEqual([...Array(12).keys()]); // the body: (-50 + 60) / 0.8 = 12 lights
    expect(litIdx.at(-1)).toBe(49); // litLeds(-20) = 50, so light 49 is the peak
    expect(rects[30]!.color).toBe(dim[30]); // nothing lit between body and peak
  });

  it("a held peak is drawn in the hold colour even above everything else", () => {
    const rects = record(vertical({ rms: -50, peak: -50, hold: -6 }), look);
    const holds = rects.filter((r) => r.color === "#FFFFFF");
    expect(holds).toHaveLength(1);
    expect(rects.indexOf(holds[0]!)).toBe(66); // litLeds(-6) = 67 (67.5 lights above the floor)
  });

  describe("vertical geometry", () => {
    const rects = record(vertical(), look);

    it("stacks the lights bottom-up inside the bar, quiet at the bottom", () => {
      expect(rects[0]!.y + rects[0]!.h).toBe(10 + 300); // the first light sits on the bar's floor
      for (let i = 1; i < rects.length; i++) expect(rects[i]!.y).toBeLessThan(rects[i - 1]!.y);
      expect(rects.at(-1)!.y).toBeGreaterThanOrEqual(10);
    });

    it("spans the bar's width on every light", () => {
      for (const r of rects) expect([r.x, r.w]).toEqual([4, 8]);
    });

    it("never overlaps, and leaves a one-pixel gap where lights are tall enough", () => {
      // 300 px / 75 = 4 px per light: a 3 px line and a 1 px gap.
      for (let i = 1; i < rects.length; i++) expect(rects[i - 1]!.y - (rects[i]!.y + rects[i]!.h)).toBeGreaterThanOrEqual(1);
      expect(rects[0]!.h).toBe(3);
    });

    it("draws fewer, equal blocks with a gap when the bar is too short for 75", () => {
      const tight = record(vertical({ h: 140 }), look); // 47 blocks of 2 px, 1 px apart
      expect(tight).toHaveLength(47);
      for (const r of tight) expect(r.h).toBe(2);
      for (let i = 1; i < tight.length; i++) expect(tight[i - 1]!.y - (tight[i]!.y + tight[i]!.h)).toBe(1);
      expect(tight[0]!.y + tight[0]!.h).toBeLessThanOrEqual(10 + 140);
      expect(tight.at(-1)!.y).toBeGreaterThanOrEqual(10);
    });
  });

  describe("the grid of blocks at any length (owner request, 2026-11-11)", () => {
    it("keeps every block the same size and every gap the same, inside the bar", () => {
      for (let len = 1; len <= 1500; len++) {
        const g = ledGrid(len);
        expect(g.count >= 1 && g.count <= LED_COUNT, `count at ${len}`).toBe(true);
        expect(g.block >= 1, `block at ${len}`).toBe(true);
        expect(g.start >= 0 && g.start + g.count * g.pitch - g.gap <= len, `fits at ${len}`).toBe(true);
        if (len >= MIN_PITCH) {
          expect(g.gap >= 1 && g.block >= 2, `gap and block at ${len}`).toBe(true);
          expect(g.block).toBe(g.pitch - g.gap);
        }
      }
    });
    it("shows all 75 lights once there is room, and grows the blocks with the bar", () => {
      expect(ledGrid(223).count).toBe(74);
      expect(ledGrid(224)).toEqual({ count: 75, pitch: 3, block: 2, gap: 1, start: 0 });
      expect(ledGrid(300)).toEqual({ count: 75, pitch: 4, block: 3, gap: 1, start: 0 });
      expect(ledGrid(600)).toEqual({ count: 75, pitch: 8, block: 6, gap: 2, start: 1 });
      expect(ledGrid(1407)).toEqual({ count: 75, pitch: 18, block: 13, gap: 5, start: 31 });
      expect(ledGrid(60)).toEqual({ count: 20, pitch: 3, block: 2, gap: 1, start: 0 });
    });
    it("gives each block the lights it stands for, with none left out", () => {
      for (const count of [1, 7, 20, 47, 74, 75]) {
        let next = 0;
        for (let i = 0; i < count; i++) {
          const { lo, hi } = blockLeds(i, count);
          expect(lo).toBe(next);
          expect(hi).toBeGreaterThan(lo);
          next = hi;
        }
        expect(next).toBe(LED_COUNT);
      }
    });
    it("lights a short bar in step with the level, and keeps the held peak in its colour", () => {
      const short = record(vertical({ h: 60, rms: -30, peak: -30, hold: -6 }), look); // 20 blocks
      expect(short).toHaveLength(20);
      // -30 dB lights 37 of 75: blocks whose first light is below that are lit.
      const litCount = short.filter((r) => lit.includes(r.color)).length;
      expect(litCount).toBe(10);
      expect(short.filter((r) => r.color === "#FFFFFF")).toHaveLength(1);
      expect(short.findIndex((r) => r.color === "#FFFFFF")).toBe(17); // light 66 of 75
    });
  });

  describe("horizontal geometry", () => {
    const rects = record(vertical({ vertical: false, x: 2, y: 5, w: 300, h: 3 }), look);

    it("runs left to right, quiet at the left", () => {
      expect(rects[0]!.x).toBe(2);
      for (let i = 1; i < rects.length; i++) expect(rects[i]!.x).toBeGreaterThan(rects[i - 1]!.x);
      expect(rects.at(-1)!.x + rects.at(-1)!.w).toBeLessThanOrEqual(2 + 300);
    });

    it("spans the bar's height on every light", () => {
      for (const r of rects) expect([r.y, r.h]).toEqual([5, 3]);
    });
  });
});
