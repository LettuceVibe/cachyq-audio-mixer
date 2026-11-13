import { describe, expect, it } from "vitest";
import { FULL_MIN_MIXER, MINI_MIN_MIXER_H, WINDOW_MIN, minWindowSize } from "./window";

describe("window minimum by layout", () => {
  it("full layout: the preview's size the owner picked, plus the margins", () => {
    expect(minWindowSize(false)).toEqual({ width: FULL_MIN_MIXER.width + 12, height: FULL_MIN_MIXER.height + 12 });
    expect(minWindowSize(false)).toEqual({ width: 649, height: 286 });
  });

  it("Mini: raises the height only", () => {
    expect(minWindowSize(true)).toEqual({ width: WINDOW_MIN.width, height: MINI_MIN_MIXER_H + 12 });
    expect(minWindowSize(true).height).toBe(369);
  });
});
