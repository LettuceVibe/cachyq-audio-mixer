/** Chapter 90 P-36 (b): the wordmark's place in the banner (the pure function). */
import { describe, expect, it } from "vitest";
import { placeWordmark } from "./banner";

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
