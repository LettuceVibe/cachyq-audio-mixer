/** Detents: a little stickiness at each control's default so it's easy to
 * land exactly on 0 dB / center / factory value without double-clicking.
 *
 * Two flavors, matching the two kinds of control:
 * - relative drags (fader, knobs): the value parks at the default for
 *   `DETENT_PX` of pointer travel before moving on (`Detent`);
 * - absolute surfaces (EQ dots, color pad, comp curve): the pointer snaps to
 *   the default when it is within `SNAP_PX` of it on screen (`snapPx`).
 * Both are measured in screen pixels, so they feel the same at any range.
 */

/** Pointer travel a relative drag holds at its default before moving on. */
export const DETENT_PX = 6;
/** Absolute surfaces snap when the pointer is this close to the default. */
export const SNAP_PX = 4;

const EPS = 1e-9;

/** True when stepping from `a` to `b` reaches or passes `target` (starting on it doesn't count). */
export function crosses(a: number, b: number, target: number): boolean {
  if (Math.abs(a - target) < EPS) return false;
  return (a - target) * (b - target) <= 0;
}

/** Step `from` → `to`, stopping on `target` if the step passes over it. */
export function stepTo(from: number, to: number, target: number): number {
  return crosses(from, to, target) ? target : to;
}

/** Snap a pointer coordinate to the default's coordinate when close enough. */
export function snapPx(px: number, defaultPx: number, within = SNAP_PX): boolean {
  return Math.abs(px - defaultPx) < within;
}

/** Travel-based detent for relative drags (values in any linear unit). */
export class Detent {
  /** Pixels of travel accumulated while parked at the target; null = not parked. */
  #held: number | null = null;

  constructor(
    private target: number,
    private holdPx = DETENT_PX,
  ) {}

  /** Call at drag start (or after a jump) with the current value. */
  begin(value: number, target = this.target): void {
    this.target = target;
    this.#held = Math.abs(value - target) < EPS ? 0 : null;
  }

  /** Advance by `deltaPx` of pointer travel, where one pixel is `perPx` of value. */
  step(value: number, deltaPx: number, perPx: number): number {
    if (this.#held === null) {
      const next = value + deltaPx * perPx;
      if (!crosses(value, next, this.target)) return next;
      // Arrived at the default: any travel past it counts toward leaving.
      this.#held = (next - this.target) / perPx;
    } else {
      this.#held += deltaPx;
    }
    if (Math.abs(this.#held) <= this.holdPx) return this.target;
    const past = this.#held - Math.sign(this.#held) * this.holdPx;
    this.#held = null;
    return this.target + past * perPx;
  }
}
