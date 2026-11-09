/** Arranging the rack: which section comes first and in what order the
 *  columns (rows, in Mini mode) sit inside it.
 *
 *  The saved `RackOrder` is only a hint: ids it does not list keep their
 *  default place after the ones it does, and ids that no longer exist are
 *  ignored — so a strip added later simply lands last, whatever the file says.
 *  It is presentation only; it never changes the order of `AppState.strips`
 *  (that order is the meter frame's index and decides the System strip).
 */
import type { BusId, RackGroup, RackOrder, StripKind } from "../types";
import { byBusOrder } from "./buses";

export const DEFAULT_GROUPS: readonly RackGroup[] = ["hardware", "virtual", "buses"];

/** `items` arranged by `order` (a list of their keys): the listed ones first,
 *  in that order, then the rest in the order they came in. */
export function applyOrder<T, K>(items: readonly T[], order: readonly K[], key: (item: T) => K): T[] {
  const rank = new Map<K, number>();
  order.forEach((k, i) => {
    if (!rank.has(k)) rank.set(k, i);
  });
  const listed: T[] = [];
  const rest: T[] = [];
  for (const item of items) (rank.has(key(item)) ? listed : rest).push(item);
  listed.sort((a, b) => rank.get(key(a))! - rank.get(key(b))!);
  return [...listed, ...rest];
}

/** `list` with the element at `from` taken out and put back so that it sits
 *  at index `to` of the result. Out-of-range indices are clamped. */
export function moveItem<T>(list: readonly T[], from: number, to: number): T[] {
  const out = [...list];
  if (from < 0 || from >= out.length) return out;
  const [item] = out.splice(from, 1);
  out.splice(Math.max(0, Math.min(out.length, to)), 0, item as T);
  return out;
}

/** The sections of the rack as displayed: the saved ones first, the others
 *  in their default places. */
export function groupOrder(groups: readonly RackGroup[] | undefined): RackGroup[] {
  return applyOrder(DEFAULT_GROUPS, groups ?? [], (g) => g);
}

/** What the rack shows: section order and, per section, ids in display order. */
export interface RackView {
  groups: RackGroup[];
  hardware: number[];
  virtual: number[];
  buses: BusId[];
}

/** Which list of a `RackView` a drag moved something within. */
export type ViewList = "groups" | "hardware" | "virtual" | "buses";

export function rackView(
  strips: ReadonlyArray<{ id: number; kind: StripKind }>,
  buses: ReadonlyArray<{ id: BusId }>,
  order: RackOrder | undefined,
): RackView {
  const ofKind = (kind: StripKind) =>
    applyOrder(
      strips.filter((s) => s.kind === kind),
      order?.strips ?? [],
      (s) => s.id,
    ).map((s) => s.id);
  // Buses come in A1 A2 A3 B1 B2 B3 order unless the user has moved them.
  const natural = [...buses].sort((a, b) => byBusOrder(a.id, b.id));
  return {
    groups: groupOrder(order?.groups),
    hardware: ofKind("hardware"),
    virtual: ofKind("virtual"),
    buses: applyOrder(natural, order?.buses ?? [], (b) => b.id).map((b) => b.id),
  };
}

/** The order to save for a view. Both kinds of strip share one list: only
 *  their order within a section matters. Which columns are minimized is not
 *  part of a view, so it is carried over from `current`. */
export function orderOf(view: RackView, current?: RackOrder): RackOrder {
  const { foldedStrips, foldedBuses } = normalizeOrder(current);
  return {
    groups: [...view.groups],
    strips: [...view.hardware, ...view.virtual],
    buses: [...view.buses],
    foldedStrips,
    foldedBuses,
  };
}

export const emptyOrder = (): RackOrder => ({ groups: [], strips: [], buses: [], foldedStrips: [], foldedBuses: [] });

/** An order with every list present — older engines and profiles have no
 *  folded lists, and a state snapshot may carry no order at all. */
export function normalizeOrder(order: RackOrder | undefined): Required<RackOrder> {
  return {
    groups: [...(order?.groups ?? [])],
    strips: [...(order?.strips ?? [])],
    buses: [...(order?.buses ?? [])],
    foldedStrips: [...(order?.foldedStrips ?? [])],
    foldedBuses: [...(order?.foldedBuses ?? [])],
  };
}

/** A column: an input strip or a bus. */
export type Column = { strip: number } | { bus: BusId };

/** Whether `column` is minimized to its name tab. */
export function isFolded(order: RackOrder | undefined, column: Column): boolean {
  return "strip" in column ? (order?.foldedStrips ?? []).includes(column.strip) : (order?.foldedBuses ?? []).includes(column.bus);
}

/** `order` with `column` minimized (`folded`) or restored. Never mutates `order`. */
export function withFolded(order: RackOrder | undefined, column: Column, folded: boolean): RackOrder {
  const next = normalizeOrder(order);
  if ("strip" in column) {
    next.foldedStrips = next.foldedStrips.filter((id) => id !== column.strip);
    if (folded) next.foldedStrips.push(column.strip);
  } else {
    next.foldedBuses = next.foldedBuses.filter((id) => id !== column.bus);
    if (folded) next.foldedBuses.push(column.bus);
  }
  return next;
}

/** The view after dragging item `from` of `list` to index `to` of it. */
export function moveInView(view: RackView, list: ViewList, from: number, to: number): RackView {
  return { ...view, [list]: moveItem(view[list] as unknown[], from, to) } as RackView;
}
