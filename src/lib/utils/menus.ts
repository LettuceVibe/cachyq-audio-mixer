/** Right-click menu building blocks shared by the columns (chapter 10 §5.3,
 *  §6.4; chapter 50 §4.2, §5.7). */
import type { MenuItem } from "../state/ui.svelte";
import type { BusId } from "../types";
import { busAddItems, busMenuItems } from "./buses";

export const REMOVE_CONFIRM = "Click again to remove";

/** A separator row: an empty, inert item (the right-click menu draws an
 *  empty disabled item as a line). */
export const separator = (): MenuItem => ({ label: "", action: () => {}, disabled: true });

/** The non-empty groups, with a separator between each two. */
export function joinGroups(...groups: MenuItem[][]): MenuItem[] {
  const out: MenuItem[] = [];
  for (const g of groups) {
    if (g.length === 0) continue;
    if (out.length > 0) out.push(separator());
    out.push(...g);
  }
  return out;
}

export interface BusActions {
  addPair: () => void;
  addBus: (b: BusId) => void;
  removeBus: (b: BusId) => void;
  removePair: (n: number) => void;
}

/** The bus menu for one bus: add items, then remove items that ask twice. */
export function busMenu(ids: BusId[], id: BusId, act: BusActions): MenuItem[] {
  const { add, remove } = busMenuItems(ids, id, act);
  return joinGroups(
    add,
    remove.map((r) => ({ ...r, danger: true, confirm: REMOVE_CONFIRM })),
  );
}

/** Only the add items (empty space between routing buttons). */
export function busAddMenu(ids: BusId[], act: Pick<BusActions, "addPair" | "addBus">): MenuItem[] {
  return busAddItems(ids, act);
}
