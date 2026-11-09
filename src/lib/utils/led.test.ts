import { describe, expect, it } from "vitest";
import {
  CLASSIC,
  LED_COUNT,
  classicPalette,
  ensurePalette,
  firePalette,
  gradientPalette,
  hexToHsv,
  hsvToHex,
  icePalette,
  ledBottomDb,
  litLeds,
  mix,
  multiStop,
  normalizeHex,
  rainbowPalette,
  samePalette,
  solidPalette,
  stripesPalette,
  withAlpha,
} from "./led";

describe("litLeds", () => {
  it("lights nothing at or below the floor, and everything at 0 dB", () => {
    expect(litLeds(-60)).toBe(0);
    expect(litLeds(-90)).toBe(0);
    expect(litLeds(-Infinity)).toBe(0);
    expect(litLeds(Number.NaN)).toBe(0);
    expect(litLeds(0)).toBe(LED_COUNT);
    expect(litLeds(6)).toBe(LED_COUNT);
  });

  /** A light turns on when the level reaches its top edge, so the last one is
   *  0 dBFS itself — the clip point. */
  it("is 0.8 dB per light, so each edge lights exactly one more", () => {
    expect(litLeds(-59.2)).toBe(1);
    expect(litLeds(-59.21)).toBe(0);
    expect(litLeds(-30)).toBe(37); // (-30 + 60) / 0.8 = 37.5
    expect(litLeds(-0.81)).toBe(LED_COUNT - 2);
    expect(litLeds(-0.8)).toBe(LED_COUNT - 1);
    expect(litLeds(-0.01)).toBe(LED_COUNT - 1);
    expect(litLeds(0)).toBe(LED_COUNT);
  });

  it("agrees with ledBottomDb: light i is lit once the level reaches the top of it", () => {
    for (let i = 0; i < LED_COUNT; i++) {
      expect(litLeds(ledBottomDb(i + 1) + 1e-6)).toBeGreaterThanOrEqual(i + 1);
      expect(litLeds(ledBottomDb(i) + 1e-6)).toBeLessThanOrEqual(i + 1);
    }
  });
});

describe("colours", () => {
  it("normalizes like the Rust side", () => {
    expect(normalizeHex("#ffb020")).toBe("#FFB020");
    expect(normalizeHex(" #AbC ")).toBe("#AABBCC");
    for (const bad of ["", "#", "ffb020", "#ffb02", "#ffb0200", "#gggggg", "red", "#12 456"]) {
      expect(normalizeHex(bad), bad).toBeNull();
    }
  });

  it("mixes straight in RGB", () => {
    expect(mix("#000000", "#FFFFFF", 0.5)).toBe("#808080");
    expect(mix("#FF0000", "#0000FF", 0)).toBe("#FF0000");
    expect(mix("#FF0000", "#0000FF", 1)).toBe("#0000FF");
  });

  it("converts the primaries between HSV and hex", () => {
    expect(hsvToHex(0, 1, 1)).toBe("#FF0000");
    expect(hsvToHex(120, 1, 1)).toBe("#00FF00");
    expect(hsvToHex(240, 1, 1)).toBe("#0000FF");
    expect(hsvToHex(60, 1, 1)).toBe("#FFFF00");
    expect(hsvToHex(0, 0, 1)).toBe("#FFFFFF");
    expect(hsvToHex(300, 1, 0)).toBe("#000000");
    expect(hsvToHex(-120, 1, 1)).toBe("#0000FF"); // hue wraps
  });

  it("round-trips colours through HSV", () => {
    for (const hex of ["#FFB020", "#2BD96A", "#123456", "#FF453A", "#808080", "#000000", "#FFFFFF"]) {
      const [h, s, v] = hexToHsv(hex);
      expect(hsvToHex(h, s, v), hex).toBe(hex);
    }
  });

  it("gives grey no saturation", () => {
    const [, s, v] = hexToHsv("#808080");
    expect(s).toBe(0);
    expect(v).toBeCloseTo(0.502, 2);
  });

  it("formats an unlit colour as rgba", () => {
    expect(withAlpha("#FF8000", 0.14)).toBe("rgba(255,128,0,0.14)");
  });
});

