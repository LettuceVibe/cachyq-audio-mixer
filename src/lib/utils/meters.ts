/** Meter targets, ballistics, the frame-to-meter mapping and the shared
 *  redraw loop (chapter 40 §10). Meter values live here, outside the
 *  reactive state: thirty frames a second for every meter would swamp it. */
import type { BusId, MeterFrame } from "../types";

/** Smallest change that counts as movement, in dB. */
export const METER_EPSILON = 0.1;
export const METER_FLOOR = -90;
/** A displayed peak at or above this latches the clip light. */
export const CLIP_DB = -0.3;

const PEAK_FALL_DB_S = 40;
const RMS_RATE = 12;
const HOLD_MS = 1500;
const HOLD_FALL_DB_S = 12;
const MAX_DT = 0.1;
/** Shortest spacing of accepted ticks: one engine frame, less a little. */
export const MIN_TICK_MS = 1000 / 30 - 1;

const floorLevels = () => [METER_FLOOR, METER_FLOOR, METER_FLOOR, METER_FLOOR];

/** One on-screen meter: two channels of peak, RMS and hold, and a clip latch. */
export class Meter {
  /** Targets: peak L, peak R, RMS L, RMS R. */
  targets: number[] = floorLevels();
  peak: number[] = [METER_FLOOR, METER_FLOOR];
  rms: number[] = [METER_FLOOR, METER_FLOOR];
  hold: number[] = [METER_FLOOR, METER_FLOOR];
  /** When each channel's hold was last set, in ms. */
  holdAt: number[] = [0, 0];
  clip = false;
  /** Waiting to be drawn. */
  marked = false;

  /** New targets from a frame (missing values count as −90). Returns whether
   *  any target moved by at least ε. */
  setTargets(levels: number[]): boolean {
    let moved = false;
    for (let i = 0; i < 4; i++) {
      const raw = levels[i];
      const v = typeof raw === "number" && Number.isFinite(raw) ? raw : METER_FLOOR;
      if (Math.abs(v - this.targets[i]!) >= METER_EPSILON) moved = true;
      this.targets[i] = v;
    }
    return moved;
  }

  /** Advances by dt seconds at time now (ms). Returns whether the meter is
   *  marked for redraw by this tick. */
  advance(dt: number, nowMs: number): boolean {
    let moved = false;
    for (let ch = 0; ch < 2; ch++) {
      // Peak: instant attack, steady fall.
      const p0 = this.peak[ch]!;
      const pt = this.targets[ch]!;
      const p = pt >= p0 ? pt : Math.max(METER_FLOOR, p0 - PEAK_FALL_DB_S * dt);
      if (Math.abs(p - p0) >= METER_EPSILON) moved = true;
      this.peak[ch] = p;

      // RMS: exponential approach, snapping once close.
      const r0 = this.rms[ch]!;
      const rt = this.targets[2 + ch]!;
      if (Math.abs(rt - r0) < METER_EPSILON) {
        this.rms[ch] = rt;
      } else {
        this.rms[ch] = r0 + (rt - r0) * Math.min(1, RMS_RATE * dt);
        moved = true;
      }

      // Hold: follows the peak up; after 1.5 s falls steadily.
      const h0 = this.hold[ch]!;
      if (p >= h0) {
        this.hold[ch] = p;
        this.holdAt[ch] = nowMs;
      } else if (nowMs - this.holdAt[ch]! > HOLD_MS) {
        this.hold[ch] = Math.max(METER_FLOOR, h0 - HOLD_FALL_DB_S * dt);
      }
      if (Math.abs(this.hold[ch]! - h0) >= METER_EPSILON) moved = true;

      if (p >= CLIP_DB && !this.clip) {
        this.clip = true;
        moved = true;
      }
    }
    if (moved) this.marked = true;
    return moved;
  }
}

/** Every meter by key (`s:<id>`, `b:<bus>`, `a:<strip>:<app>`). */
export class MeterBank {
  #meters = new Map<string, Meter>();
  #onScreen = new Set<string>();
  /** Called when something should restart the redraw loop. */
  onWake: (() => void) | null = null;

