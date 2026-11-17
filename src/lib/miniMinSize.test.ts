import { describe, expect, it } from "vitest";
import { FULL_MIN_MIXER, MINI_MIN_MIXER, minWindowSize } from "./window";

describe("window minimum by layout", () => {
  it("full layout: the preview's size the owner picked, plus the margins", () => {
    expect(minWindowSize(false)).toEqual({ width: FULL_MIN_MIXER.width + 12, height: FULL_MIN_MIXER.height + 12 });
    expect(minWindowSize(false)).toEqual({ width: 649, height: 286 });
  });

  it("Mini: the size the owner picked (mixer 484 × 357), plus the margins", () => {
    expect(minWindowSize(true)).toEqual({ width: MINI_MIN_MIXER.width + 12, height: MINI_MIN_MIXER.height + 12 });
    expect(minWindowSize(true)).toEqual({ width: 496, height: 369 });
  });
});
