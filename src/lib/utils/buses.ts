/** Bus ids come in numbered pairs: A_n (hardware out) + B_n (virtual mic).
 *  A whole pair or a single bus of one can be removed as long as one bus
 *  remains; more can be added up to MAX_BUS_PAIRS.
 *  Mirrors `BusId` in cachyq-protocol. */
import type { BusId } from "../types";

/** Mirrors `BusId::MAX_PAIRS`. */
export const MAX_BUS_PAIRS = 8;

export const pairOf = (id: BusId): number => Number(id.slice(1));
export const kindOf = (id: BusId): "A" | "B" => (id[0] === "B" ? "B" : "A");

/** Engine order: A1 < A2 < … < B1 < B2 < …. */
export function byBusOrder(a: BusId, b: BusId): number {
  return kindOf(a) === kindOf(b) ? pairOf(a) - pairOf(b) : kindOf(a) === "A" ? -1 : 1;
}

/** One routing row per pair number, in order: its A and/or B bus. A row
 *  with only one of them is drawn centered. */
export function busRows(ids: BusId[]): Array<{ n: number; a?: BusId; b?: BusId }> {
  const rows = new Map<number, { n: number; a?: BusId; b?: BusId }>();
  for (const id of ids) {
    const n = pairOf(id);
    const row = rows.get(n) ?? { n };
    if (kindOf(id) === "A") row.a = id;
    else row.b = id;
    rows.set(n, row);
  }
  return [...rows.values()].sort((x, y) => x.n - y.n);
}

/** The other half of a bus's pair: A3 <-> B3. */
export const partnerOf = (id: BusId): BusId => `${kindOf(id) === "A" ? "B" : "A"}${pairOf(id)}` as BusId;

/** A single bus can go as long as another bus remains. */
export const canRemoveBus = (ids: BusId[], id: BusId): boolean => ids.includes(id) && ids.length > 1;

/** The "add" items every bus right-click menu starts with: "Add bus (B1)"
 *  for each pair that is missing one half (so a bus removed on its own can
 *  come back), then "Add bus pair (An + Bn)" for the next free pair. */
export function busAddItems(
  ids: BusId[],
  act: { addPair: () => void; addBus: (b: BusId) => void },
): Array<{ label: string; action: () => void }> {
  const items = busRows(ids)
    .filter((r) => !r.a || !r.b)
    .map((r) => (r.a ? partnerOf(r.a) : partnerOf(r.b!)))
    .map((missing) => ({ label: `Add bus (${missing})`, action: () => act.addBus(missing) }));
  const next = nextPair(ids);
  if (next !== null) items.push({ label: `Add bus pair (A${next} + B${next})`, action: act.addPair });
  return items;
}

/** Right-click items for one bus: the shared add items, then remove it
 *  alone or remove its whole pair. */
export function busMenuItems(
  ids: BusId[],
  id: BusId,
  act: { addPair: () => void; addBus: (b: BusId) => void; removeBus: (b: BusId) => void; removePair: (n: number) => void },
): { add: Array<{ label: string; action: () => void }>; remove: Array<{ label: string; action: () => void }> } {
  const n = pairOf(id);
  const partner = partnerOf(id);
  const add = busAddItems(ids, act);
  const remove = [];
  if (canRemoveBus(ids, id)) remove.push({ label: `Remove ${id}`, action: () => act.removeBus(id) });
  if (ids.includes(partner) && canRemovePair(ids, n)) {
    remove.push({ label: `Remove bus pair (A${n} + B${n})`, action: () => act.removePair(n) });
  }
  return { add, remove };
}

/** Whether pair `n` can be removed: it exists and is not the last pair.
 *  Mirrors the engine's guard in `remove_bus_pair`. */
export function canRemovePair(ids: BusId[], n: number): boolean {
  const pairs = new Set(ids.map(pairOf));
  return pairs.has(n) && pairs.size > 1;
}

/** Number the next added pair gets (lowest free, as the engine picks), or
 *  null when all MAX_BUS_PAIRS are in use. */
export function nextPair(ids: BusId[]): number | null {
  const used = new Set(ids.map(pairOf));
  for (let n = 1; n <= MAX_BUS_PAIRS; n++) if (!used.has(n)) return n;
  return null;
}
