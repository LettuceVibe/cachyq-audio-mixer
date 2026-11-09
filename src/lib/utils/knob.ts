/** Knob tapers, angles and stored rounding (chapter 40 §3.2, §6). */
import { todo } from "../todo";

export interface KnobSpec {
  min: number;
  max: number;
  taper: "linear" | "log";
  /** Stored rounding step; 0 = none. */
  step: number;
  /** The default (reset and detent). */
  defaultValue: number;
}

export type KnobName =
  | "gateThreshold"
  | "gateAttack"
  | "gateRelease"
  | "gateHold"
  | "compThreshold"
  | "compRatio"
  | "compMakeup"
  | "compAttack"
  | "compRelease"
  | "limiterThreshold";

export const KNOBS: Record<KnobName, KnobSpec> = {
  gateThreshold: { min: -70, max: 0, taper: "linear", step: 0, defaultValue: -40 },
  gateAttack: { min: 0.1, max: 500, taper: "log", step: 0.1, defaultValue: 20 },
  gateRelease: { min: 10, max: 2000, taper: "log", step: 1, defaultValue: 100 },
  gateHold: { min: 1, max: 1000, taper: "log", step: 1, defaultValue: 50 },
  compThreshold: { min: -60, max: 0, taper: "linear", step: 0, defaultValue: -18 },
  compRatio: { min: 1, max: 20, taper: "log", step: 0.1, defaultValue: 4 },
  compMakeup: { min: -12, max: 24, taper: "linear", step: 0.5, defaultValue: 0 },
  compAttack: { min: 0.1, max: 500, taper: "log", step: 0.1, defaultValue: 20 },
  compRelease: { min: 10, max: 2000, taper: "log", step: 1, defaultValue: 100 },
  limiterThreshold: { min: -12, max: 0, taper: "linear", step: 0, defaultValue: -1 },
};

/** Value → normalised position t (not clamped). */
export function knobT(_spec: KnobSpec, _value: number): number {
  return todo("knobT (chapter 40 §6)");
}

/** Normalised position → value, before rounding. */
export function knobValue(_spec: KnobSpec, _t: number): number {
  return todo("knobValue (chapter 40 §6)");
}

/** Pointer angle in degrees clockwise from straight up, for a displayed t. */
export function knobAngle(_t: number): number {
  return todo("knobAngle (chapter 40 §6)");
}

/** A value as stored after a knob change. */
export function storeKnobValue(_spec: KnobSpec, _value: number): number {
  return todo("storeKnobValue (chapter 40 §3.2)");
}
