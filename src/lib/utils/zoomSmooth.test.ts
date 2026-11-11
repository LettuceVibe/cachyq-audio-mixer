import { describe, expect, it } from "vitest";
import { EASE_MS, GROW_HYSTERESIS, HOLD_MS, ZoomSmoother, decide, direction, easeOut, type Size } from "./zoomSmooth";

/** A fake frame clock: frames run only when `tick` says so, 16 ms apart. */
function rig(start: Size) {
  const writes: number[] = [];
  let size = start;
  let pending: ((now: number) => void)[] = [];
  let now = 0;
  const s = new ZoomSmoother({
    write: (z) => writes.push(z),
    frame: (cb) => void pending.push(cb),
    size: () => size,
  });
  return {
    s,
    writes,
    resize(w: number, h: number) {
      size = { width: w, height: h };
    },
    /** Runs one frame; answers the value written by it (if any). */
    tick(ms = 16): number | undefined {
      now += ms;
      const run = pending;
      pending = [];
      const before = writes.length;
      for (const cb of run) cb(now);
      return writes.length > before ? writes[writes.length - 1] : undefined;
    },
    queued: () => pending.length,
    /** Runs frames until the transition ends; answers every value shown. */
    settle(): number[] {
      const shown: number[] = [];
      for (let i = 0; i < 100 && pending.length; i++) {
        const v = this.tick();
        if (v !== undefined) shown.push(v);
      }
      return shown;
    },
  };
}

