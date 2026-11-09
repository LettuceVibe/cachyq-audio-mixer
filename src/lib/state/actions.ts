/** Menu actions that several components share, bound to the mixer store. */
import type { MenuItem } from "./ui.svelte";
import { mixer } from "./mixer.svelte";
import { busMenu, busAddMenu, type BusActions } from "../utils/menus";
import type { BusId } from "../types";

export const busActions: BusActions = {
  addPair: () => void mixer.addBusPair(),
  addBus: (b) => void mixer.addBus(b),
  removeBus: (b) => void mixer.removeBus(b),
  removePair: (n) => void mixer.removeBusPair(n),
};

const ids = (): BusId[] => mixer.buses.map((b) => b.id);

/** The bus menu for `id` (bus name row, routing buttons). */
export const busMenuFor = (id: BusId): MenuItem[] => busMenu(ids(), id, busActions);

/** The add items only. */
export const busAddMenuItems = (): MenuItem[] => busAddMenu(ids(), busActions);

/** "Add hardware input" and its two siblings (chapter 10 §5.8). */
export const addStripItems = (): MenuItem[] => [
  { label: "Add hardware input", action: () => void mixer.addStrip("hardware") },
  { label: "Add virtual input", action: () => void mixer.addStrip("virtual") },
  { label: "Add virtual mini input", action: () => void mixer.addStrip("virtual", true) },
];
