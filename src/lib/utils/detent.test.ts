import { describe, expect, it } from "vitest";
import { DETENT_PX, Detent, crosses, snapPx, stepTo } from "./detent";

const PER_PX = 0.01;

/** Drag 1 px at a time, returning the value after each pixel. */
function drag(d: Detent, start: number, px: number): number[] {
  const out: number[] = [];
  let v = start;
  for (let i = 0; i < Math.abs(px); i++) {
    v = d.step(v, Math.sign(px), PER_PX);
    out.push(v);
  }
  return out;
}

describe("Detent", () => {
  it("parks on the default when a drag passes over it, then moves on", () => {
    const d = new Detent(0.5);
    d.begin(0.45);
    const vals = drag(d, 0.45, 5 + DETENT_PX + 3);
    expect(vals[4]).toBeCloseTo(0.5); // arrived
    expect(vals.filter((v) => Math.abs(v - 0.5) < 1e-9)).toHaveLength(DETENT_PX + 1);
    expect(vals.at(-1)).toBeCloseTo(0.53); // 3 px past the detent
  });

  it("starting on the default also holds before leaving", () => {
    const d = new Detent(0.5);
    d.begin(0.5);
    const vals = drag(d, 0.5, -(DETENT_PX + 2));
    expect(vals[DETENT_PX - 1]).toBeCloseTo(0.5);
    expect(vals.at(-1)).toBeCloseTo(0.48);
  });

  it("a single large move straight past the default only loses the detent width", () => {
    const d = new Detent(0.5);
    d.begin(0.4);
    expect(d.step(0.4, 30, PER_PX)).toBeCloseTo(0.4 + (30 - DETENT_PX) * PER_PX);
  });

  it("doesn't interfere away from the default", () => {
    const d = new Detent(0.5);
    d.begin(0.1);
    expect(d.step(0.1, 10, PER_PX)).toBeCloseTo(0.2);
    expect(d.step(0.2, -5, PER_PX)).toBeCloseTo(0.15);
  });
});

describe("stepTo / crosses / snapPx", () => {
  it("wheel and arrow steps stop on the default when passing it", () => {
    expect(stepTo(0.48, 0.53, 0.5)).toBe(0.5);
    expect(stepTo(0.53, 0.48, 0.5)).toBe(0.5);
    expect(stepTo(0.5, 0.55, 0.5)).toBe(0.55); // leaving is free
    expect(stepTo(0.1, 0.2, 0.5)).toBe(0.2);
  });

  it("crosses ignores steps that start on the target", () => {
    expect(crosses(0.5, 0.6, 0.5)).toBe(false);
    expect(crosses(0.4, 0.5, 0.5)).toBe(true);
  });

  it("snapPx is a small screen-space window", () => {
    expect(snapPx(103, 100)).toBe(true);
    expect(snapPx(105, 100)).toBe(false);
  });
});
