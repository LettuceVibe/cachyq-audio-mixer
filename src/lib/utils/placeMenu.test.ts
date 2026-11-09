import { describe, expect, it } from "vitest";
import { placeMenu } from "./placeMenu";

const view = { width: 800, height: 600 };
const at = (top: number, left = 10, h = 22, w = 100) => ({ top, bottom: top + h, left, right: left + w });

describe("placeMenu", () => {
  it("opens below without scrolling when the whole list fits", () => {
    expect(placeMenu(at(100), { width: 150, height: 300 }, view)).toEqual({ up: false, right: false, maxHeight: null });
  });

  it("opens above, still without scrolling, when only the top has room", () => {
    // A dropdown in the last (bus) row: 300 px of options, 70 px below.
    expect(placeMenu(at(508), { width: 150, height: 300 }, view)).toEqual({ up: true, right: false, maxHeight: null });
  });

  it("scrolls only when neither side can show every option", () => {
    // 240 px window: 92 px below the anchor, 114 above — the list (300)
    // fits neither, so it takes the roomier side and scrolls.
    const short = { width: 800, height: 240 };
    expect(placeMenu(at(120), { width: 150, height: 300 }, short)).toEqual({ up: true, right: false, maxHeight: 114 });
  });

  it("flips to the anchor's right edge rather than run off the window", () => {
    expect(placeMenu(at(100, 700), { width: 220, height: 100 }, view).right).toBe(true);
    expect(placeMenu(at(100, 10), { width: 220, height: 100 }, view).right).toBe(false);
  });
});
