import { describe, expect, it } from "vitest";
import { dragDelta, MAX_LOCKED_STEP } from "./vdrag";

describe("dragDelta", () => {
  it("is the change in position when the cursor moves (up and right positive)", () => {
    expect(dragDelta(false, false, 90, 100, -10)).toBe(10); // moved up 10 px: raises
    expect(dragDelta(false, false, 110, 100, 10)).toBe(-10); // down: lowers
    expect(dragDelta(true, false, 110, 100, 10)).toBe(10); // right: raises
    expect(dragDelta(true, false, 90, 100, -10)).toBe(-10);
  });

  it("is the browser's movement counter under lock (mouse up raises, down lowers)", () => {
    expect(dragDelta(false, true, 100, 100, -7)).toBe(7);
    expect(dragDelta(false, true, 100, 100, 7)).toBe(-7);
    expect(dragDelta(true, true, 100, 100, 7)).toBe(7);
    expect(dragDelta(true, true, 100, 100, -7)).toBe(-7);
  });

  /** The knob-does-nothing case: the browser holds the cursor still but does
   *  not say the lock is on the knob. A frozen position must not mean "no motion". */
  it("uses the counter whenever the position stands still, lock or not", () => {
    expect(dragDelta(false, false, 100, 100, -5)).toBe(5);
    expect(dragDelta(false, false, 100, 100, 5)).toBe(-5);
    expect(dragDelta(false, false, 100, 100, 0)).toBe(0);
  });

  it("ignores the reported position while a lock is active", () => {
    // Some implementations keep warping the hidden cursor; only the counter counts.
    expect(dragDelta(false, true, 40, 100, 3)).toBe(-3);
    expect(dragDelta(false, true, 160, 100, 0)).toBe(0);
  });

  it("drops the one big jump some browsers report as the lock engages", () => {
    expect(dragDelta(false, true, 100, 100, MAX_LOCKED_STEP + 1)).toBe(0);
    expect(dragDelta(false, true, 100, 100, -400)).toBe(0);
    expect(dragDelta(false, true, 100, 100, -MAX_LOCKED_STEP)).toBe(MAX_LOCKED_STEP);
    expect(dragDelta(false, true, 100, 100, Number.NaN)).toBe(0);
  });
});
