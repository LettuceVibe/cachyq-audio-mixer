/** The geometry of dragging one item of a row (or column) to a new place.
 *
 *  Everything is in one dimension along the axis the items run on, in the same
 *  units throughout (screen px as measured when the drag starts). The dragged
 *  item follows the pointer; the others slide aside to show where it will land.
 */

/** One item's place along the axis. */
export interface Slot {
  start: number;
  size: number;
}

/** Whether a press at screen height `y` can pick an item up: it must be above
 *  the top of the item's faders (`stopTop`, where the picked-up part ends), or
 *  anywhere when the item has none (`null` — a minimized column). Pressing
 *  exactly on the fader's edge is already on the fader. */
export function inGrip(y: number, stopTop: number | null): boolean {
  return stopTop === null || y < stopTop;
}

/** The gap between neighbours (items are laid out start to end with one gap). */
export function slotGap(slots: readonly Slot[]): number {
  return slots.length > 1 ? slots[1]!.start - (slots[0]!.start + slots[0]!.size) : 0;
}

/** The dragged item's offset kept inside the row: it never leaves the span of its siblings. */
export function clampOffset(slots: readonly Slot[], from: number, offset: number): number {
  const me = slots[from]!;
  const last = slots[slots.length - 1]!;
  return Math.max(slots[0]!.start - me.start, Math.min(last.start + last.size - (me.start + me.size), offset));
}

/** Where the dragged item lands. Dragged toward the start, its leading edge
 *  must pass the middle of a sibling to take its place; dragged toward the end,
 *  its trailing edge must. So the item only has to cover half of a neighbour —
 *  wherever it was grabbed — rather than travel a whole slot. */
export function dropIndex(slots: readonly Slot[], from: number, offset: number): number {
  const me = slots[from]!;
  const middle = (j: number) => slots[j]!.start + slots[j]!.size / 2;
  let to = from;
  if (offset < 0) {
    const lead = me.start + offset;
    to = 0;
    for (let j = 0; j < from; j++) if (middle(j) < lead) to++;
  } else if (offset > 0) {
    const trail = me.start + me.size + offset;
    for (let j = from + 1; j < slots.length; j++) if (middle(j) < trail) to++;
  }
  return to;
}

/** How far sibling `j` slides while item `from` hovers over index `to`: those
 *  between the two close the gap the dragged item left, by its size. */
export function shiftFor(j: number, from: number, to: number, movedSize: number): number {
  if (to > from && j > from && j <= to) return -movedSize;
  if (to < from && j >= to && j < from) return movedSize;
  return 0;
}

/** The offset at which the dragged item rests once dropped at index `to`:
 *  its slot in the new arrangement, items laid out start to end with the same gap. */
export function settleOffset(slots: readonly Slot[], from: number, to: number, gap: number): number {
  const order = slots.map((_, i) => i);
  const [moved] = order.splice(from, 1);
  order.splice(to, 0, moved!);
  let at = slots[0]!.start;
  for (const k of order) {
    if (k === from) return at - slots[from]!.start;
    at += slots[k]!.size + gap;
  }
  return 0;
}