  #wake(): void {
    this.onWake?.();
  }

  /** The meter for a key; the same object every time. */
  meter(key: string): Meter {
    let m = this.#meters.get(key);
    if (!m) {
      m = new Meter();
      this.#meters.set(key, m);
    }
    return m;
  }

  /** A meter now on screen (marked so it is painted once). */
  register(key: string): void {
    this.#onScreen.add(key);
    this.meter(key).marked = true;
    this.#wake();
  }

  unregister(key: string): void {
    this.#onScreen.delete(key);
  }

  isOnScreen(key: string): boolean {
    return this.#onScreen.has(key);
  }

  /** Marks one meter for redraw (its canvas was cleared or came back). */
  mark(key: string): void {
    const m = this.#meters.get(key);
    if (!m) return;
    m.marked = true;
    this.#wake();
  }

  /** Marks every meter (page shown again, palette changed). */
  markAll(): void {
    for (const m of this.#meters.values()) m.marked = true;
    this.#wake();
  }

  /** Maps a frame onto the meters. Returns whether any target moved by ≥ ε. */
  applyFrame(frame: MeterFrame, strips: number[], buses: BusId[]): boolean {
    let moved = false;
    frame.strips.forEach((levels, i) => {
      const id = strips[i];
      if (id !== undefined && this.meter(`s:${id}`).setTargets(levels)) moved = true;
    });
    frame.buses.forEach((levels, i) => {
      const id = buses[i];
      if (id !== undefined && this.meter(`b:${id}`).setTargets(levels)) moved = true;
    });
    const seen = new Set<string>();
    for (const e of frame.apps ?? []) {
      const key = `a:${e.strip}:${e.app}`;
      seen.add(key);
      if (this.meter(key).setTargets(e.levels)) moved = true;
    }
    // A program that stopped playing falls to silence instead of freezing.
    for (const key of this.#onScreen) {
      if (key.startsWith("a:") && !seen.has(key) && this.meter(key).setTargets(floorLevels())) moved = true;
    }
    if (moved) this.#wake();
    return moved;
  }

  clearClip(key: string): void {
    const m = this.#meters.get(key);
    if (!m || !m.clip) return;
    m.clip = false;
    m.marked = true;
    this.#wake();
  }

  clearAllClips(): void {
    let any = false;
    for (const m of this.#meters.values()) {
      if (m.clip) {
        m.clip = false;
        m.marked = true;
        any = true;
      }
    }
    if (any) this.#wake();
  }

  /** Every key. */
  keys(): string[] {
    return [...this.#meters.keys()];
  }

  /** Every meter with its key. */
  entries(): IterableIterator<[string, Meter]> {
    return this.#meters.entries();
  }
}

/** Requests one animation frame; the callback gets a timestamp in ms. */
export type RequestFrame = (cb: (timeMs: number) => void) => void;

/** The shared, idle-driven redraw loop (chapter 40 §10.4): at most thirty
 *  accepted ticks a second, drawing only meters that moved, stopping after a
 *  tick that draws nothing, and never running while the page is hidden. */
export class RedrawLoop {
  #bank: MeterBank;
  #request: RequestFrame;
  #draw: (key: string, meter: Meter) => void;
  #running = false;
  #hidden = false;
  #last: number | null = null;
  #lastDt = 0;
  #accepted = 0;

  constructor(bank: MeterBank, requestFrame: RequestFrame, draw: (key: string, meter: Meter) => void) {
    this.#bank = bank;
    this.#request = requestFrame;
    this.#draw = draw;
    bank.onWake = () => this.wake();
  }

  /** Whether a frame is requested now. */
  get running(): boolean {
    return this.#running;
  }

  /** Something moved: start the loop if it is idle. */
  wake(): void {
    if (this.#hidden || this.#running) return;
    this.#running = true;
    this.#request((t) => this.#tick(t));
  }

  #tick(t: number): void {
    this.#running = false;
    if (this.#hidden) return;
    if (this.#last !== null && t - this.#last < MIN_TICK_MS) {
      // Too soon: skip, and let the time carry over to the next tick.
      this.wake();
      return;
    }
    const dt = this.#last === null ? 1 / 30 : Math.min(MAX_DT, (t - this.#last) / 1000);
    this.#last = t;
    this.#lastDt = dt;
    this.#accepted++;
    let drew = false;
    for (const [key, m] of this.#bank.entries()) {
      m.advance(dt, t);
      if (!m.marked) continue;
      m.marked = false;
      if (this.#bank.isOnScreen(key)) {
        this.#draw(key, m);
        drew = true;
      }
    }
    if (drew) this.wake();
  }

  /** The page was hidden or shown. */
  setHidden(hidden: boolean): void {
    this.#hidden = hidden;
    if (!hidden) this.#bank.markAll();
  }

  /** How far the ballistics advanced on the last accepted tick, in s. */
  get lastDt(): number {
    return this.#lastDt;
  }

  /** Ticks accepted so far. */
  get accepted(): number {
    return this.#accepted;
  }
}
