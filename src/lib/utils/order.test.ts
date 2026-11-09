import { describe, expect, it } from "vitest";
import type { BusId, RackOrder, StripKind } from "../types";
import { applyOrder, emptyOrder, groupOrder, isFolded, moveInView, moveItem, normalizeOrder, orderOf, rackView, withFolded } from "./order";

const strip = (id: number, kind: StripKind) => ({ id, kind });
const bus = (id: BusId) => ({ id });

describe("applyOrder", () => {
  const key = (n: number) => n;

  it("puts listed items first, in the listed order, and the rest after in their own order", () => {
    expect(applyOrder([1, 2, 3, 4, 5], [4, 2], key)).toEqual([4, 2, 1, 3, 5]);
  });

  it("is the identity for an empty order", () => {
    expect(applyOrder([3, 1, 2], [], key)).toEqual([3, 1, 2]);
  });

  /** A strip removed since the order was saved must not leave a hole or crash. */
  it("ignores listed keys that are not there", () => {
    expect(applyOrder([1, 2], [9, 2, 8], key)).toEqual([2, 1]);
  });

  it("uses the first mention of a repeated key", () => {
    expect(applyOrder([1, 2, 3], [3, 1, 3], key)).toEqual([3, 1, 2]);
  });

  it("never mutates its inputs", () => {
    const items = [1, 2, 3];
    const order = [3, 2];
    applyOrder(items, order, key);
    expect(items).toEqual([1, 2, 3]);
    expect(order).toEqual([3, 2]);
  });
});

describe("moveItem", () => {
  it("moves forward and back, landing at the target index of the result", () => {
    expect(moveItem(["a", "b", "c", "d"], 0, 2)).toEqual(["b", "c", "a", "d"]);
    expect(moveItem(["a", "b", "c", "d"], 3, 1)).toEqual(["a", "d", "b", "c"]);
  });

  it("is a no-op for the same place or a bad source", () => {
    expect(moveItem(["a", "b"], 1, 1)).toEqual(["a", "b"]);
    expect(moveItem(["a", "b"], 5, 0)).toEqual(["a", "b"]);
    expect(moveItem(["a", "b"], -1, 0)).toEqual(["a", "b"]);
  });

  it("clamps the target", () => {
    expect(moveItem(["a", "b", "c"], 0, 99)).toEqual(["b", "c", "a"]);
    expect(moveItem(["a", "b", "c"], 2, -4)).toEqual(["c", "a", "b"]);
  });
});

describe("groupOrder", () => {
  it("defaults to hardware, virtual, buses", () => {
    expect(groupOrder(undefined)).toEqual(["hardware", "virtual", "buses"]);
    expect(groupOrder([])).toEqual(["hardware", "virtual", "buses"]);
  });

  it("puts saved sections first and never loses one", () => {
    expect(groupOrder(["buses", "hardware"])).toEqual(["buses", "hardware", "virtual"]);
    expect(groupOrder(["virtual", "virtual"])).toEqual(["virtual", "hardware", "buses"]);
  });
});

describe("rackView", () => {
  const strips = [strip(1, "hardware"), strip(2, "virtual"), strip(3, "virtual"), strip(4, "hardware")];
  const buses = [bus("A1"), bus("A2"), bus("B1"), bus("B2"), bus("A3"), bus("B3")]; // engine append order

  it("shows the default arrangement when nothing was moved", () => {
    const v = rackView(strips, buses, undefined);
    expect(v.groups).toEqual(["hardware", "virtual", "buses"]);
    expect(v.hardware).toEqual([1, 4]);
    expect(v.virtual).toEqual([2, 3]);
    // The engine appends A1 A2 B1 B2 A3 B3; the rack has always shown A before B.
    expect(v.buses).toEqual(["A1", "A2", "A3", "B1", "B2", "B3"]);
  });

  it("applies a saved order within each section", () => {
    const order: RackOrder = { groups: ["buses", "virtual", "hardware"], strips: [4, 3, 2, 1], buses: ["B1", "A1"] };
    const v = rackView(strips, buses, order);
    expect(v.groups).toEqual(["buses", "virtual", "hardware"]);
    expect(v.hardware).toEqual([4, 1]);
    expect(v.virtual).toEqual([3, 2]);
    expect(v.buses).toEqual(["B1", "A1", "A2", "A3", "B2", "B3"]);
  });

  /** A strip added after the order was saved belongs at the end of its section. */
  it("puts new strips and buses last", () => {
    // Any drag saves the whole list, so a bus added afterwards is not in it.
    const order: RackOrder = { groups: [], strips: [3, 2], buses: ["B2", "B1", "A1", "A2", "A3", "B3"] };
    const v = rackView([...strips, strip(9, "virtual")], [...buses, bus("A4")], order);
    expect(v.virtual).toEqual([3, 2, 9]);
    expect(v.buses).toEqual(["B2", "B1", "A1", "A2", "A3", "B3", "A4"]);
  });

  it("shows buses the order does not mention in their natural A-then-B order", () => {
    const v = rackView(strips, buses, { groups: [], strips: [], buses: ["B2"] });
    expect(v.buses).toEqual(["B2", "A1", "A2", "A3", "B1", "B3"]);
  });

  it("does not mix kinds up: a hardware id listed among virtual ones stays in its own section", () => {
    const v = rackView(strips, buses, { groups: [], strips: [2, 1, 3], buses: [] });
    expect(v.hardware).toEqual([1, 4]);
    expect(v.virtual).toEqual([2, 3]);
  });
});

