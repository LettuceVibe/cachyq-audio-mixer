/** Chapter 90 P-12: the rebuilt resize grips' geometry and the mixer area
 *  (chapter 50 §2, §5.13). The grips lie in the 2 px transparent margin
 *  outside the mixer: L-shaped corners with 10 px arms, side grips over the
 *  middle 20 % of each side with no floor; nothing reaches the mixer. */
import { describe, expect, it } from "vitest";
import {
  GRIP_ARM,
  OUTER_MARGIN,
  WINDOW_MIN,
  gripAt,
  gripRects,
  inRect,
  marginFor,
  marginsFor,
  mixerArea,
  restoredSize,
  type Grip,
  type GripRect,
  type Tiled,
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

  it("uses a 2 px margin and 10 px arms", () => {
    expect(OUTER_MARGIN).toBe(2);
    expect(GRIP_ARM).toBe(10);
    expect(WINDOW_MIN).toEqual({ width: 324, height: 244 });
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
    for (const size of [[1144, 808], [324, 244], [120, 120]] as [number, number][]) {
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
      [2, 2],
      [2, 20],
      [572, 2],
      [2, 404],
      [1141, 404],
      [572, 805],
      [2, 805],
      [1141, 805],
      [3, 3],
      [3, 20],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBeNull();
    }
  });

  it("puts the corners in an L of 10 px arms, 2 px thick", () => {
    for (const [x, y] of [
      [0, 0],
      [1, 1],
      [9, 1],
      [1, 9],
      [1, 5],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("NorthWest");
    }
    expect(at(10, 1)).toBeNull();
    expect(at(1, 10)).toBeNull();
    expect(at(1, 20)).toBeNull();
    expect(at(1143, 1)).toBe("NorthEast");
    expect(at(1134, 1)).toBe("NorthEast");
    expect(at(1133, 1)).toBeNull();
    expect(at(1143, 807)).toBe("SouthEast");
    expect(at(1142, 798)).toBe("SouthEast");
    expect(at(1142, 797)).toBeNull();
    expect(at(0, 807)).toBe("SouthWest");
  });

  it("puts the side grips over the middle 20 % of each side, in the margin", () => {
    for (const [x, y] of [
      [572, 0],
      [572, 1],
      [458, 1],
      [686, 1],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("North");
    }
    for (const [x, y] of [
      [457, 1],
      [687, 1],
      [383, 1],
      [761, 1],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBeNull();
    }
    for (const [x, y] of [
      [0, 404],
      [1, 404],
      [1, 324],
      [1, 484],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("West");
    }
    expect(at(1, 323)).toBeNull();
    expect(at(1, 485)).toBeNull();
    expect(at(1, 100)).toBeNull();
    expect(at(1143, 404)).toBe("East");
    expect(at(1142, 404)).toBe("East");
    expect(at(572, 807)).toBe("South");
    expect(at(572, 806)).toBe("South");
  });

  it("sizes the side grips from the window, with no floor", () => {
    expectRect(grip(big, "North").rects[0], 457.6, 0, 228.8, 2);
    expectRect(grip(big, "South").rects[0], 457.6, 806, 228.8, 2);
    expectRect(grip(big, "West").rects[0], 0, 323.2, 2, 161.6);
    expectRect(grip(big, "East").rects[0], 1142, 323.2, 2, 161.6);

    const min = gripRects(324, 244);
    expectRect(grip(min, "North").rects[0], 129.6, 0, 64.8, 2);
    expectRect(grip(min, "West").rects[0], 0, 97.6, 2, 48.8);
    // The gaps from a corner's arm to the side grip.
    expect(grip(min, "North").rects[0]!.x - GRIP_ARM).toBeCloseTo(119.6, 2);
    expect(grip(min, "West").rects[0]!.y - GRIP_ARM).toBeCloseTo(87.6, 2);

    // Smaller than the window allows: no floor.
    const tiny = gripRects(120, 120);
    expectRect(grip(tiny, "North").rects[0], 48, 0, 24, 2);
    expectRect(grip(tiny, "West").rects[0], 0, 48, 2, 24);
  });

  it("builds each corner from exactly two rectangles, 10 × 2 and 2 × 10", () => {
    for (const edge of ["NorthWest", "NorthEast", "SouthWest", "SouthEast"] as const) {
      const sizes = grip(big, edge).rects.map((r) => `${r.width}x${r.height}`);
      expect(sizes, edge).toEqual(["10x2", "2x10"]);
    }
    expectRect(grip(big, "SouthEast").rects[0], 1134, 806, 10, 2);
    expectRect(grip(big, "SouthEast").rects[1], 1142, 798, 2, 10);
    for (const edge of ["North", "South", "East", "West"] as const) expect(grip(big, edge).rects, edge).toHaveLength(1);
    expect(big).toHaveLength(8);
  });

  it("never lets a grip contain a point of the mixer area, at any integer point", () => {
    for (const [W, H] of [
      [1144, 808],
      [324, 244],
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
    expect(mixerArea(1144, 808, false)).toEqual({ x: 2, y: 2, width: 1140, height: 804 });
    expect(mixerArea(1144, 808, true)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
    expect(marginFor(false, true)).toBe(2);
    expect(marginFor(true, true)).toBe(0);
    expect(marginFor(false, false)).toBe(0);
    expect(marginFor(true, false)).toBe(0);
  });
});

describe("P-12 tiled edges have no margin and no grips (owner decision, 2026-11-10)", () => {
  const T = (t: Partial<Tiled>): Tiled => ({ top: false, right: false, bottom: false, left: false, ...t });
  const edges = (t: Tiled) => new Set(gripRects(1144, 808, t).map((g) => g.edge));

  it("left tiled only: no margin on the left, no West, NorthWest or SouthWest grip", () => {
    const t = T({ left: true });
    expect(marginsFor(false, true, t)).toEqual({ top: 2, right: 2, bottom: 2, left: 0 });
    const area = mixerArea(1144, 808, false, t);
    expect(area).toEqual({ x: 0, y: 2, width: 1142, height: 804 });
    expect(edges(t)).toEqual(new Set(["North", "South", "East", "NorthEast", "SouthEast"]));
    const g = gripRects(1144, 808, t);
    for (const [x, y] of [[0, 404], [1, 404], [1, 1], [1, 20], [0, 807]] as const) expect(gripAt(g, x, y), `(${x}, ${y})`).toBeNull();
    expect(inRect(area, 0, 404) && inRect(area, 1, 404) && inRect(area, 1, 20)).toBe(true);
    // In the margin (dead zone), not the mixer.
    expect(inRect(area, 1, 1) || inRect(area, 1, 806)).toBe(false);
    expect(gripAt(g, 572, 0)).toBe("North");
    expect(gripAt(g, 1143, 1)).toBe("NorthEast");
    expect(gripAt(g, 1143, 807)).toBe("SouthEast");
    // The remaining grips keep their rectangles.
    expectRect(grip(g, "North").rects[0], 457.6, 0, 228.8, 2);
    expectRect(grip(g, "East").rects[0], 1142, 323.2, 2, 161.6);
  });

  it("top-left quarter: only South, East and SouthEast", () => {
    const t = T({ top: true, left: true });
    expect(mixerArea(1144, 808, false, t)).toEqual({ x: 0, y: 0, width: 1142, height: 806 });
    expect(edges(t)).toEqual(new Set(["South", "East", "SouthEast"]));
    const g = gripRects(1144, 808, t);
    expect(gripAt(g, 572, 0)).toBeNull();
    expect(gripAt(g, 1143, 1)).toBeNull();
    expect(gripAt(g, 0, 807)).toBeNull();
    expect(gripAt(g, 1143, 807)).toBe("SouthEast");
  });

  it("left half: East only; all four: no margin and no grip", () => {
    const half = T({ top: true, bottom: true, left: true });
    expect(mixerArea(1144, 808, false, half)).toEqual({ x: 0, y: 0, width: 1142, height: 808 });
    expect(edges(half)).toEqual(new Set(["East"]));
    const all = T({ top: true, right: true, bottom: true, left: true });
    expect(mixerArea(1144, 808, false, all)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
    expect(marginsFor(false, true, all)).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    expect(gripRects(1144, 808, all)).toEqual([]);
  });

  it("maximised with any tiled flags is as maximised", () => {
    for (const t of [T({}), T({ left: true }), T({ top: true, right: true })]) {
      expect(mixerArea(1144, 808, true, t)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
      expect(marginsFor(true, true, t)).toEqual({ top: 0, right: 0, bottom: 0, left: 0 });
    }
  });

  it("for all 16 combinations: no grip touches the mixer area or lies on a tiled edge", () => {
    const sides = { North: ["top"], South: ["bottom"], West: ["left"], East: ["right"], NorthWest: ["top", "left"], NorthEast: ["top", "right"], SouthWest: ["bottom", "left"], SouthEast: ["bottom", "right"] } as const;
    for (let bits = 0; bits < 16; bits++) {
      const t = T({ top: !!(bits & 1), right: !!(bits & 2), bottom: !!(bits & 4), left: !!(bits & 8) });
      const g = gripRects(1144, 808, t);
      for (const gr of g) for (const side of sides[gr.edge]) expect(t[side], `${gr.edge} with ${JSON.stringify(t)}`).toBe(false);
      const area = mixerArea(1144, 808, false, t);
      for (const gr of g) {
        for (const r of gr.rects) {
          // A grip rectangle and the mixer area never overlap (integer points).
          for (let x = Math.floor(r.x); x < r.x + r.width; x++) {
            for (let y = Math.floor(r.y); y < r.y + r.height; y++) {
              if (inRect(r, x, y) && inRect(area, x, y)) throw new Error(`${gr.edge} contains mixer point (${x}, ${y}) with ${JSON.stringify(t)}`);
            }
          }
        }
      }
    }
  });
});

describe("the remembered size is the window's, raised to the window minimum", () => {
  it("applies a stored size as the window's", () => {
    expect(restoredSize({ width: 1144, height: 808 })).toEqual({ width: 1144, height: 808 });
  });
  it("raises a size below 324 × 244 (a size stored before the margin existed, or by hand)", () => {
    expect(restoredSize({ width: 320, height: 240 })).toEqual({ width: 324, height: 244 });
    expect(restoredSize({ width: 1136, height: 200 })).toEqual({ width: 1136, height: 244 });
  });
  it("ignores anything without two positive dimensions", () => {
    for (const bad of [null, undefined, 3, "x", {}, { width: 0, height: 500 }, { width: -4, height: 500 }, { width: 500 }, { width: "a", height: 5 }]) {
      expect(restoredSize(bad), JSON.stringify(bad)).toBeNull();
    }
  });
});
