/** Smoothing the UI zoom while the window is resized (chapter 50 §3.5,
 *  owner decision 2026-11-10).
 *
 *  The rack's refit writes the zoom at once, so its overflow correction
 *  measures the layout for the value it just set. What is *shown* is decided
 *  once per animation frame, just before painting:
 *
 *  - **direction lock**: while the window shrinks (since the previous frame)
 *    a higher target is not shown, and while it grows a lower one is not; the
 *    zoom already shown still fits either way. A frame with the size
 *    unchanged keeps the last direction while the last change is under
 *    250 ms old (a drag between pointer events);
 *  - **hysteresis while growing**: a higher target is shown only once it is
 *    at least 0.02 above the zoom last decided;
 *  - **eased transition**: a change of the shown zoom glides over 120 ms
 *    (ease-out), one step per frame, written to the same property.
 *
 *  While frames are paused (hidden window) nothing here runs, and the
 *  property holds the rack's last write. */

export const GROW_HYSTERESIS = 0.02;
export const EASE_MS = 120;
/** A size unchanged for less than this keeps the drag's direction (the gaps
 *  between a drag's pointer events); after it, an unchanged size is "other". */
export const HOLD_MS = 250;

export interface Size {
  width: number;
  height: number;
}

/** Ease-out (cubic) over [0, 1]. */
export function easeOut(t: number): number {
  const u = 1 - Math.min(1, Math.max(0, t));
  return 1 - u * u * u;
}

type Direction = "shrinking" | "growing" | "other";

/** The resize direction from `before` to `now`. */
export function direction(before: Size | null, now: Size): Direction {
  if (!before) return "other";
  const noneLarger = now.width <= before.width && now.height <= before.height;
  const noneSmaller = now.width >= before.width && now.height >= before.height;
  const changed = now.width !== before.width || now.height !== before.height;
  if (!changed) return "other";
  if (noneLarger) return "shrinking";
  if (noneSmaller) return "growing";
  return "other";
}

/** The zoom to show, given the target, the zoom last decided and the
 *  direction of the resize since the previous frame. */
export function decide(target: number, goal: number | null, dir: Direction): number {
  if (goal === null) return target;
  if (dir === "shrinking" && target > goal) return goal;
  if (dir === "growing") {
    if (target < goal) return goal;
    // Zooms are hundredths: compare the rise rounded to hundredths.
    if (Math.round((target - goal) * 100) < Math.round(GROW_HYSTERESIS * 100)) return goal;
  }
  return target;
}

export interface SmootherDeps {
  /** Writes the zoom property. */
  write: (zoom: number) => void;
  /** Asks for one animation-frame callback with its time stamp (ms). */
  frame: (cb: (now: number) => void) => void;
  /** The window's inner size now. */
  size: () => Size;
}

export class ZoomSmoother {
  #deps: SmootherDeps;
  /** The value last written by the rack. */
  #target: number | null = null;
  /** The zoom last decided: the goal of the current or last transition. */
  #goal: number | null = null;
  /** The value on screen (as of the last frame). */
  #shown: number | null = null;
  #from = 0;
  #start = 0;
  #animating = false;
  #queued = false;
  /** The window's size at the previous frame callback. */
  #lastSize: Size | null = null;
  /** The direction of the last size change, and when it was seen. */
  #lastDir: Direction = "other";
  #lastChangeAt = -Infinity;

  constructor(deps: SmootherDeps) {
    this.#deps = deps;
  }

  /** The rack set `zoom`: written at once, shown from the next frame. */
  request(zoom: number): void {
    this.#target = zoom;
    this.#deps.write(zoom);
    this.#queue();
  }

  /** The zoom last shown (the rack's last write before the first frame, or
   *  while no frame has run since the page was hidden). */
  shown(): number | null {
    return this.#shown ?? this.#target;
  }

  /** The window was resized: a frame follows the drag even while the target
   *  stays the same. */
  nudge(): void {
    if (this.#target !== null) this.#queue();
  }

  /** The page was hidden: a running transition ends at once, leaving the
   *  rack's last written value in the property. */
  hide(): void {
    if (this.#target === null) return;
    if (this.#animating) {
      this.#animating = false;
      this.#deps.write(this.#target);
    }
    this.#shown = null;
  }

  /** Forgets the frame history: the next frame shows the target at once
   *  (the window was hidden and is shown again). */
  reset(): void {
    this.#goal = null;
    this.#lastSize = null;
    this.#lastDir = "other";
    this.#lastChangeAt = -Infinity;
    this.#animating = false;
    // A frame asked for while hidden may never come: ask afresh. (If it does
    // come, the second callback finds nothing new to do.)
    this.#queued = false;
    if (this.#target !== null) this.#queue();
  }

  #queue(): void {
    if (this.#queued) return;
    this.#queued = true;
    this.#deps.frame((now) => this.#onFrame(now));
  }

  #onFrame(now: number): void {
    this.#queued = false;
    const target = this.#target;
    if (target === null) return;
    const size = this.#deps.size();
    const before = this.#lastSize;
    const unchanged = before !== null && before.width === size.width && before.height === size.height;
    let dir = direction(before, size);
    if (unchanged) {
      if (now - this.#lastChangeAt < HOLD_MS) dir = this.#lastDir;
    } else {
      this.#lastDir = dir;
      this.#lastChangeAt = now;
    }
    this.#lastSize = size;
    const first = this.#goal === null || this.#shown === null;
    const goal = decide(target, this.#goal, dir);
    if (first) {
      this.#goal = goal;
      this.#shown = goal;
      this.#animating = false;
      this.#deps.write(goal);
      return;
    }
    if (goal !== this.#goal) {
      // A new goal: glide from what is on screen now.
      this.#from = this.#shown!;
      this.#start = now;
      this.#goal = goal;
      this.#animating = true;
    }
    let value: number;
    if (this.#animating) {
      const t = (now - this.#start) / EASE_MS;
      if (t >= 1) {
        value = this.#goal!;
        this.#animating = false;
      } else {
        value = this.#from + (this.#goal! - this.#from) * easeOut(t);
      }
    } else {
      value = this.#goal!;
    }
    this.#shown = value;
    this.#deps.write(value);
    if (this.#animating) this.#queue();
  }
}
