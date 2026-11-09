import { describe, expect, it } from "vitest";
import { clampOffset, dropIndex, inGrip, settleOffset, shiftFor, slotGap, type Slot } from "./reorderMath";

/** Four 100 px items 4 px apart, starting at x = 10: [10..110] [114..214] [218..318] [322..422]. */
const even = (): Slot[] => [10, 114, 218, 322].map((start) => ({ start, size: 100 }));
/** Sections of different widths (a hardware group of two, buses of four…). */
const uneven = (): Slot[] => [
  { start: 0, size: 200 },
  { start: 204, size: 340 },
  { start: 548, size: 90 },
];

describe("slotGap", () => {
  it("measures the space between neighbours", () => {
    expect(slotGap(even())).toBe(4);
    expect(slotGap(uneven())).toBe(4);
    expect(slotGap([{ start: 5, size: 50 }])).toBe(0);
    expect(slotGap([])).toBe(0);
  });
});

describe("clampOffset", () => {
  it("keeps the dragged item inside the span of its siblings", () => {
    expect(clampOffset(even(), 1, -500)).toBe(-104); // flush with the first slot
    expect(clampOffset(even(), 1, 500)).toBe(208); // flush with the last
    expect(clampOffset(even(), 1, 30)).toBe(30);
  });

  it("works for items of different sizes", () => {
    const s = uneven();
    expect(clampOffset(s, 2, -9999)).toBe(-548);
    expect(clampOffset(s, 0, 9999)).toBe(638 - 200);
  });
});

describe("dropIndex", () => {
  it("stays put until the leading edge passes a neighbour's middle", () => {
    // Slot middles: 60, 164, 268, 372. Item 1 spans 114..214.
    expect(dropIndex(even(), 1, 0)).toBe(1);
    expect(dropIndex(even(), 1, 50)).toBe(1); // trailing edge 264, short of 268
    expect(dropIndex(even(), 1, 54)).toBe(1); // level with it: not past yet
    expect(dropIndex(even(), 1, 55)).toBe(2);
    expect(dropIndex(even(), 1, -50)).toBe(1); // leading edge 64, still right of 60
    expect(dropIndex(even(), 1, -54)).toBe(0);
  });

  /** The reason for the rule: a column grabbed by its name near one side only
   *  has to be pulled over half of its neighbour, not a whole column. */
  it("needs about half a slot of travel to swap with a neighbour, either way", () => {
    expect(dropIndex(even(), 1, 55)).toBe(2);
    expect(dropIndex(even(), 2, -55)).toBe(1);
    expect(dropIndex(even(), 1, 55)).toBeLessThan(104); // a whole slot would be 104
  });

  it("covers the whole row", () => {
    expect(dropIndex(even(), 0, 9999)).toBe(3);
    expect(dropIndex(even(), 3, -9999)).toBe(0);
  });

  it("counts every neighbour passed, giving the index in the new arrangement", () => {
    expect(dropIndex(even(), 0, 220)).toBe(2); // trailing edge 330: past 164 and 268, not 372
    expect(dropIndex(even(), 3, -220)).toBe(1); // leading edge 102: past 372 and 268, not 164
  });

  it("copes with sections of different widths", () => {
    const s = uneven(); // middles 100, 374, 593
    // The first section is 200 wide: its trailing edge starts at 200.
    expect(dropIndex(s, 0, 150)).toBe(0); // 350
    expect(dropIndex(s, 0, 175)).toBe(1); // 375 passes the wide section's middle
    expect(dropIndex(s, 0, 393)).toBe(1); // 593: level with the last middle
    expect(dropIndex(s, 0, 394)).toBe(2);
    // The last section pulled left: its leading edge starts at 548.
    expect(dropIndex(s, 2, -170)).toBe(2); // 378: still right of 374
    expect(dropIndex(s, 2, -175)).toBe(1); // 373 passes it
    expect(dropIndex(s, 2, -494)).toBe(0); // 54
  });
});

describe("shiftFor", () => {
  it("slides the items the dragged one passes back by its own size", () => {
    // Item 1 hovering at index 3: items 2 and 3 move up by its size.
    expect([0, 1, 2, 3].map((j) => shiftFor(j, 1, 3, 104))).toEqual([0, 0, -104, -104]);
    // Item 3 hovering at index 1: items 1 and 2 move down.
    expect([0, 1, 2, 3].map((j) => shiftFor(j, 3, 1, 104))).toEqual([0, 104, 104, 0]);
  });

  it("moves nothing when the item has not changed place", () => {
    expect([0, 1, 2, 3].map((j) => shiftFor(j, 2, 2, 104))).toEqual([0, 0, 0, 0]);
  });
});

describe("settleOffset", () => {
  it("is zero where the item started", () => {
    expect(settleOffset(even(), 2, 2, 4)).toBe(0);
  });

  it("rests in the slot of the new arrangement", () => {
    // Item 0 to the end: items 1..3 each move up one slot, so it lands where item 3 was.
    expect(settleOffset(even(), 0, 3, 4)).toBe(312);
    expect(settleOffset(even(), 3, 0, 4)).toBe(-312);
    expect(settleOffset(even(), 1, 2, 4)).toBe(104);
  });

  it("accounts for different sizes: it lands after the items it passed, not at their old places", () => {
    const s = uneven();
    // Section 0 (200 wide) moved to the end: it starts after the 340 and 90 wide ones and two gaps.
    expect(settleOffset(s, 0, 2, 4)).toBe(340 + 4 + 90 + 4);
    // Section 2 (90 wide) moved to the front: it lands at the row's start.
    expect(settleOffset(s, 2, 0, 4)).toBe(-548);
  });

  /** The dragged item and the slid-aside items must tile the row with no overlap
   *  or hole, or the drop would visibly jump when the order is committed. */
  it("agrees with the shifts: every item ends up in a distinct, gap-separated place", () => {
    for (const slots of [even(), uneven()]) {
      const gap = slotGap(slots);
      for (let from = 0; from < slots.length; from++) {
        for (let to = 0; to < slots.length; to++) {
          const placed = slots.map((s, j) =>
            j === from ? { start: s.start + settleOffset(slots, from, to, gap), size: s.size } : { start: s.start + shiftFor(j, from, to, slots[from]!.size + gap), size: s.size },
          );
          placed.sort((a, b) => a.start - b.start);
          expect(placed[0]!.start).toBe(slots[0]!.start);
          for (let k = 1; k < placed.length; k++) expect(placed[k]!.start).toBe(placed[k - 1]!.start + placed[k - 1]!.size + gap);
        }
      }
    }
  });
});

describe("inGrip", () => {
  /** A column is picked up from its top edge down to where its faders begin. */
  it("allows a press above the top of the faders, and only above", () => {
    const fadersTop = 240;
    expect(inGrip(0, fadersTop)).toBe(true); // the column's very top
    expect(inGrip(239.5, fadersTop)).toBe(true);
    expect(inGrip(240, fadersTop)).toBe(false); // exactly on the faders' edge is on the faders
    expect(inGrip(300, fadersTop)).toBe(false);
    expect(inGrip(900, fadersTop)).toBe(false); // knobs, buttons, the bottom of the column
  });

  /** A minimized column has no faders: all of it is the tab. */
  it("allows a press anywhere on an item with no faders", () => {
    for (const y of [-5, 0, 40, 5000]) expect(inGrip(y, null)).toBe(true);
  });
});
