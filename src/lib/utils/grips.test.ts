/** Chapter 90 P-12: the rebuilt resize grips' geometry (chapter 50 §5.13).
 *  A 3 px band at the window's outer edge, L-shaped 16 px corners, side
 *  grips over the middle third of each side and never under 48 px. */
import { describe, expect, it } from "vitest";
import { gripAt, gripRects, type Grip, type GripRect } from "./grips";

const grip = (grips: Grip[], edge: Grip["edge"]): Grip => {
  const g = grips.find((x) => x.edge === edge);
  expect(g, `${edge} grip`).toBeDefined();
  return g!;
};

function expectRect(r: GripRect | undefined, x: number, y: number, width: number, height: number) {
  expect(r).toBeDefined();
  // "within 1 px" (chapter 90 P-12): positions may be rounded.
  expect(Math.abs(r!.x - x)).toBeLessThanOrEqual(1);
  expect(Math.abs(r!.y - y)).toBeLessThanOrEqual(1);
  expect(Math.abs(r!.width - width)).toBeLessThanOrEqual(1);
  expect(Math.abs(r!.height - height)).toBeLessThanOrEqual(1);
}

describe("P-12 the resize grips' geometry", () => {
  const big = gripRects(1136, 800);
  const at = (x: number, y: number) => gripAt(big, x, y);

  it("puts the corners in an L of 16 px arms, 3 px thick", () => {
    expect(at(1, 1)).toBe("NorthWest");
    expect(at(15, 1)).toBe("NorthWest");
    expect(at(1, 15)).toBe("NorthWest");
    expect(at(17, 1)).toBeNull();
    expect(at(1, 17)).toBeNull();
    expect(at(4, 4)).toBeNull();
    expect(at(1135, 1)).toBe("NorthEast");
    expect(at(1125, 799)).toBe("SouthEast");
    expect(at(1119, 799)).toBeNull();
  });

  it("puts the side grips over the middle third of each side, at the very edge", () => {
    expect(at(400, 1)).toBe("North");
    expect(at(568, 1)).toBe("North");
    expect(at(568, 4)).toBeNull();
    expect(at(300, 1)).toBeNull();
    expect(at(1, 400)).toBe("West");
    // 4 px inside the left edge belongs to the content.
    expect(at(4, 400)).toBeNull();
    // On the edge but outside the middle third.
    expect(at(1, 100)).toBeNull();
    expect(at(1135, 400)).toBe("East");
    expect(at(568, 799)).toBe("South");
  });

  it("sizes the side grips from the window", () => {
    expectRect(grip(big, "North").rects[0], 378.67, 0, 378.67, 3);
    expectRect(grip(big, "West").rects[0], 0, 266.67, 3, 266.67);

    const min = gripRects(320, 240);
    expectRect(grip(min, "North").rects[0], 106.67, 0, 106.67, 3);
    expectRect(grip(min, "West").rects[0], 0, 80, 3, 80);

    // Smaller than the window allows: the 48 px floor.
    const tiny = gripRects(120, 90);
    expectRect(grip(tiny, "North").rects[0], 36, 0, 48, 3);
    expectRect(grip(tiny, "West").rects[0], 0, 21, 3, 48);
  });

  it("builds each corner from exactly two rectangles, 16 × 3 and 3 × 16", () => {
    for (const edge of ["NorthWest", "NorthEast", "SouthWest", "SouthEast"] as const) {
      const sizes = grip(big, edge).rects.map((r) => `${r.width}x${r.height}`);
      expect(sizes, edge).toEqual(["16x3", "3x16"]);
    }
    for (const edge of ["North", "South", "East", "West"] as const) expect(grip(big, edge).rects, edge).toHaveLength(1);
    expect(big).toHaveLength(8);
  });
});
