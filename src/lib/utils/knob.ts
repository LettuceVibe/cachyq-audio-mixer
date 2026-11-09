/** Knob tapers, angles and stored rounding (chapter 40 §3.2, §6). */
import { clamp, roundTo } from "./round";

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
export function knobT(spec: KnobSpec, value: number): number {
  if (spec.taper === "log") return Math.log(value / spec.min) / Math.log(spec.max / spec.min);
  return (value - spec.min) / (spec.max - spec.min);
}

/** Normalised position → value, before rounding. */
export function knobValue(spec: KnobSpec, t: number): number {
  if (spec.taper === "log") return spec.min * Math.pow(spec.max / spec.min, t);
  return spec.min + (spec.max - spec.min) * t;
}

/** Pointer angle in degrees clockwise from straight up, for a displayed t. */
export function knobAngle(t: number): number {
  return -135 + 270 * clamp(t, 0, 1);
}

/** A value as stored after a knob change. */
export function storeKnobValue(spec: KnobSpec, value: number): number {
  const v = clamp(value, spec.min, spec.max);
  return spec.step > 0 ? roundTo(v, spec.step) : v === 0 ? 0 : v;
}

/** "-18.0 dB" */
export function formatDb(v: number): string {
  return `${v.toFixed(1)} dB`;
}

/** Times: one decimal below 10 ms, whole ms from 10 ms. */
export function formatMs(v: number): string {
  return v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`;
}

/** "4.0:1" */
export function formatRatio(v: number): string {
  return `${v.toFixed(1)}:1`;
}
