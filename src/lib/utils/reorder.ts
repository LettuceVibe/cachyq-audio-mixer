/** Drag-to-reorder for the children of one element (Svelte action): press an
 *  item's empty surface, pull it along the row — the others slide aside to
 *  show where it will land — and let go. Esc, a lost window or a stray drop
 *  puts everything back. Used for the columns of a section and for the
 *  sections themselves; horizontal in the full layout, vertical in Mini mode.
 *
 *  It listens on the container (one action for all its items, so the items
 *  need no code of their own) and ignores presses on anything with a job of its
 *  own — buttons, faders, knobs, menus, text fields — so a column is moved by
 *  its name and the empty surface around it, never by a control. A column can
 *  only be picked up from its top (`above`): from its upper edge down to where
 *  its faders begin. A press only becomes a drag after a few pixels of travel,
 *  so clicks, double-clicks (rename) and right-clicks are untouched.
 *
 *  The pointer maths is in reorderMath.ts. Pixels from the pointer are screen
 *  pixels; the UI may be scaled by a transform, so what is applied is divided by
 *  the item's on-screen scale.
 */
import { tick } from "svelte";
import { clampOffset, dropIndex, inGrip, settleOffset, shiftFor, slotGap, type Slot } from "./reorderMath";

export interface ReorderOptions {
  /** Selector for the draggable children (direct children of the element). */
  item: string;
  /** Which way the items run. Read each time a drag starts. */
  axis: () => "x" | "y";
  /** If set, only a press inside this part of an item starts a drag (a heading). */
  handle?: string;
  /** If set, an item can only be picked up above the top of this element
   *  (looked up inside the item): the item's upper edge down to where its faders
   *  begin. An item without one — a minimized column — can be picked up anywhere. */
  above?: string;
  /** A drop changed the order: the item at index `from` is now at `to`. */
  onmove: (from: number, to: number) => void;
}

/** Things that already do something when pressed. */
const CONTROLS =
  'button, input, select, textarea, a, canvas, [role="slider"], [role="listbox"], [role="menu"], [role="menuitem"], [contenteditable], [data-nodrag]';
/** Travel before a press becomes a drag. */
const DRAG_START_PX = 5;
const SLIDE_MS = 160;
const SETTLE_MS = 140;

