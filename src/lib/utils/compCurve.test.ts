/** Chapter 90 D-11: the compressor curve (chapter 40 §12). */
import { describe, expect, it } from "vitest";
import { defaultComp } from "../../test/fixtures";
import { compOut, compX, compY, ratioFromPointer, resetCurve, slopeDragRatio } from "./compCurve";

describe("D-11 compressor curve", () => {
  it("matches the transfer vectors", () => {
    const a: Array<[number, number]> = [
      [-60, -60],
      [-30, -30],
      [-18, -18],
      [-12, -16.5],
      [-6, -15],
      [0, -13.5],
    ];
    for (const [i, o] of a) expect(compOut(i, -18, 4, 0), `in ${i}, T −18 R 4`).toBeCloseTo(o, 9);
    const b: Array<[number, number]> = [
      [-60, -57],
      [-30, -27],
      [-10, -17],
      [0, -12],
    ];
    for (const [i, o] of b) expect(compOut(i, -30, 2, 3), `in ${i}, T −30 R 2 M +3`).toBeCloseTo(o, 9);
  });

  it("matches the axis vectors", () => {
    expect(compX(-18)).toBe(105);
    expect(compY(-18)).toBe(45);
    expect(compX(0)).toBe(150);
    expect(compY(-60)).toBe(150);
    expect(compX(-60)).toBe(0);
  });

  // Chapter 40 §12.3: these vectors are for the ratio formula before the snap.
  it("picks the ratio through the pointer", () => {
    const rows: Array<[number, number, number, number]> = [
      [-6, -12, 0, 2],
      [-6, -15, 0, 4],
      [-17, -17, 0, 2],
      [-6, -20, 0, 20],
      [-6, -17.95, 0, 20],
      [0, -9, 3, 3],
    ];
    for (const [lx, ly, m, r] of rows) expect(ratioFromPointer(lx, ly, -18, m), `pointer (${lx}, ${ly}) M ${m}`).toBe(r);
  });

  // Chapter 40 §12.3 snap table: the slope drag, snap applied, at zoom 1
  // (2.5 screen px per dB). The snap distance is strict: 4 px does not snap.
  it("snaps the slope drag to 4:1 near the 4:1 curve", () => {
    const rows: Array<[number, number, number, number]> = [
      [-17, -17, 0, 4],
      [0, -9, 3, 4],
      [-6, -16.2, 0, 4],
      [-6, -14, 0, 4],
      [-6, -16.8, 0, 10],
      [-6, -13.2, 0, 2.5],
    ];
    for (const [lx, ly, m, r] of rows) expect(slopeDragRatio(lx, ly, -18, m), `pointer (${lx}, ${ly}) M ${m}`).toBe(r);
  });

  it("measures the snap distance in screen px", () => {
    // 1.2 dB off the 4:1 curve is 3 px at zoom 1 (snaps) but 1.5 px at zoom
    // 0.5 (snaps) and 6 px at zoom 2 (does not: formula gives 6.7).
    expect(slopeDragRatio(-6, -16.2, -18, 0, 0.5)).toBe(4);
    expect(slopeDragRatio(-6, -16.2, -18, 0, 2)).toBe(6.7);
  });

  it("resets on double-click without switching on or off", () => {
    for (const enabled of [false, true]) {
      const comp = { ...defaultComp(), enabled, thresholdDb: -30, ratio: 2.5, makeupDb: 6, attackMs: 5 };
      const out = resetCurve(comp);
      expect(out).toMatchObject({ enabled, thresholdDb: -18, ratio: 4, makeupDb: 0, attackMs: 5 });
    }
  });
});
