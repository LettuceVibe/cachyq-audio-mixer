/** Chapter 90 P-38: the MAIN APP colour's token function and pixel recolouring. */
import { describe, expect, it } from "vitest";
import { MAIN_TOKENS, mainTokens, recolourPixels } from "./mainColor";

const pick = (c: string) => {
  const t = mainTokens(c);
  return ["--bg-0", "--bg-2", "--border-0", "--border-1", "--text-3", "--accent", "--neon-glow", "--panel-glow", "--chip-edge", "--meter-off"].map((k) => t[k]);
};

describe("P-38 (a) the token function", () => {
  it("gives the design's own values for the stock colour, in either case", () => {
    expect(mainTokens("#8EE1BD")).toEqual(MAIN_TOKENS);
    expect(mainTokens("#8ee1bd")).toEqual(MAIN_TOKENS);
    expect(Object.keys(MAIN_TOKENS)).toHaveLength(26);
  });
  it("gives the same design in a blue, a magenta and a grey", () => {
    expect(pick("#4DA3FF")).toEqual(["#010306", "#02060C", "#02234F", "#00409B", "#5B7CA2", "#70B5FF", "#005CBB", "#004FA6", "#0458D0", "#041934"]);
    expect(pick("#FF4FD8")).toEqual(["#060104", "#0C0209", "#4F023A", "#9B006E", "#A25B91", "#FF70DF", "#BB0093", "#A60080", "#D00495", "#340427"]);
    expect(pick("#808080")).toEqual(["#040404", "#070707", "#292929", "#4E4E4E", "#7F7F7F", "#B8B8B8", "#5E5E5E", "#535353", "#6A6A6A", "#1C1C1C"]);
    for (const v of Object.values(mainTokens("#808080"))) expect(v.slice(1, 3) === v.slice(3, 5) && v.slice(3, 5) === v.slice(5, 7), v).toBe(true);
  });
});

describe("P-38 (b) the pixel recolouring", () => {
  const px = (hexes: string[], alpha: number) => hexes.flatMap((h) => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16), alpha]);
  const out = (data: number[]) => {
    const r: string[] = [];
    for (let i = 0; i < data.length; i += 4) r.push("#" + data.slice(i, i + 3).map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase());
    return r;
  };
  const source = ["#8EE1BD", "#DBE1DE", "#05C16D", "#022E1B"];
  const run = (color: string, alpha: number) => {
    const d = px(source, alpha);
    recolourPixels(d, color);
    expect(d.filter((_, i) => i % 4 === 3)).toEqual([alpha, alpha, alpha, alpha]);
    return out(d);
  };
  it("leaves every pixel alone for the stock colour", () => {
    expect(run("#8EE1BD", 255)).toEqual(source);
  });
  it("turns the hue and scales the saturation, keeping lightness and alpha", () => {
    for (const alpha of [255, 40]) {
      expect(run("#4DA3FF", alpha)).toEqual(["#70B5FF", "#D9DFE3", "#0062C6", "#001730"]);
      expect(run("#FF4FD8", alpha)).toEqual(["#FF70DF", "#E3D9E2", "#C6009D", "#300025"]);
      expect(run("#808080", alpha)).toEqual(["#B8B8B8", "#DEDEDE", "#636363", "#181818"]);
    }
  });
});

describe("P-38 (c) the dim", () => {
  const five = (c: string | null, dim: number) => {
    const t = mainTokens(c, dim);
    return ["--bg-0", "--border-1", "--accent", "--neon-glow", "--text-3"].map((k) => t[k]);
  };
  it("scales every token's lightness and leaves hue and saturation", () => {
    expect(five(null, 0.5)).toEqual(["#010303", "#124F39", "#30B57C", "#027341", "#425C51"]);
    expect(five("#8EE1BD", 1)).toEqual(["#010101", "#072017", "#134931", "#012E1A", "#1B2521"]);
    expect(five("#4DA3FF", 0.5)).toEqual(["#010204", "#002861", "#006FE5", "#003975", "#394D65"]);
    expect(mainTokens("#8EE1BD", 0)).toEqual(MAIN_TOKENS);
  });
  it("dims the banner's coloured pixels more than its near-white ones", () => {
    const px = (hexes: string[]) => hexes.flatMap((h) => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16), 255]);
    const out = (d: number[]) => [0, 4, 8, 12].map((i) => "#" + d.slice(i, i + 3).map((v) => v.toString(16).padStart(2, "0")).join("").toUpperCase());
    const src = ["#8EE1BD", "#DBE1DE", "#05C16D", "#022E1B"];
    let d = px(src);
    recolourPixels(d, null, 1);
    // The last pixel's channels are exact halves (0.5, 11.5): half up gives 01 and 0C.
    expect(out(d)).toEqual(["#134931", "#99AAA1", "#01301B", "#010C07"]);
    d = px(src);
    recolourPixels(d, "#4DA3FF", 0.5);
    expect(out(d)).toEqual(["#006FE5", "#B6C1CA", "#003D7C", "#000E1E"]);
  });
});
