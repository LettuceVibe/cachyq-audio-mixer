/** The compressor curve panel (chapter 40 §12). */
import type { CompParams } from "../types";
import { todo } from "../todo";

/** The displayed transfer function (hard knee, peak level). */
export function compOut(_inDb: number, _thresholdDb: number, _ratio: number, _makeupDb: number): number {
  return todo("compOut (chapter 40 §12.1)");
}

export function compX(_db: number): number {
  return todo("compX (chapter 40 §12.2)");
}
export function compY(_db: number): number {
  return todo("compY (chapter 40 §12.2)");
}

/** The ratio whose curve passes through the pointer at (lx, ly) dB, before
 *  any snapping to the default ratio. */
export function ratioFromPointer(_lx: number, _ly: number, _thresholdDb: number, _makeupDb: number): number {
  return todo("ratioFromPointer (chapter 40 §12.3)");
}

/** Double-click: −18 dB, 4:1, 0 dB makeup, on/off unchanged. */
export function resetCurve(_comp: CompParams): CompParams {
  return todo("resetCurve (chapter 40 §12.3)");
}
