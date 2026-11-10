/** Chapter 90 P-12: the rebuilt resize grips' geometry and the mixer area
 *  (chapter 50 §2, §5.13). The grips lie in the 4 px transparent margin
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
  const big = gripRects(1144, 808);
  const at = (x: number, y: number) => gripAt(big, x, y);

  it("uses a 4 px margin and 32 px arms", () => {
    expect(OUTER_MARGIN).toBe(4);
    expect(GRIP_ARM).toBe(32);
    expect(WINDOW_MIN).toEqual({ width: 328, height: 248 });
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
    for (const size of [[1144, 808], [328, 248], [120, 120]] as [number, number][]) {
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
      [4, 4],
      [4, 20],
      [572, 4],
      [4, 404],
      [1139, 404],
      [572, 803],
      [4, 803],
      [1139, 803],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBeNull();
    }
  });

  it("puts the corners in an L of 32 px arms, 4 px thick", () => {
    for (const [x, y] of [
      [1, 1],
      [31, 1],
      [1, 31],
      [3, 3],
      [3, 20],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("NorthWest");
    }
    expect(at(32, 1)).toBeNull();
    expect(at(1, 32)).toBeNull();
    expect(at(1143, 1)).toBe("NorthEast");
    expect(at(1112, 1)).toBe("NorthEast");
    expect(at(1111, 1)).toBeNull();
    expect(at(1143, 807)).toBe("SouthEast");
    expect(at(1140, 776)).toBe("SouthEast");
    expect(at(1140, 775)).toBeNull();
    expect(at(0, 807)).toBe("SouthWest");
  });

  it("puts the side grips over the middle third of each side, in the margin", () => {
    for (const [x, y] of [
      [572, 0],
      [572, 3],
      [382, 1],
      [762, 1],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("North");
    }
    expect(at(381, 1)).toBeNull();
    expect(at(763, 1)).toBeNull();
    expect(at(300, 1)).toBeNull();
    expect(at(0, 404)).toBe("West");
    expect(at(3, 404)).toBe("West");
    expect(at(3, 100)).toBeNull();
    expect(at(1143, 404)).toBe("East");
    expect(at(1140, 404)).toBe("East");
    expect(at(572, 807)).toBe("South");
    expect(at(572, 804)).toBe("South");
  });

  it("sizes the side grips from the window", () => {
    expectRect(grip(big, "North").rects[0], 381.33, 0, 381.33, 4);
    expectRect(grip(big, "South").rects[0], 381.33, 804, 381.33, 4);
    expectRect(grip(big, "West").rects[0], 0, 269.33, 4, 269.33);
    expectRect(grip(big, "East").rects[0], 1140, 269.33, 4, 269.33);

    const min = gripRects(328, 248);
    expectRect(grip(min, "North").rects[0], 109.33, 0, 109.33, 4);
    expectRect(grip(min, "West").rects[0], 0, 82.67, 4, 82.67);

    // Smaller than the window allows: the 48 px floor.
    const tiny = gripRects(120, 120);
    expectRect(grip(tiny, "North").rects[0], 36, 0, 48, 4);
    expectRect(grip(tiny, "West").rects[0], 0, 36, 4, 48);
  });

  it("builds each corner from exactly two rectangles, 32 × 4 and 4 × 32", () => {
    for (const edge of ["NorthWest", "NorthEast", "SouthWest", "SouthEast"] as const) {
      const sizes = grip(big, edge).rects.map((r) => `${r.width}x${r.height}`);
      expect(sizes, edge).toEqual(["32x4", "4x32"]);
    }
    expectRect(grip(big, "SouthEast").rects[0], 1112, 804, 32, 4);
    expectRect(grip(big, "SouthEast").rects[1], 1140, 776, 4, 32);
    for (const edge of ["North", "South", "East", "West"] as const) expect(grip(big, edge).rects, edge).toHaveLength(1);
    expect(big).toHaveLength(8);
  });

  it("never lets a grip contain a point of the mixer area, at any integer point", () => {
    for (const [W, H] of [
      [1144, 808],
      [328, 248],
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
    expect(mixerArea(1144, 808, false)).toEqual({ x: 4, y: 4, width: 1136, height: 800 });
    expect(mixerArea(1144, 808, true)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
    expect(marginFor(false, true)).toBe(4);
    expect(marginFor(true, true)).toBe(0);
    expect(marginFor(false, false)).toBe(0);
    expect(marginFor(true, false)).toBe(0);
  });
});

describe("the remembered size is the window's, raised to the window minimum", () => {
  it("applies a stored size as the window's", () => {
    expect(restoredSize({ width: 1144, height: 808 })).toEqual({ width: 1144, height: 808 });
  });
  it("raises a size below 328 × 248 (a size stored before the margin existed, or by hand)", () => {
    expect(restoredSize({ width: 320, height: 240 })).toEqual({ width: 328, height: 248 });
    expect(restoredSize({ width: 1136, height: 200 })).toEqual({ width: 1136, height: 248 });
  });
  it("ignores anything without two positive dimensions", () => {
    for (const bad of [null, undefined, 3, "x", {}, { width: 0, height: 500 }, { width: -4, height: 500 }, { width: 500 }, { width: "a", height: 5 }]) {
      expect(restoredSize(bad), JSON.stringify(bad)).toBeNull();
    }
  });
});