describe("palettes", () => {
  it("every pattern is exactly 75 valid colours", () => {
    const all = [
      classicPalette(),
      solidPalette("#33CCFF"),
      gradientPalette("#000000", "#FFFFFF"),
      rainbowPalette(),
      stripesPalette("#FF0000", "#0000FF"),
      firePalette(),
      icePalette(),
    ];
    for (const p of all) {
      expect(p).toHaveLength(LED_COUNT);
      for (const c of p) expect(normalizeHex(c), c).toBe(c);
    }
  });

  /** The meters have always turned amber at -18 dB and red at -6 dB. */
  it("classic keeps the old zone boundaries", () => {
    const p = classicPalette();
    expect(p.filter((c) => c === CLASSIC.green)).toHaveLength(52);
    expect(p.filter((c) => c === CLASSIC.amber)).toHaveLength(15);
    expect(p.filter((c) => c === CLASSIC.red)).toHaveLength(8);
    expect(p[0]).toBe(CLASSIC.green);
    expect(p[51]).toBe(CLASSIC.green);
    expect(p[52]).toBe(CLASSIC.amber);
    expect(p[66]).toBe(CLASSIC.amber);
    expect(p[67]).toBe(CLASSIC.red);
    expect(p[74]).toBe(CLASSIC.red);
  });

  it("a gradient runs from the first colour at the quiet end to the second at the loud end", () => {
    const p = gradientPalette("#000000", "#FFFFFF");
    expect(p[0]).toBe("#000000");
    expect(p[LED_COUNT - 1]).toBe("#FFFFFF");
    expect(p[37]).toBe("#808080");
  });

  it("rainbow goes from blue (quiet) to red (loud)", () => {
    const p = rainbowPalette();
    expect(p[0]).toBe("#0000FF");
    expect(p[LED_COUNT - 1]).toBe("#FF0000");
  });

  it("stripes alternate in blocks, starting with the first colour", () => {
    const p = stripesPalette("#111111", "#222222", 5);
    expect(p.slice(0, 5)).toEqual(Array(5).fill("#111111"));
    expect(p.slice(5, 10)).toEqual(Array(5).fill("#222222"));
    expect(p[10]).toBe("#111111");
  });

  it("multi-stop hits each stop's colour at its position", () => {
    const p = multiStop([
      [0, "#FF0000"],
      [0.5, "#00FF00"],
      [1, "#0000FF"],
    ]);
    expect(p[0]).toBe("#FF0000");
    expect(p[37]).toBe("#00FF00"); // 37 / 74 = 0.5
    expect(p[74]).toBe("#0000FF");
  });

  it("fire and ice end white-hot", () => {
    expect(firePalette()[LED_COUNT - 1]).toBe("#FFFFFF");
    expect(icePalette()[LED_COUNT - 1]).toBe("#FFFFFF");
  });

  it("compares palettes ignoring case", () => {
    expect(samePalette(["#abcdef"], ["#ABCDEF"])).toBe(true);
    expect(samePalette(["#abcdef"], ["#ABCDEE"])).toBe(false);
    expect(samePalette(["#000000"], ["#000000", "#000000"])).toBe(false);
  });

  it("falls back to classic for a damaged palette", () => {
    const fallback = classicPalette();
    expect(ensurePalette(undefined, fallback)).toBe(fallback);
    expect(ensurePalette([], fallback)).toBe(fallback);
    expect(ensurePalette(Array(LED_COUNT - 1).fill("#000000"), fallback)).toBe(fallback);
    expect(ensurePalette([...Array(LED_COUNT - 1).fill("#000000"), "bogus"], fallback)).toBe(fallback);
    const ok = solidPalette("#abc");
    expect(ensurePalette(ok, fallback)).toEqual(Array(LED_COUNT).fill("#AABBCC"));
  });
});
