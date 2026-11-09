/** The EQ panel's response curve and its axes (chapter 40 §11.1–§11.2). */
import type { EqBand } from "../types";
import { todo } from "../todo";

export const EQ_CANVAS = { width: 436, height: 180 } as const;

/** One band's response in dB at frequency f. */
export function bandDb(_band: EqBand, _f: number): number {
  return todo("bandDb (chapter 40 §11.1)");
}

/** The curve's value at f: the sum in dB of every band. */
export function curveDb(_bands: EqBand[], _f: number): number {
  return todo("curveDb (chapter 40 §11.1)");
}

/** The sampled curve: n log-spaced points from 20 Hz to 20 kHz. */
export function curveSamples(_bands: EqBand[], _n?: number): { f: number; db: number }[] {
  return todo("curveSamples (chapter 40 §11.2)");
}

export function xForFreq(_f: number): number {
  return todo("xForFreq (chapter 40 §11.2)");
}
export function freqForX(_x: number): number {
  return todo("freqForX (chapter 40 §11.2)");
}
export function yForGain(_db: number): number {
  return todo("yForGain (chapter 40 §11.2)");
}
export function gainForY(_y: number): number {
  return todo("gainForY (chapter 40 §11.2)");
}