interface Drag {
  items: HTMLElement[];
  from: number;
  slots: Slot[];
  gap: number;
  /** Screen px per layout px along the axis. */
  scale: number;
  horizontal: boolean;
  /** Pointer position along the axis when the drag began. */
  startPos: number;
  to: number;
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Whether a press at screen height `y` is in the part of `item` it can be
 *  picked up by (see `ReorderOptions.above`). Both numbers are screen
 *  coordinates, so the UI's zoom transform needs no correction. */
function canGrab(item: HTMLElement, above: string | undefined, y: number): boolean {
  const stop = above ? item.querySelector(above) : null;
  return inGrip(y, stop ? stop.getBoundingClientRect().top : null);
}

/** An item holding a `[data-grip]` element (a Mini row's tab) is picked up
 *  only by a press on or inside that element, on top of every other rule
 *  (chapter 60 §7.6). An item without one is unaffected, and so is an item
 *  dragged by a `handle` (a group by its label), whose columns hold grips. */
function onGrip(item: HTMLElement, target: Element): boolean {
  const grip = item.querySelector("[data-grip]");
  return !grip || grip.contains(target);
}

/** Class on the item under the pointer while it can be picked up there (for the grab cursor). */
const GRABBABLE = "grabbable";

export function reorder(node: HTMLElement, options: ReorderOptions): { update(o: ReorderOptions): void; destroy(): void } {
  let opts = options;
  let press: { item: HTMLElement; id: number; x: number; y: number } | null = null;
  let drag: Drag | null = null;
  /** A drop is gliding into place; ignore new presses until it is done. */
  let settling = false;
  /** The item showing the grab cursor. */
  let hot: HTMLElement | null = null;

  const setHot = (next: HTMLElement | null) => {
    if (next === hot) return;
    hot?.classList.remove(GRABBABLE);
    hot = next;
    hot?.classList.add(GRABBABLE);
  };
  /** The grab cursor shows only where a press would pick the item up. */
  function hover(e: PointerEvent): void {
    if (!opts.above || press || drag) return; // a press or drag has its own cursor
    if (!(e.target instanceof Element)) return setHot(null);
    const item = e.target.closest<HTMLElement>(opts.item);
    if (item && !opts.handle && !onGrip(item, e.target)) return setHot(null);
    setHot(item && item.parentElement === node && !e.target.closest(CONTROLS) && canGrab(item, opts.above, e.clientY) ? item : null);
  }

  const place = (d: Drag, el: HTMLElement, screenPx: number) => {
    const px = screenPx / d.scale;
    el.style.transform = px ? `translate${d.horizontal ? "X" : "Y"}(${px}px)` : "";
  };

  function begin(e: PointerEvent): boolean {
    if (!press) return false;
    const horizontal = opts.axis() === "x";
    const items = [...node.children].filter((c): c is HTMLElement => c instanceof HTMLElement && c.matches(opts.item));
    const from = items.indexOf(press.item);
    if (from < 0) return false;
    const slots: Slot[] = items.map((el) => {
      const r = el.getBoundingClientRect();
      return { start: horizontal ? r.left : r.top, size: horizontal ? r.width : r.height };
    });
    const layout = horizontal ? press.item.offsetWidth : press.item.offsetHeight;
    drag = {
      items,
      from,
      slots,
      gap: slotGap(slots),
      scale: layout > 0 ? slots[from]!.size / layout : 1,
      horizontal,
      // From where the press landed, not where the threshold was crossed: a
      // pointer that jumps (a touchpad flick) must not lose the distance it jumped.
      startPos: horizontal ? press.x : press.y,
      to: from,
    };
    for (const el of items) if (el !== press.item) el.style.transition = `transform ${SLIDE_MS}ms cubic-bezier(.2,.7,.3,1)`;
    press.item.classList.add("reorder-lifted");
    document.body.classList.add("reordering");
    return true;
  }

  function track(e: PointerEvent): void {
    const d = drag!;
    const offset = clampOffset(d.slots, d.from, (d.horizontal ? e.clientX : e.clientY) - d.startPos);
    d.to = dropIndex(d.slots, d.from, offset);
    const moved = d.slots[d.from]!.size + d.gap;
    d.items.forEach((el, j) => place(d, el, j === d.from ? offset : shiftFor(j, d.from, d.to, moved)));
  }

  function listen(on: boolean): void {
    const act = on ? window.addEventListener.bind(window) : window.removeEventListener.bind(window);
    act("pointermove", onmove as EventListener);
    act("pointerup", onup as EventListener);
    act("pointercancel", oncancel as EventListener);
    act("keydown", onkey as EventListener);
    act("blur", oncancel as EventListener);
  }

  function onmove(e: PointerEvent): void {
    if (!press || e.pointerId !== press.id) return;
    if (!drag) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < DRAG_START_PX || !begin(e)) return;
    }
    track(e);
  }

  /** The release that ends a drag must not also click whatever is under it. */
  function swallowClick(): void {
    const stop = (e: Event) => {
      e.stopPropagation();
      e.preventDefault();
    };
    window.addEventListener("click", stop, { capture: true, once: true });
    setTimeout(() => window.removeEventListener("click", stop, { capture: true }), 0);
  }

  async function finish(commit: boolean): Promise<void> {
    const d = drag;
    listen(false);
    press = null;
    if (!d) return;
    settling = true;
    const to = commit ? d.to : d.from;
    const item = d.items[d.from]!;
    // Everyone is already where they will be except the dragged item: glide it home.
    item.style.transition = `transform ${SETTLE_MS}ms ease-out`;
    place(d, item, settleOffset(d.slots, d.from, to, d.gap));
    if (to === d.from) d.items.forEach((el, j) => j !== d.from && place(d, el, 0));
    await sleep(SETTLE_MS + 20);
    // A strip added or removed meanwhile would make the indices mean something else.
    const unchanged = [...node.children].filter((c) => c.matches(opts.item)).length === d.items.length;
    if (to !== d.from && unchanged) opts.onmove(d.from, to);
    // The new order lands in the DOM before the transforms come off, in one frame.
    await tick();
    for (const el of d.items) {
      el.style.transform = "";
      el.style.transition = "";
      el.classList.remove("reorder-lifted");
    }
    document.body.classList.remove("reordering");
    drag = null;
    settling = false;
  }

  function onup(e: PointerEvent): void {
    if (!press || e.pointerId !== press.id) return;
    if (drag) {
      swallowClick();
      void finish(true);
    } else {
      listen(false);
      press = null;
    }
  }
  function oncancel(): void {
    if (drag) void finish(false);
    else if (press) {
      listen(false);
      press = null;
    }
  }
  function onkey(e: KeyboardEvent): void {
    if (e.key === "Escape" && drag) {
      e.stopPropagation();
      void finish(false);
    }
  }

  function ondown(e: PointerEvent): void {
    if (e.button !== 0 || press || drag || settling || !(e.target instanceof Element)) return;
    const item = e.target.closest<HTMLElement>(opts.item);
    if (!item || item.parentElement !== node) return;
    if (opts.handle && !e.target.closest(opts.handle)) return;
    if (e.target.closest(CONTROLS)) return;
    if (!canGrab(item, opts.above, e.clientY)) return;
    if (!opts.handle && !onGrip(item, e.target)) return;
    press = { item, id: e.pointerId, x: e.clientX, y: e.clientY };
    listen(true);
  }

  const leave = () => {
    if (!press && !drag) setHot(null);
  };
  node.addEventListener("pointerdown", ondown);
  node.addEventListener("pointermove", hover);
  node.addEventListener("pointerleave", leave);
  return {
    update(o) {
      opts = o;
    },
    destroy() {
      node.removeEventListener("pointerdown", ondown);
      node.removeEventListener("pointermove", hover);
      node.removeEventListener("pointerleave", leave);
      setHot(null);
      listen(false);
      if (drag) {
        for (const el of drag.items) {
          el.style.transform = "";
          el.style.transition = "";
          el.classList.remove("reorder-lifted");
        }
        document.body.classList.remove("reordering");
      }
    },
  };
}