describe("moving and saving", () => {
  const strips = [strip(1, "hardware"), strip(2, "virtual"), strip(3, "virtual")];
  const buses = [bus("A1"), bus("B1")];

  it("a drag within one section only changes that section", () => {
    const view = rackView(strips, buses, undefined);
    const moved = moveInView(view, "virtual", 0, 1);
    expect(moved.virtual).toEqual([3, 2]);
    expect(moved.hardware).toEqual(view.hardware);
    expect(moved.buses).toEqual(view.buses);
    expect(view.virtual).toEqual([2, 3]); // the original view is untouched
  });

  it("dragging a heading reorders the sections", () => {
    const moved = moveInView(rackView(strips, buses, undefined), "groups", 2, 0);
    expect(moved.groups).toEqual(["buses", "hardware", "virtual"]);
  });

  /** What gets saved must reproduce exactly what was on screen. */
  it("saving a view and reading it back gives the same view", () => {
    let view = rackView(strips, buses, undefined);
    view = moveInView(view, "groups", 0, 2);
    view = moveInView(view, "virtual", 1, 0);
    view = moveInView(view, "buses", 1, 0);
    const again = rackView(strips, buses, orderOf(view));
    expect(again).toEqual(view);
    expect(again.groups).toEqual(["virtual", "buses", "hardware"]);
    expect(again.virtual).toEqual([3, 2]);
    expect(again.buses).toEqual(["B1", "A1"]);
  });
});

describe("minimized columns", () => {
  const strips = [strip(1, "hardware"), strip(2, "virtual"), strip(3, "virtual")];
  const buses = [bus("A1"), bus("B1")];

  it("starts with nothing minimized, whatever an older engine sent", () => {
    expect(isFolded(undefined, { strip: 1 })).toBe(false);
    expect(isFolded(emptyOrder(), { bus: "A1" })).toBe(false);
    // No folded lists at all (a profile saved before columns could be minimized).
    expect(isFolded({ groups: [], strips: [], buses: [] }, { strip: 1 })).toBe(false);
    expect(normalizeOrder(undefined)).toEqual(emptyOrder());
    expect(normalizeOrder({ groups: ["buses"], strips: [2], buses: [] }).foldedStrips).toEqual([]);
  });

  it("minimizes and restores strips and buses independently", () => {
    let order = withFolded(undefined, { strip: 2 }, true);
    order = withFolded(order, { bus: "B1" }, true);
    expect(isFolded(order, { strip: 2 })).toBe(true);
    expect(isFolded(order, { strip: 3 })).toBe(false);
    expect(isFolded(order, { bus: "B1" })).toBe(true);
    // A strip id and a bus id never collide: they are separate lists.
    expect(isFolded(order, { bus: "A1" })).toBe(false);
    order = withFolded(order, { strip: 2 }, false);
    expect(isFolded(order, { strip: 2 })).toBe(false);
    expect(isFolded(order, { bus: "B1" })).toBe(true);
  });

  it("lists a column once however often it is minimized, and never mutates the old order", () => {
    const before = withFolded(undefined, { strip: 1 }, true);
    const twice = withFolded(before, { strip: 1 }, true);
    expect(twice.foldedStrips).toEqual([1]);
    expect(before.foldedStrips).toEqual([1]);
    const restored = withFolded(before, { strip: 1 }, false);
    expect(restored.foldedStrips).toEqual([]);
    expect(before.foldedStrips).toEqual([1]);
  });

  it("keeps the arrangement when a column is minimized", () => {
    const arranged: RackOrder = { groups: ["buses"], strips: [3, 2, 1], buses: ["B1", "A1"] };
    const folded = withFolded(arranged, { strip: 3 }, true);
    expect(folded.groups).toEqual(["buses"]);
    expect(folded.strips).toEqual([3, 2, 1]);
    expect(folded.buses).toEqual(["B1", "A1"]);
  });

  /** A drag saves the view as a whole; it must not forget what is minimized. */
  it("keeps what is minimized when a column is dragged", () => {
    const folded = withFolded(withFolded(undefined, { strip: 2 }, true), { bus: "A1" }, true);
    const view = moveInView(rackView(strips, buses, folded), "virtual", 0, 1);
    const saved = orderOf(view, folded);
    expect(saved.strips).toEqual([1, 3, 2]);
    expect(saved.foldedStrips).toEqual([2]);
    expect(saved.foldedBuses).toEqual(["A1"]);
    // Minimizing changes no position: the view is the same either way.
    expect(rackView(strips, buses, folded)).toEqual(rackView(strips, buses, undefined));
  });

  it("orderOf without a current order saves nothing as minimized", () => {
    const saved = orderOf(rackView(strips, buses, undefined));
    expect(saved.foldedStrips).toEqual([]);
    expect(saved.foldedBuses).toEqual([]);
  });
});
