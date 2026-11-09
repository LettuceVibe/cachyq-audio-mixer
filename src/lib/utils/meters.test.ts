/** Chapter 90 D-12 to D-16: meter ballistics, settling, the frame-to-meter
 *  mapping, clip latches and the shared redraw loop (chapter 40 §10). */
import { describe, expect, it } from "vitest";
import type { MeterFrame } from "../types";
import { Meter, MeterBank, RedrawLoop } from "./meters";

const silence = [-90, -90, -90, -90];

describe("D-12 ballistics at 30 fps", () => {
  it("follows the worked trace", () => {
    const m = new Meter();
    m.setTargets([-6, -6, -9, -9]);
    // tick number → [peak, rms, hold]
    const trace = new Map<number, [number, number, number]>([
      [1, [-6, -57.6, -6]],
      [2, [-6, -38.16, -6]],
      [3, [-6, -26.496, -6]],
      [4, [-6, -19.498, -6]],
      [5, [-7.333, -47.699, -6]],
      [7, [-10, -74.771, -6]],
      [15, [-20.667, -89.744, -6]],
      [49, [-66, -90, -6]],
      [50, [-67.333, -90, -6.4]],
      [55, [-74, -90, -8.4]],
      [74, [-90, -90, -16]],
    ]);
    for (let k = 1; k <= 74; k++) {
      // Time in ms, kept to a tenth so 1633.3 − 133.3 is exactly the 1.5 s hold.
      m.advance(1 / 30, Math.round((k * 1000) / 3) / 10);
      if (k === 4) m.setTargets(silence);
      const want = trace.get(k);
      if (!want) continue;
      for (const ch of [0, 1]) {
        expect(Math.abs(m.peak[ch]! - want[0]), `peak at tick ${k}: ${m.peak[ch]}`).toBeLessThanOrEqual(0.01);
        expect(Math.abs(m.rms[ch]! - want[1]), `RMS at tick ${k}: ${m.rms[ch]}`).toBeLessThanOrEqual(0.01);
        expect(Math.abs(m.hold[ch]! - want[2]), `hold at tick ${k}: ${m.hold[ch]}`).toBeLessThanOrEqual(0.01);
      }
    }
  });

  it("latches clip at −0.30 dBFS, not at −0.31", () => {
    const hot = new Meter();
    hot.setTargets([-0.3, -90, -90, -90]);
    hot.advance(1 / 30, 33.3);
    expect(hot.clip).toBe(true);
    const warm = new Meter();
    warm.setTargets([-0.31, -0.31, -90, -90]);
    warm.advance(1 / 30, 33.3);
    expect(warm.clip).toBe(false);
  });
});

describe("D-13 settling at 60 Hz", () => {
  const dt = 1 / 60;
  const run = (m: Meter, ticks: number, from = 0): { last: boolean; t: number } => {
    let last = false;
    let t = from;
    for (let i = 0; i < ticks; i++) {
      t += 1000 * dt;
      last = m.advance(dt, t);
    }
    return { last, t };
  };

  it("a silent meter, once drawn, does not move", () => {
    const m = new Meter();
    const { t } = run(m, 500);
    m.marked = false;
    expect(m.advance(dt, t + 1000 * dt)).toBe(false);
  });

  it("a steady target converges and goes quiet", () => {
    const m = new Meter();
    m.setTargets([-6, -6, -12, -12]);
    const { last, t } = run(m, 600);
    expect(last).toBe(false);
    for (const ch of [0, 1]) {
      expect(Math.abs(m.peak[ch]! + 6)).toBeLessThanOrEqual(1e-5);
      expect(Math.abs(m.rms[ch]! + 12)).toBeLessThanOrEqual(1e-5);
    }
    // RMS jitter well under ε after settling.
    m.setTargets([-6, -6, -12.02, -11.98]);
    expect(m.advance(dt, t + 1000 * dt)).toBe(false);
  });

  it("the falling hold still moves 2 s after a peak", () => {
    const m = new Meter();
    m.setTargets([-6, -6, -12, -12]);
    let t = 1000 * dt;
    m.advance(dt, t);
    m.setTargets(silence);
    let moved = false;
    while (t < 2000 + 1000 * dt) {
      t += 1000 * dt;
      moved = m.advance(dt, t);
    }
    expect(moved).toBe(true);
  });

  it("a clipping target reports movement once", () => {
    const m = new Meter();
    m.setTargets([-6, -6, -12, -12]);
    const { t } = run(m, 600);
    m.setTargets([0, 0, -12, -12]);
    expect(m.advance(dt, t + 1000 * dt)).toBe(true);
    expect(m.clip).toBe(true);
    expect(m.advance(dt, t + 2000 * dt)).toBe(false);
  });
});

