/** Chapter 90 P-12: the rebuilt resize grips' geometry and the mixer area
 *  (chapter 50 §2, §5.13). The grips lie in the 8 px transparent margin
 *  outside the mixer: L-shaped corners with 32 px arms, side grips over the
 *  middle third of each side and never under 48 px; nothing reaches the mixer. */
import { describe, expect, it } from "vitest";
import {
  GRIP_ARM,
  OUTER_MARGIN,
  WINDOW_MIN,
  gripAt,
  gripRects,
  inRect,
  marginFor,
  mixerArea,
  restoredSize,
  type Grip,
  type GripRect,
} from "./grips";

const grip = (grips: Grip[], edge: Grip["edge"]): Grip => {
  const g = grips.find((x) => x.edge === edge);
  expect(g, `${edge} grip`).toBeDefined();
  return g!;
};

function expectRect(r: GripRect | undefined, x: number, y: number, width: number, height: number, tol = 0.01) {
  expect(r).toBeDefined();
  expect(Math.abs(r!.x - x), "x").toBeLessThanOrEqual(tol);
  expect(Math.abs(r!.y - y), "y").toBeLessThanOrEqual(tol);
  expect(Math.abs(r!.width - width), "width").toBeLessThanOrEqual(tol);
  expect(Math.abs(r!.height - height), "height").toBeLessThanOrEqual(tol);
}

