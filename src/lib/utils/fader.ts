/** Fader taper, readout, scale and steps (chapter 40 §5). */
import { todo } from "../todo";

/** The value sent for silence: JSON cannot carry −∞ (chapter 30 §1). */
export const SILENCE_WIRE_DB = -72;

/** Position 0…1 → gain in dB (−∞ at or below 0). */
export function dbFromPos(_p: number): number {
  return todo("dbFromPos (chapter 40 §5.1)");
}

/** Gain in dB → position 0…1. */
export function posFromDb(_db: number): number {
  return todo("posFromDb (chapter 40 §5.1)");
}

/** A gain as sent to the backend: always finite. */
export function wireDb(_db: number): number {
  return todo("wireDb (chapter 30 §1)");
}

/** The readout text: `-∞`, `-6.3`, `0.0`, `+3.0` … */
export function formatGain(_db: number): string {
  return todo("formatGain (chapter 40 §5.3)");
}

export interface ScaleTick {
  db: number;
  /** Distance from the scale's top, in px. */
  y: number;
  label: string;
}

/** The ticks beside a vertical fader of the given height. */
export function scaleTicks(_height: number): ScaleTick[] {
  return todo("scaleTicks (chapter 40 §5.3)");
}

export type FaderKey = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "PageUp" | "PageDown" | "Home" | "End";

/** The gain after a key press on a fader. */
export function keyStepDb(_db: number, _key: FaderKey, _shift: boolean): number {
  return todo("keyStepDb (chapter 40 §5.2)");
}

/** The gain after wheel notches (positive = up) at the given gain. */
export function wheelStepDb(_db: number, _notches: number, _shift: boolean): number {
  return todo("wheelStepDb (chapter 40 §5.2)");
}

/** The gain for a press on the track: `offset` px from the top (or from the
 *  left, horizontal) of a track `length` px long, both in screen px. */
export function trackPressDb(_offset: number, _length: number, _horizontal: boolean): number {
  return todo("trackPressDb (chapter 40 §5.2)");
}
