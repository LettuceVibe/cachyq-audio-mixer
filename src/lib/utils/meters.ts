/** Meter targets, ballistics, the frame-to-meter mapping and the shared
 *  redraw loop (chapter 40 §10). */
import type { BusId, MeterFrame } from "../types";
import { todo } from "../todo";

/** Smallest change that counts as movement, in dB. */
export const METER_EPSILON = 0.1;
export const METER_FLOOR = -90;

/** One on-screen meter: two channels of peak, RMS and hold, and a clip latch. */
export class Meter {
  /** Targets: peak L, peak R, RMS L, RMS R. */
  targets: number[] = [METER_FLOOR, METER_FLOOR, METER_FLOOR, METER_FLOOR];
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
  setTargets(_levels: number[]): boolean {
    return todo("Meter.setTargets (chapter 40 §10.1)");
  }

  /** Advances by dt seconds at time now (ms). Returns whether the meter is
   *  marked for redraw by this tick. */
  advance(_dt: number, _nowMs: number): boolean {
    return todo("Meter.advance (chapter 40 §10.2)");
  }
}

/** Every meter by key (`s:<id>`, `b:<bus>`, `a:<strip>:<app>`). */
export class MeterBank {
  /** The meter for a key; the same object every time. */
  meter(_key: string): Meter {
    return todo("MeterBank.meter (chapter 40 §10.1)");
  }

  /** A meter now on screen (marked so it is painted once). */
  register(_key: string): void {
    todo("MeterBank.register (chapter 40 §10.4)");
  }

  unregister(_key: string): void {
    todo("MeterBank.unregister");
  }

  /** Maps a frame onto the meters. Returns whether any target moved by ≥ ε. */
  applyFrame(_frame: MeterFrame, _strips: number[], _buses: BusId[]): boolean {
    return todo("MeterBank.applyFrame (chapter 40 §10.1)");
  }

  clearClip(_key: string): void {
    todo("MeterBank.clearClip (chapter 40 §10.2)");
  }

  clearAllClips(): void {
    todo("MeterBank.clearAllClips (chapter 40 §10.2)");
  }

  /** Every key. */
  keys(): string[] {
    return todo("MeterBank.keys");
  }
}

/** Requests one animation frame; the callback gets a timestamp in ms. */
export type RequestFrame = (cb: (timeMs: number) => void) => void;

/** The shared, idle-driven redraw loop (chapter 40 §10.4). */
export class RedrawLoop {
  constructor(_bank: MeterBank, _requestFrame: RequestFrame, _draw: (key: string, meter: Meter) => void) {}

  /** Whether a frame is requested now. */
  get running(): boolean {
    return todo("RedrawLoop.running");
  }

  /** Something moved: start the loop if it is idle. */
  wake(): void {
    todo("RedrawLoop.wake (chapter 40 §10.4)");
  }

  /** The page was hidden or shown. */
  setHidden(_hidden: boolean): void {
    todo("RedrawLoop.setHidden (chapter 40 §10.4)");
  }

  /** How far the ballistics advanced on the last accepted tick, in s. */
  get lastDt(): number {
    return todo("RedrawLoop.lastDt");
  }

  /** Ticks accepted so far. */
  get accepted(): number {
    return todo("RedrawLoop.accepted");
  }
}
