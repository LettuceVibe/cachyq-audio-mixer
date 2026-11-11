/** Chapter 90 P-12: the rebuilt resize grips' geometry and the mixer area
 *  (chapter 50 §2, §5.13). The grips cover the whole 6 px transparent margin
 *  outside the mixer: L-shaped corners with 20 px arms, and each side between
 *  its corners, so the window resizes from anywhere along an edge; nothing
 *  reaches the mixer. */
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

/** Every integer point of a W × H window: a point of the mixer area lies in
 *  no grip, a point outside it in exactly one. */
function expectMarginCovered(W: number, H: number, tiled?: Tiled) {
  const grips = gripRects(W, H, tiled);
  const area = mixerArea(W, H, false, tiled);
  for (let x = 0; x < W; x++) {
    for (let y = 0; y < H; y++) {
      let holding = 0;
      for (const g of grips) if (g.rects.some((r) => inRect(r, x, y))) holding++;
      const want = inRect(area, x, y) ? 0 : 1;
      if (holding !== want) throw new Error(`${W}×${H} ${JSON.stringify(tiled)}: (${x}, ${y}) lies in ${holding} grips, not ${want}`);
    }
  }
}

describe("P-12 the resize grips' geometry", () => {
  const big = gripRects(1144, 808);
  const at = (x: number, y: number) => gripAt(big, x, y);

  it("uses a 6 px margin and 20 px arms", () => {
    expect(OUTER_MARGIN).toBe(6);
    expect(GRIP_ARM).toBe(20);
    expect(WINDOW_MIN).toEqual({ width: 332, height: 252 });
  });

  it("gives each grip the standard double-headed cursor for its direction", () => {
    const want: Record<string, string> = {
      North: "ns-resize",
      South: "ns-resize",
      West: "ew-resize",
      East: "ew-resize",
      NorthWest: "nwse-resize",
      NorthEast: "nesw-resize",
      SouthWest: "nesw-resize",
      SouthEast: "nwse-resize",
    };
    for (const size of [[1144, 808], [332, 252], [120, 120]] as [number, number][]) {
      const grips = gripRects(...size);
      expect(grips).toHaveLength(8);
      for (const g of grips) expect(g.cursor, `${g.edge} at ${size.join("x")}`).toBe(want[g.edge]);
    }
  });

  it("leaves the mixer's outermost pixels to the mixer", () => {
    for (const [x, y] of [
      [6, 6],
      [6, 20],
      [572, 6],
      [6, 404],
      [1137, 404],
      [572, 801],
      [6, 801],
      [1137, 801],
      [7, 7],
      [7, 20],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBeNull();
    }
  });

  it("puts the corners in an L of 20 px arms, 6 px thick", () => {
    for (const [x, y] of [
      [0, 0],
      [5, 5],
      [19, 0],
      [19, 5],
      [0, 19],
      [5, 19],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("NorthWest");
    }
    expect(at(20, 5)).toBe("North");
    expect(at(5, 20)).toBe("West");
    expect(at(1143, 0)).toBe("NorthEast");
    expect(at(1124, 5)).toBe("NorthEast");
    expect(at(1124, 0)).toBe("NorthEast");
    expect(at(1123, 0)).toBe("North");
    expect(at(1123, 5)).toBe("North");
    expect(at(1138, 19)).toBe("NorthEast");
    expect(at(1138, 20)).toBe("East");
    expect(at(1143, 807)).toBe("SouthEast");
    expect(at(1138, 788)).toBe("SouthEast");
    expect(at(1138, 787)).toBe("East");
    expect(at(1124, 802)).toBe("SouthEast");
    expect(at(1123, 802)).toBe("South");
    expect(at(0, 807)).toBe("SouthWest");
    expect(at(19, 802)).toBe("SouthWest");
    expect(at(5, 788)).toBe("SouthWest");
    expect(at(5, 787)).toBe("West");
  });

  it("lets each side resize along its whole length between the corners, in the margin", () => {
    for (const x of [20, 100, 300, 572, 900, 1123]) {
      expect(at(x, 0), `(${x}, 0)`).toBe("North");
      expect(at(x, 5), `(${x}, 5)`).toBe("North");
      expect(at(x, 6), `(${x}, 6)`).toBeNull();
      expect(at(x, 807), `(${x}, 807)`).toBe("South");
      expect(at(x, 802), `(${x}, 802)`).toBe("South");
      expect(at(x, 801), `(${x}, 801)`).toBeNull();
    }
    for (const y of [20, 100, 404, 700, 787]) {
      expect(at(0, y), `(0, ${y})`).toBe("West");
      expect(at(5, y), `(5, ${y})`).toBe("West");
      expect(at(6, y), `(6, ${y})`).toBeNull();
      expect(at(1143, y), `(1143, ${y})`).toBe("East");
      expect(at(1138, y), `(1138, ${y})`).toBe("East");
      expect(at(1137, y), `(1137, ${y})`).toBeNull();
    }
  });

  it("sizes the side grips from the window", () => {
    expectRect(grip(big, "North").rects[0], 20, 0, 1104, 6);
    expectRect(grip(big, "South").rects[0], 20, 802, 1104, 6);
    expectRect(grip(big, "West").rects[0], 0, 20, 6, 768);
    expectRect(grip(big, "East").rects[0], 1138, 20, 6, 768);

    const min = gripRects(332, 252);
    expectRect(grip(min, "North").rects[0], 20, 0, 292, 6);
    expectRect(grip(min, "West").rects[0], 0, 20, 6, 212);

    // Smaller than the window allows: what is left between the arms.
    const tiny = gripRects(44, 44);
    expectRect(grip(tiny, "North").rects[0], 20, 0, 4, 6);
    expectRect(grip(tiny, "West").rects[0], 0, 20, 6, 4);
  });

  it("gives no side grip that has no length", () => {
    const edges = gripRects(40, 40).map((g) => g.edge);
    expect(edges).toEqual(["NorthWest", "NorthEast", "SouthWest", "SouthEast"]);
  });

  it("builds each corner from exactly two rectangles, 20 × 6 and 6 × 20", () => {
    for (const edge of ["NorthWest", "NorthEast", "SouthWest", "SouthEast"] as const) {
      const sizes = grip(big, edge).rects.map((r) => `${r.width}x${r.height}`);
      expect(sizes, edge).toEqual(["20x6", "6x20"]);
    }
    expectRect(grip(big, "NorthWest").rects[0], 0, 0, 20, 6);
    expectRect(grip(big, "NorthWest").rects[1], 0, 0, 6, 20);
    expectRect(grip(big, "SouthEast").rects[0], 1124, 802, 20, 6);
    expectRect(grip(big, "SouthEast").rects[1], 1138, 788, 6, 20);
    for (const edge of ["North", "South", "East", "West"] as const) expect(grip(big, edge).rects, edge).toHaveLength(1);
    expect(big).toHaveLength(8);
  });

  it("has no dead zone: every point outside the mixer area lies in exactly one grip, and no point of it in any", () => {
    for (const [W, H] of [
      [1144, 808],
      [332, 252],
      [44, 44],
    ] as const) {
      expectMarginCovered(W, H);
    }
  });

  it("gives the mixer area, maximised and not", () => {
    expect(mixerArea(1144, 808, false)).toEqual({ x: 6, y: 6, width: 1132, height: 796 });
    expect(mixerArea(1144, 808, true)).toEqual({ x: 0, y: 0, width: 1144, height: 808 });
    expect(mixerArea(808, 428, false)).toEqual({ x: 6, y: 6, width: 796, height: 416 });
    expect(mixerArea(WINDOW_MIN.width, WINDOW_MIN.height, false)).toEqual({ x: 6, y: 6, width: 320, height: 240 });
    expect(marginFor(false, true)).toBe(6);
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
    expect(marginsFor(false, true, t)).toEqual({ top: 6, right: 6, bottom: 6, left: 0 });
    const area = mixerArea(1144, 808, false, t);
    expect(area).toEqual({ x: 0, y: 6, width: 1138, height: 796 });
    expect(edges(t)).toEqual(new Set(["North", "South", "East", "NorthEast", "SouthEast"]));
    const g = gripRects(1144, 808, t);
    // The left edge belongs to the mixer.
    for (const [x, y] of [[0, 404], [1, 404], [1, 20], [0, 6], [0, 801]] as const) {
      expect(gripAt(g, x, y), `(${x}, ${y})`).toBeNull();
      expect(inRect(area, x, y), `(${x}, ${y}) is the mixer's`).toBe(true);
    }
    // With no corner there, the top and bottom grips run to the window's left edge.
    expect(gripAt(g, 0, 0)).toBe("North");
    expect(gripAt(g, 1, 5)).toBe("North");
    expect(gripAt(g, 19, 5)).toBe("North");
    expect(gripAt(g, 0, 807)).toBe("South");
    expectRect(grip(g, "North").rects[0], 0, 0, 1124, 6);
    expectRect(grip(g, "South").rects[0], 0, 802, 1124, 6);
    // The other end and the free side are as untiled.
    expect(gripAt(g, 572, 0)).toBe("North");
    expect(gripAt(g, 1143, 1)).toBe("NorthEast");
    expect(gripAt(g, 1143, 807)).toBe("SouthEast");
    expectRect(grip(g, "East").rects[0], 1138, 20, 6, 768);
  });

  it("top-left quarter: only South, East and SouthEast, each running to its tiled end", () => {
    const t = T({ top: true, left: true });
    expect(mixerArea(1144, 808, false, t)).toEqual({ x: 0, y: 0, width: 1138, height: 802 });
    expect(edges(t)).toEqual(new Set(["South", "East", "SouthEast"]));
    const g = gripRects(1144, 808, t);
    expect(gripAt(g, 572, 0)).toBeNull();
    expect(gripAt(g, 0, 404)).toBeNull();
    expect(gripAt(g, 1143, 1)).toBe("East");
    expect(gripAt(g, 0, 807)).toBe("South");
    expect(gripAt(g, 1143, 807)).toBe("SouthEast");
    expectRect(grip(g, "South").rects[0], 0, 802, 1124, 6);
    expectRect(grip(g, "East").rects[0], 1138, 0, 6, 788);
  });

  it("left half: East only, over the whole side; all four: no margin and no grip", () => {
    const half = T({ top: true, bottom: true, left: true });
    expect(mixerArea(1144, 808, false, half)).toEqual({ x: 0, y: 0, width: 1138, height: 808 });
    expect(edges(half)).toEqual(new Set(["East"]));
    expectRect(grip(gripRects(1144, 808, half), "East").rects[0], 1138, 0, 6, 808);
    const lr = T({ left: true, right: true });
    expect(edges(lr)).toEqual(new Set(["North", "South"]));
    expectRect(grip(gripRects(1144, 808, lr), "North").rects[0], 0, 0, 1144, 6);
    expectRect(grip(gripRects(1144, 808, lr), "South").rects[0], 0, 802, 1144, 6);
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

  it("for all 16 combinations: no grip lies on a tiled edge, every point outside the mixer area lies in exactly one grip and none of it in any", { timeout: 60_000 }, () => {
    const sides = { North: ["top"], South: ["bottom"], West: ["left"], East: ["right"], NorthWest: ["top", "left"], NorthEast: ["top", "right"], SouthWest: ["bottom", "left"], SouthEast: ["bottom", "right"] } as const;
    for (let bits = 0; bits < 16; bits++) {
      const t = T({ top: !!(bits & 1), right: !!(bits & 2), bottom: !!(bits & 4), left: !!(bits & 8) });
      const g = gripRects(1144, 808, t);
      for (const gr of g) for (const side of sides[gr.edge]) expect(t[side], `${gr.edge} with ${JSON.stringify(t)}`).toBe(false);
      expectMarginCovered(1144, 808, t);
    }
  });
});

describe("the remembered size is the window's, raised to the window minimum", () => {
  it("applies a stored size as the window's", () => {
    expect(restoredSize({ width: 1144, height: 808 })).toEqual({ width: 1144, height: 808 });
  });
  it("raises a size below 332 × 252 (a size stored with a narrower margin or none, or by hand)", () => {
    expect(restoredSize({ width: 320, height: 240 })).toEqual({ width: 332, height: 252 });
    expect(restoredSize({ width: 324, height: 244 })).toEqual({ width: 332, height: 252 });
    expect(restoredSize({ width: 1136, height: 200 })).toEqual({ width: 1136, height: 252 });
  });
  it("ignores anything without two positive dimensions", () => {
    for (const bad of [null, undefined, 3, "x", {}, { width: 0, height: 500 }, { width: -4, height: 500 }, { width: 500 }, { width: "a", height: 5 }]) {
      expect(restoredSize(bad), JSON.stringify(bad)).toBeNull();
    }
  });
});