describe("P-12 the resize grips' geometry", () => {
  const big = gripRects(1152, 816);
  const at = (x: number, y: number) => gripAt(big, x, y);

  it("uses an 8 px margin and 32 px arms", () => {
    expect(OUTER_MARGIN).toBe(8);
    expect(GRIP_ARM).toBe(32);
    expect(WINDOW_MIN).toEqual({ width: 336, height: 256 });
  });

  it("gives each grip the single-direction cursor whose arrow points into the window", () => {
    const want: Record<string, string> = {
      North: "s-resize",
      South: "n-resize",
      West: "e-resize",
      East: "w-resize",
      NorthWest: "se-resize",
      NorthEast: "sw-resize",
      SouthWest: "ne-resize",
      SouthEast: "nw-resize",
    };
    for (const size of [[1152, 816], [336, 256], [120, 120]] as [number, number][]) {
      const grips = gripRects(...size);
      expect(grips).toHaveLength(8);
      for (const g of grips) {
        expect(g.cursor, `${g.edge} at ${size.join("x")}`).toBe(want[g.edge]);
        // Never one of the double-headed cursors the grips used before 2026-11-10.
        expect(["ns-resize", "ew-resize", "nwse-resize", "nesw-resize"]).not.toContain(g.cursor);
      }
    }
  });

  it("leaves the mixer's outermost pixels to the mixer", () => {
    for (const [x, y] of [
      [8, 8],
      [8, 20],
      [576, 8],
      [8, 408],
      [1143, 408],
      [576, 807],
      [8, 807],
      [1143, 807],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBeNull();
    }
  });

  it("puts the corners in an L of 32 px arms, 8 px thick", () => {
    for (const [x, y] of [
      [1, 1],
      [31, 1],
      [1, 31],
      [7, 7],
      [7, 20],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("NorthWest");
    }
    expect(at(32, 1)).toBeNull();
    expect(at(1, 32)).toBeNull();
    expect(at(1151, 1)).toBe("NorthEast");
    expect(at(1120, 1)).toBe("NorthEast");
    expect(at(1119, 1)).toBeNull();
    expect(at(1151, 815)).toBe("SouthEast");
    expect(at(1144, 784)).toBe("SouthEast");
    expect(at(1144, 783)).toBeNull();
    expect(at(0, 815)).toBe("SouthWest");
  });

  it("puts the side grips over the middle third of each side, in the margin", () => {
    for (const [x, y] of [
      [576, 0],
      [576, 7],
      [384, 1],
      [767, 1],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("North");
    }
    expect(at(383, 1)).toBeNull();
    expect(at(768, 1)).toBeNull();
    expect(at(300, 1)).toBeNull();
    expect(at(0, 408)).toBe("West");
    expect(at(7, 408)).toBe("West");
    expect(at(3, 100)).toBeNull();
    expect(at(1151, 408)).toBe("East");
    expect(at(1144, 408)).toBe("East");
    expect(at(576, 815)).toBe("South");
    expect(at(576, 808)).toBe("South");
  });

  it("sizes the side grips from the window", () => {
    expectRect(grip(big, "North").rects[0], 384, 0, 384, 8);
    expectRect(grip(big, "South").rects[0], 384, 808, 384, 8);
    expectRect(grip(big, "West").rects[0], 0, 272, 8, 272);
    expectRect(grip(big, "East").rects[0], 1144, 272, 8, 272);

    const min = gripRects(336, 256);
    expectRect(grip(min, "North").rects[0], 112, 0, 112, 8);
    expectRect(grip(min, "West").rects[0], 0, 85.33, 8, 85.33);

    // Smaller than the window allows: the 48 px floor.
    const tiny = gripRects(120, 120);
    expectRect(grip(tiny, "North").rects[0], 36, 0, 48, 8);
    expectRect(grip(tiny, "West").rects[0], 0, 36, 8, 48);
  });

  it("builds each corner from exactly two rectangles, 32 × 8 and 8 × 32", () => {
    for (const edge of ["NorthWest", "NorthEast", "SouthWest", "SouthEast"] as const) {
      const sizes = grip(big, edge).rects.map((r) => `${r.width}x${r.height}`);
      expect(sizes, edge).toEqual(["32x8", "8x32"]);
    }
    expectRect(grip(big, "SouthEast").rects[0], 1120, 808, 32, 8);
    expectRect(grip(big, "SouthEast").rects[1], 1144, 784, 8, 32);
    for (const edge of ["North", "South", "East", "West"] as const) expect(grip(big, edge).rects, edge).toHaveLength(1);
    expect(big).toHaveLength(8);
  });

  it("never lets a grip contain a point of the mixer area, at any integer point", () => {
    for (const [W, H] of [
      [1152, 816],
      [336, 256],
      [120, 120],
    ] as const) {
      const grips = gripRects(W, H);
      const area = mixerArea(W, H, false);
      for (let x = 0; x < W; x++) {
        for (let y = 0; y < H; y++) {
          if (!inRect(area, x, y)) continue;
          if (gripAt(grips, x, y) !== null) throw new Error(`${W}×${H}: a grip contains the mixer point (${x}, ${y})`);
        }
      }
    }
  });

  it("lets the corner win where a corner and a side overlap, in a window too small", () => {
    const grips = gripRects(50, 50);
    expect(gripAt(grips, 5, 1)).toBe("NorthWest");
    expect(gripAt(grips, 45, 1)).toBe("NorthEast");
  });

  it("gives the mixer area, maximised and not", () => {
    expect(mixerArea(1152, 816, false)).toEqual({ x: 8, y: 8, width: 1136, height: 800 });
    expect(mixerArea(1152, 816, true)).toEqual({ x: 0, y: 0, width: 1152, height: 816 });
    expect(marginFor(false, true)).toBe(8);
    expect(marginFor(true, true)).toBe(0);
    expect(marginFor(false, false)).toBe(0);
    expect(marginFor(true, false)).toBe(0);
  });
});

describe("the remembered size is the window's, raised to the window minimum", () => {
  it("applies a stored size as the window's", () => {
    expect(restoredSize({ width: 1152, height: 816 })).toEqual({ width: 1152, height: 816 });
  });
  it("raises a size below 336 × 256 (a size stored before the margin existed, or by hand)", () => {
    expect(restoredSize({ width: 320, height: 240 })).toEqual({ width: 336, height: 256 });
    expect(restoredSize({ width: 1136, height: 200 })).toEqual({ width: 1136, height: 256 });
  });
  it("ignores anything without two positive dimensions", () => {
    for (const bad of [null, undefined, 3, "x", {}, { width: 0, height: 500 }, { width: -4, height: 500 }, { width: 500 }, { width: "a", height: 5 }]) {
      expect(restoredSize(bad), JSON.stringify(bad)).toBeNull();
    }
  });
});
