/** Pointer travel for relative drags of faders and knobs (chapter 60 §5.7). */
import { todo } from "../todo";

/** The largest movement-counter reading accepted, in screen px. */
export const MAX_LOCKED_STEP = 150;

/** Travel along the axis for one mouse event, positive for up or right. */
export function dragDelta(_horizontal: boolean, _locked: boolean, _now: number, _last: number, _movement: number): number {
  return todo("dragDelta (chapter 50 §5.4)");
}
