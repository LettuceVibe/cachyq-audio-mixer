import { describe, expect, it } from "vitest";
import type { BusId } from "../types";
import { busAddItems, busMenuItems, busRows, byBusOrder, canRemoveBus, canRemovePair, nextPair, pairOf, partnerOf } from "./buses";

describe("bus ids", () => {
  const engineOrder: BusId[] = ["A1", "A2", "B1", "B2", "A3", "B3"];

  it("sort A before B, then by pair number", () => {
    expect([...engineOrder].sort(byBusOrder)).toEqual(["A1", "A2", "A3", "B1", "B2", "B3"]);
  });

  it("number the next pair, up to the maximum", () => {
    expect(nextPair(["A1", "A2", "B1", "B2"])).toBe(3);
    expect(nextPair(engineOrder)).toBe(4);
    expect(nextPair(["A1", "A2", "A4", "B1", "B2", "B4"])).toBe(3); // reuses a removed pair's number
    const all = Array.from({ length: 8 }, (_, i) => [`A${i + 1}`, `B${i + 1}`] as BusId[]).flat();
    expect(nextPair(all)).toBeNull();
    expect(pairOf("B10" as BusId)).toBe(10);
  });

  it("let any pair be removed except the last one", () => {
    expect(canRemovePair(engineOrder, 1)).toBe(true); // A1 + B1 are not special
    expect(canRemovePair(engineOrder, 2)).toBe(true);
    expect(canRemovePair(engineOrder, 3)).toBe(true);
    expect(canRemovePair(engineOrder, 4)).toBe(false); // not present
    expect(canRemovePair(["A2", "B2"], 2)).toBe(false); // the last pair stays
    expect(canRemovePair(["A2", "B2", "A3"], 2)).toBe(true);
  });

  it("lay out one routing row per pair, keeping a lone bus on its own row", () => {
    expect(busRows(["A1", "A2", "B2", "B1", "A3"])).toEqual([
      { n: 1, a: "A1", b: "B1" },
      { n: 2, a: "A2", b: "B2" },
      { n: 3, a: "A3" },
    ]);
    expect(busRows(["B1", "A2"])).toEqual([{ n: 1, b: "B1" }, { n: 2, a: "A2" }]);
  });

  it("remove a single bus unless it is the last one, and offer its partner back", () => {
    expect(partnerOf("A3")).toBe("B3");
    expect(partnerOf("B1")).toBe("A1");
    expect(canRemoveBus(["A1", "B1"], "B1")).toBe(true);
    expect(canRemoveBus(["A1"], "A1")).toBe(false);

    const noop = { addPair: () => {}, addBus: () => {}, removeBus: () => {}, removePair: () => {} };
    const full = busMenuItems(["A1", "A2", "B1", "B2"], "A1", noop);
    expect(full.add.map((i) => i.label)).toEqual(["Add bus pair (A3 + B3)"]);
    expect(full.remove.map((i) => i.label)).toEqual(["Remove A1", "Remove bus pair (A1 + B1)"]);

    const lone = busMenuItems(["A1", "A2", "B2"], "A1", noop);
    expect(lone.add.map((i) => i.label)).toEqual(["Add bus (B1)", "Add bus pair (A3 + B3)"]);
    expect(lone.remove.map((i) => i.label)).toEqual(["Remove A1"]);
  });

  it("offer every missing half as 'Add bus', above 'Add bus pair'", () => {
    const added: string[] = [];
    const act = { addPair: () => added.push("pair"), addBus: (b: BusId) => added.push(b) };
    // A Mini mode profile: only A1. Right-clicking anywhere offers B1 back.
    expect(busAddItems(["A1"], act).map((i) => i.label)).toEqual(["Add bus (B1)", "Add bus pair (A2 + B2)"]);
    // Two pairs each missing a half, in pair order.
    const items = busAddItems(["B1", "A2", "A3", "B3"], act);
    expect(items.map((i) => i.label)).toEqual(["Add bus (A1)", "Add bus (B2)", "Add bus pair (A4 + B4)"]);
    items[1]!.action();
    expect(added).toEqual(["B2"]);
    // Complete pairs: just the next pair.
    expect(busAddItems(["A1", "B1"], act).map((i) => i.label)).toEqual(["Add bus pair (A2 + B2)"]);
  });
});