describe("the zoom smoother (chapter 50 §3.5)", () => {
  it("direction: shrinking, growing, other", () => {
    const a = { width: 600, height: 300 };
    expect(direction(null, a)).toBe("other");
    expect(direction(a, a)).toBe("other");
    expect(direction(a, { width: 599, height: 300 })).toBe("shrinking");
    expect(direction(a, { width: 599, height: 299 })).toBe("shrinking");
    expect(direction(a, { width: 601, height: 300 })).toBe("growing");
    expect(direction(a, { width: 601, height: 299 })).toBe("other");
  });

  it("decide: the lock, the hysteresis, and the rest", () => {
    expect(decide(0.59, 0.55, "shrinking")).toBe(0.55);
    expect(decide(0.5, 0.55, "shrinking")).toBe(0.5);
    expect(decide(0.5, 0.55, "growing")).toBe(0.55);
    expect(decide(0.56, 0.55, "growing")).toBe(0.55);
    expect(decide(0.55 + GROW_HYSTERESIS, 0.55, "growing")).toBeCloseTo(0.57);
    expect(decide(0.6, 0.55, "other")).toBe(0.6);
    expect(decide(0.4, 0.55, "other")).toBe(0.4);
    expect(decide(0.7, null, "shrinking")).toBe(0.7);
  });

  it("writes at once for measuring; the first frame shows the target without a transition", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.55);
    expect(r.writes).toEqual([0.55]);
    expect(r.tick()).toBe(0.55);
    expect(r.queued()).toBe(0);
    expect(r.s.shown()).toBe(0.55);
  });

  it("the 629 → 628 case: shrinking, target 0.59 over 0.55 shown: 0.55 stays", () => {
    const r = rig({ width: 629, height: 315 });
    r.s.request(0.55);
    r.tick();
    r.resize(628, 314);
    r.s.request(0.59);
    expect(r.writes.at(-1)).toBe(0.59);
    expect(r.tick()).toBe(0.55);
    expect(r.s.shown()).toBe(0.55);
  });

  it("a lower target while shrinking is shown at once, eased over 120 ms, monotonic, ending on it", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.6);
    r.tick();
    r.resize(600, 300);
    r.s.request(0.5);
    const shown = r.settle();
    expect(shown.at(-1)).toBe(0.5);
    for (let i = 1; i < shown.length; i++) expect(shown[i]).toBeLessThanOrEqual(shown[i - 1]!);
    // 120 ms at 16 ms a frame: the first frame starts it, 8 more reach the end.
    expect(shown.length).toBe(Math.ceil(EASE_MS / 16) + 1);
    expect(shown[0]).toBe(0.6);
  });

  it("while growing a lower target is kept and a slightly higher one waits for 0.02", () => {
    const r = rig({ width: 600, height: 300 });
    r.s.request(0.5);
    r.tick();
    r.resize(610, 305);
    r.s.request(0.49);
    expect(r.tick()).toBe(0.5);
    r.resize(620, 310);
    r.s.request(0.51);
    expect(r.tick()).toBe(0.5);
    r.resize(630, 315);
    r.s.request(0.52);
    const shown = r.settle();
    expect(shown.at(-1)).toBeCloseTo(0.52);
  });

  it("a reversal mid-drag: shrink with the target fixed, then grow; a lower target while growing is not shown", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.55);
    r.tick();
    r.resize(630, 315);
    r.s.request(0.6); // locked while shrinking
    expect(r.tick()).toBe(0.55);
    r.resize(635, 317);
    r.s.request(0.53);
    expect(r.tick()).toBe(0.55);
  });

  it("an unchanged size or mixed directions shows the target", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.55);
    r.tick();
    r.s.request(0.7); // a column was minimised: same size
    expect(r.settle().at(-1)).toBe(0.7);
    r.resize(650, 300);
    r.s.request(0.6);
    expect(r.settle().at(-1)).toBe(0.6);
  });

  it("a new target mid-transition starts from the value then shown", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.8);
    r.tick();
    r.s.request(0.4);
    r.tick();
    const mid = r.tick()!;
    expect(mid).toBeLessThan(0.8);
    expect(mid).toBeGreaterThan(0.4);
    r.s.request(0.6);
    const shown = r.settle();
    expect(shown[0]).toBeCloseTo(mid);
    expect(shown.at(-1)).toBe(0.6);
  });

  it("with no frames (hidden window) the property holds the last write; shown again it shows it at once", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.55);
    r.tick();
    r.s.request(0.4);
    r.s.request(0.42);
    expect(r.writes.at(-1)).toBe(0.42);
    r.s.reset();
    r.resize(500, 250);
    expect(r.tick()).toBe(0.42);
    expect(r.queued()).toBe(0);
  });

  it("a pause in the drag (size unchanged under 250 ms) keeps the lock; a longer one shows the target", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.55);
    r.tick();
    r.resize(630, 315);
    r.s.request(0.54);
    r.settle();
    r.s.request(0.58); // the overflow correction, between pointer events
    expect(r.tick()).toBe(0.54);
    r.s.request(0.59);
    expect(r.tick(HOLD_MS)).toBeCloseTo(0.54 + (0.59 - 0.54) * easeOut(0));
    expect(r.settle().at(-1)).toBe(0.59);
  });

  it("P-27(d): a rise of 0.02 in float terms (0.57 over 0.55) counts, rounded to hundredths", () => {
    expect(decide(0.57, 0.55, "growing")).toBe(0.57);
    expect(decide(0.56, 0.55, "growing")).toBe(0.55);
  });

  it("P-28(a): nine frames, the ease-out curve exactly, ending on 0.70", () => {
    const r = rig({ width: 1000, height: 500 });
    r.s.request(0.8);
    r.tick();
    r.resize(900, 450);
    r.s.request(0.7);
    const shown = r.settle();
    expect(shown).toHaveLength(9);
    shown.slice(0, 8).forEach((v, i) => expect(v).toBeCloseTo(0.8 - 0.1 * (1 - (1 - (16 * i) / 120) ** 3), 9));
    expect(shown[8]).toBe(0.7);
  });

  it("P-30: a resize with the target unchanged asks for a frame; a reversal does not show a lower target", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.request(0.6);
    r.tick();
    r.resize(630, 315);
    r.s.nudge();
    expect(r.queued()).toBe(1);
    expect(r.tick()).toBe(0.6);
    r.resize(635, 318);
    r.s.request(0.58);
    expect(r.tick()).toBe(0.6);
    expect(r.queued()).toBe(0);
    r.resize(645, 323);
    r.s.request(0.63);
    expect(r.settle().at(-1)).toBe(0.63);
  });

  it("P-29(b, c): hiding ends a transition at its target; while hidden the shown zoom is the last write", () => {
    const r = rig({ width: 1000, height: 500 });
    r.s.request(0.8);
    r.tick();
    r.resize(900, 450);
    r.s.request(0.7);
    r.tick();
    r.s.hide();
    expect(r.writes.at(-1)).toBe(0.7);
    r.s.request(0.62);
    r.s.request(0.58);
    expect(r.s.shown()).toBe(0.58);
  });

  it("P-32: showing again asks for a fresh frame; with no target it asks for none", () => {
    const r = rig({ width: 640, height: 320 });
    r.s.reset();
    expect(r.queued()).toBe(0);
    r.s.request(0.55);
    r.tick();
    r.s.hide();
    r.s.request(0.7);
    r.s.reset();
    expect(r.queued()).toBe(2); // the stale request and the fresh one
    expect(r.tick()).toBe(0.7);
    expect(r.s.shown()).toBe(0.7);
    expect(r.queued()).toBe(0);
  });

  it("ease-out runs from 0 to 1", () => {
    expect(easeOut(0)).toBe(0);
    expect(easeOut(1)).toBe(1);
    expect(easeOut(0.5)).toBeGreaterThan(0.5);
  });
});