describe("D-14 frames to meters", () => {
  const frame = (patch: Partial<MeterFrame>): MeterFrame => ({ seq: 1, strips: [], buses: [], ...patch });

  it("maps entries by position in the strip and bus lists", () => {
    const bank = new MeterBank();
    bank.applyFrame(
      frame({ strips: [[-6, -7, -9, -10], [-20, -20, -23, -23]], buses: [[-1, -1, -3, -3]] }),
      [4, 9],
      ["A1"],
    );
    expect(bank.meter("s:4").targets).toEqual([-6, -7, -9, -10]);
    expect(bank.meter("s:9").targets).toEqual([-20, -20, -23, -23]);
    expect(bank.meter("b:A1").targets).toEqual([-1, -1, -3, -3]);
  });

  it("ignores entries with no strip and fills missing numbers with −90", () => {
    const bank = new MeterBank();
    expect(() => bank.applyFrame(frame({ strips: [[-6], [-3, -3, -3, -3]] }), [4], [])).not.toThrow();
    const m = bank.meter("s:4");
    expect(m.targets.slice(0, 2)).toEqual([-6, -90]);
    expect(m.targets.slice(2)).toEqual([-90, -90]);
  });

  it("starts a new meter at the floor and returns the same object each time", () => {
    const bank = new MeterBank();
    const m = bank.meter("s:42");
    expect(m.targets).toEqual(silence);
    expect([...m.peak, ...m.rms, ...m.hold]).toEqual([-90, -90, -90, -90, -90, -90]);
    expect(m.clip).toBe(false);
    expect(bank.meter("s:42")).toBe(m);
  });

  it("drives an on-screen program meter missing from a frame to −90", () => {
    const bank = new MeterBank();
    bank.register("a:4:brave");
    bank.applyFrame(frame({ apps: [{ strip: 4, app: "brave", levels: [-12, -12, -12, -12] }] }), [4], []);
    expect(bank.meter("a:4:brave").targets).toEqual([-12, -12, -12, -12]);
    bank.applyFrame(frame({ seq: 2, apps: [] }), [4], []);
    expect(bank.meter("a:4:brave").targets).toEqual(silence);
  });
});

describe("D-15 clip latches", () => {
  it("clears one, then all", () => {
    const bank = new MeterBank();
    bank.meter("s:100").clip = true;
    bank.meter("s:101").clip = true;
    bank.clearClip("s:100");
    expect(bank.meter("s:100").clip).toBe(false);
    expect(bank.meter("s:101").clip).toBe(true);
    bank.clearAllClips();
    expect(bank.meter("s:101").clip).toBe(false);
    expect(() => bank.clearClip("s:999")).not.toThrow();
  });
});

describe("D-16 the shared redraw loop", () => {
  /** A fake animation clock: callbacks wait until `tick(time)`. */
  function clock() {
    let queue: Array<(t: number) => void> = [];
    return {
      request: (cb: (t: number) => void) => void queue.push(cb),
      tick(t: number) {
        const run = queue;
        queue = [];
        run.forEach((cb) => cb(t));
      },
      pending: () => queue.length,
    };
  }

  function setup() {
    const bank = new MeterBank();
    const c = clock();
    const drawn: string[] = [];
    const loop = new RedrawLoop(bank, c.request, (key) => drawn.push(key));
    return { bank, c, drawn, loop };
  }

  it("accepts ticks at most every 32.33 ms and carries skipped time forward", () => {
    const { bank, c, loop } = setup();
    bank.register("s:1");
    // A peak that keeps falling for a while keeps the loop busy.
    bank.meter("s:1").setTargets([-6, -6, -9, -9]);
    loop.wake();
    let t = 0;
    let lastAccepted = loop.accepted;
    let lastTime = -Infinity;
    for (let i = 0; i < 30; i++) {
      c.tick(t);
      if (loop.accepted > lastAccepted) {
        if (lastTime > -Infinity) {
          expect(t - lastTime).toBeGreaterThanOrEqual(32.33);
          expect(loop.lastDt).toBeCloseTo((t - lastTime) / 1000, 9);
        }
        if (i === 0) bank.meter("s:1").setTargets(silence);
        lastAccepted = loop.accepted;
        lastTime = t;
      }
      t += 16.7;
    }
    expect(loop.accepted).toBeGreaterThan(5);
  });

  it("stops after a tick that draws nothing, and restarts on movement", () => {
    const { bank, c, loop, drawn } = setup();
    bank.register("s:1");
    loop.wake();
    let t = 0;
    // The new meter is painted once, then nothing moves.
    for (let i = 0; i < 10 && loop.running; i++, t += 40) c.tick(t);
    expect(drawn).toContain("s:1");
    expect(loop.running).toBe(false);
    expect(c.pending()).toBe(0);

    // A frame that moves nothing does not restart it.
    expect(bank.applyFrame({ seq: 1, strips: [[-90, -90, -90, -90]], buses: [] }, [1], [])).toBe(false);
    expect(loop.running).toBe(false);

    // A frame that moves a target by ≥ 0.1 dB does.
    expect(bank.applyFrame({ seq: 2, strips: [[-20, -20, -23, -23]], buses: [] }, [1], [])).toBe(true);
    loop.wake();
    expect(loop.running).toBe(true);
  });

  it("does not run while hidden and repaints every meter on showing", () => {
    const { bank, c, loop, drawn } = setup();
    bank.register("s:1");
    bank.register("b:A1");
    loop.wake();
    for (let t = 0; t < 400 && loop.running; t += 40) c.tick(t);
    expect(loop.running).toBe(false);

    loop.setHidden(true);
    loop.wake();
    expect(loop.running).toBe(false);
    c.tick(1000);
    drawn.length = 0;

    loop.setHidden(false);
    expect(loop.running).toBe(true);
    for (let t = 2000; t < 2400 && loop.running; t += 40) c.tick(t);
    expect(drawn.filter((k) => k === "s:1")).toHaveLength(1);
    expect(drawn.filter((k) => k === "b:A1")).toHaveLength(1);
  });
});
