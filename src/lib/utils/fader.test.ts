/** Chapter 90 D-01 to D-04 and the interface half of W-08: the fader's taper,
 *  readout, scale and steps (chapter 40 §5). */
import { describe, expect, it } from "vitest";
import {
  dbFromPos,
  formatGain,
  keyStepDb,
  posFromDb,
  scaleTicks,
  trackPressDb,
  wheelStepDb,
  wireDb,
} from "./fader";

const near = (actual: number, expected: number, tol: number, what: string) =>
  expect(Math.abs(actual - expected), `${what}: ${actual} vs ${expected}`).toBeLessThanOrEqual(tol);

describe("D-01 fader taper", () => {
  it("matches the position → dB table", () => {
    const table: Array<[number, number]> = [
      [0.001, -71.725],
      [0.04, -61],
      [0.08, -50],
      [0.2, -39.0909],
      [0.3, -30],
      [0.45, -19.2],
      [0.55, -12],
      [0.65, -6.7826],
      [0.78, 0],
      [0.9, 6.5455],
      [1, 12],
      [1.2, 12],
    ];
    expect(dbFromPos(0)).toBe(-Infinity);
    for (const [p, db] of table) near(dbFromPos(p), db, 1e-3, `dB at p ${p}`);
  });

  it("matches the dB → position table", () => {
    const table: Array<[number, number]> = [
      [-Infinity, 0],
      [-80, 0],
      [-72, 0],
      [-71, 0.0036],
      [-60, 0.0436],
      [-50, 0.08],
      [-40, 0.19],
      [-30, 0.3],
      [-20, 0.4389],
      [-12, 0.55],
      [-6, 0.665],
      [0, 0.78],
      [6, 0.89],
      [12, 1],
      [20, 1],
    ];
    for (const [db, p] of table) near(posFromDb(db), p, 1e-4, `p at ${db} dB`);
  });

  it("round-trips position → dB → position", () => {
    for (let k = 1; k <= 50; k++) {
      const p = k * 0.02;
      near(posFromDb(dbFromPos(p)), p, 1e-5, `p ${p}`);
    }
  });

  it("round-trips dB → position → dB", () => {
    for (let db = -71; db <= 11.5; db += 1.5) near(dbFromPos(posFromDb(db)), db, 1e-4, `${db} dB`);
  });

  it("is strictly increasing", () => {
    let last = dbFromPos(0.01);
    for (let k = 2; k <= 100; k++) {
      const db = dbFromPos(k / 100);
      expect(db, `p ${k / 100}`).toBeGreaterThan(last);
      last = db;
    }
  });

  it("has unity at 0.78 and 0.45 of travel between ±12 dB", () => {
    near(posFromDb(0), 0.78, 0.005, "p(0 dB)");
    expect(dbFromPos(0.78)).toBe(0);
    near(posFromDb(12) - posFromDb(-12), 0.45, 1e-9, "p(+12) − p(−12)");
  });

  it("clamps out-of-range input", () => {
    expect(dbFromPos(2)).toBe(12);
    expect(dbFromPos(-1)).toBe(-Infinity);
    expect(posFromDb(99)).toBe(1);
    expect(posFromDb(-999)).toBe(0);
  });
});

describe("D-02 gain readout", () => {
  it("formats every column of the table", () => {
    const table: Array<[number, string]> = [
      [-Infinity, "-∞"],
      [-72, "-∞"],
      [-71, "-∞"],
      [-70.95, "-71.0"],
      [-70.9, "-70.9"],
      [-6.25, "-6.3"],
      [-6.24, "-6.2"],
      [0, "0.0"],
      [0.04, "+0.0"],
      [3, "+3.0"],
      [12, "+12.0"],
    ];
    for (const [db, text] of table) expect(formatGain(db), `${db} dB`).toBe(text);
  });
});

describe("D-03 scale ticks", () => {
  it("places the ticks of a 200 px scale", () => {
    const ticks = scaleTicks(200);
    const want: Array<[number, number, string]> = [
      [12, 0, "12"],
      [6, 22, "6"],
      [0, 44, "0"],
      [-6, 67, "6"],
      [-12, 90, "12"],
      [-20, 112.22, "20"],
      [-30, 140, "30"],
      [-40, 162, "40"],
      [-60, 191.27, "60"],
    ];
    expect(ticks.map((t) => t.db)).toEqual(want.map((w) => w[0]));
    ticks.forEach((t, i) => {
      near(t.y, want[i]![1], 0.01, `y of ${t.db} dB`);
      expect(t.label).toBe(want[i]![2]);
    });
  });
});

describe("D-04 fader keyboard, wheel and track press", () => {
  it("steps with the arrow keys and stops on unity", () => {
    near(keyStepDb(0, "ArrowUp", false), 0.5, 1e-9, "up");
    near(keyStepDb(0, "ArrowUp", true), 0.1, 1e-9, "Shift up");
    expect(keyStepDb(-0.3, "ArrowUp", false)).toBe(0);
    near(keyStepDb(-Infinity, "ArrowUp", false), -71.5, 1e-9, "up from −∞");
  });

  it("pages, and jumps with Home and End", () => {
    expect(keyStepDb(10, "PageUp", false)).toBe(12);
    expect(keyStepDb(-20, "Home", false)).toBe(0);
    expect(keyStepDb(-20, "End", false)).toBe(-Infinity);
  });

  it("moves one wheel notch from unity", () => {
    near(wheelStepDb(0, 1, false), 0.3247, 1e-4, "notch up");
    near(wheelStepDb(0, -1, false), -0.3106, 1e-4, "notch down");
  });

  it("lands a track press near unity on exactly 0 dB", () => {
    // Unity sits 44 px from the top of a 200 px track; 3 px away snaps, 8 px does not.
    expect(trackPressDb(41, 200, false)).toBe(0);
    expect(trackPressDb(47, 200, false)).toBe(0);
    expect(trackPressDb(52, 200, false)).not.toBe(0);
    // Horizontal tracks measure from the left: unity at 156 px of 200.
    expect(trackPressDb(158, 200, true)).toBe(0);
  });
});

describe("W-08 silence on the wire (interface half)", () => {
  it("sends a finite value at or below −71 dB for −∞", () => {
    for (const db of [-Infinity, dbFromPos(0), keyStepDb(-12, "End", false)]) {
      const wire = wireDb(db);
      expect(Number.isFinite(wire), `wire value for ${db}`).toBe(true);
      expect(wire).toBeLessThanOrEqual(-71);
      expect(JSON.stringify({ db: wire })).not.toContain("null");
    }
  });

  it("leaves ordinary gains alone", () => {
    expect(wireDb(-6)).toBe(-6);
    expect(wireDb(12)).toBe(12);
  });
});
