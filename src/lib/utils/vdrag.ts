/** Pointer travel for relative drags of faders and knobs (chapter 60 §5.7). */

/** The largest movement-counter reading accepted, in screen px. */
export const MAX_LOCKED_STEP = 150;

/** Travel along the axis for one mouse event, positive for up or right.
 *  When the pointer is locked, or the reported position stood still (some
 *  engines freeze the cursor without saying so), the movement counter is
 *  used; a reading over the limit is the jump some engines report as the
 *  lock engages and counts as nothing. */
export function dragDelta(horizontal: boolean, locked: boolean, now: number, last: number, movement: number): number {
  if (locked || now === last) {
    if (!Number.isFinite(movement) || movement === 0 || Math.abs(movement) > MAX_LOCKED_STEP) return 0;
    return horizontal ? movement : -movement;
  }
  return horizontal ? now - last : last - now;
}
