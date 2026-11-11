/** Chapter 90 P-12: the rebuilt resize grips' geometry and the mixer area
 *  (chapter 50 §2, §5.13). The grips lie in the 6 px transparent margin
 *  outside the mixer, where the owner marked them (2026-11-11): L-shaped
 *  corners with 40 px arms and a 144 px piece centred on each side, the same
 *  length at every window size. The rest of the margin is a dead zone;
 *  nothing reaches the mixer. */
import { describe, expect, it } from "vitest";
import {
  GRIP_ARM,
  GRIP_SIDE,
  OUTER_MARGIN,
  WINDOW_MIN,
  gripAt,
  gripRects,
  inRect,
  marginFor,
  marginsFor,
  mixerArea,
  restoredSize,
  sideSpan,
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
 *  no grip, and no point lies in two grips. */
function expectGripsInMarginOnly(W: number, H: number, tiled?: Tiled) {
  const grips = gripRects(W, H, tiled);
  const area = mixerArea(W, H, false, tiled);
  for (let x = 0; x < W; x++) {
    for (let y = 0; y < H; y++) {
      let holding = 0;
      for (const g of grips) if (g.rects.some((r) => inRect(r, x, y))) holding++;
      if (holding > (inRect(area, x, y) ? 0 : 1)) {
        throw new Error(`${W}×${H} ${JSON.stringify(tiled)}: (${x}, ${y}) lies in ${holding} grips`);
      }
    }
  }
}

describe("P-12 the resize grips' geometry", () => {
  const big = gripRects(1144, 808);
  const at = (x: number, y: number) => gripAt(big, x, y);

  it("uses a 6 px margin, 40 px arms and 144 px side grips", () => {
    expect(OUTER_MARGIN).toBe(6);
    expect(GRIP_ARM).toBe(40);
    expect(GRIP_SIDE).toBe(144);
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

  it("puts the corners in an L of 40 px arms, 6 px thick", () => {
    for (const [x, y] of [
      [0, 0],
      [5, 5],
      [39, 0],
      [39, 5],
      [0, 39],
      [5, 39],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBe("NorthWest");
    }
    // Past an arm's end: the dead zone.
    expect(at(40, 5)).toBeNull();
    expect(at(5, 40)).toBeNull();
    expect(at(1143, 0)).toBe("NorthEast");
    expect(at(1104, 5)).toBe("NorthEast");
    expect(at(1103, 5)).toBeNull();
    expect(at(1138, 39)).toBe("NorthEast");
    expect(at(1138, 40)).toBeNull();
    expect(at(1143, 807)).toBe("SouthEast");
    expect(at(1138, 768)).toBe("SouthEast");
    expect(at(1138, 767)).toBeNull();
    expect(at(1104, 802)).toBe("SouthEast");
    expect(at(1103, 802)).toBeNull();
    expect(at(0, 807)).toBe("SouthWest");
    expect(at(39, 802)).toBe("SouthWest");
    expect(at(40, 802)).toBeNull();
    expect(at(5, 768)).toBe("SouthWest");
    expect(at(5, 767)).toBeNull();
  });

  it("puts a 144 px grip at the middle of each side, in the margin", () => {
    for (const x of [500, 572, 643]) {
      expect(at(x, 0), `(${x}, 0)`).toBe("North");
      expect(at(x, 5), `(${x}, 5)`).toBe("North");
      expect(at(x, 6), `(${x}, 6)`).toBeNull();
      expect(at(x, 807), `(${x}, 807)`).toBe("South");
      expect(at(x, 802), `(${x}, 802)`).toBe("South");
      expect(at(x, 801), `(${x}, 801)`).toBeNull();
    }
    for (const y of [332, 404, 475]) {
      expect(at(0, y), `(0, ${y})`).toBe("West");
      expect(at(5, y), `(5, ${y})`).toBe("West");
      expect(at(6, y), `(6, ${y})`).toBeNull();
      expect(at(1143, y), `(1143, ${y})`).toBe("East");
      expect(at(1138, y), `(1138, ${y})`).toBe("East");
      expect(at(1137, y), `(1137, ${y})`).toBeNull();
    }
  });

  it("leaves the rest of the margin to the dead zone", () => {
    for (const [x, y] of [
      [499, 1],
      [644, 1],
      [300, 1],
      [900, 1],
      [40, 1],
      [1103, 1],
      [300, 805],
      [644, 805],
      [1, 331],
      [1, 476],
      [1, 100],
      [1, 700],
      [1141, 331],
      [1141, 476],
      [1141, 100],
      // The points of chapter 90 P-12.
      [40, 0],
      [0, 40],
      [1103, 0],
      [1138, 40],
      [0, 767],
      [1103, 807],
      [1138, 767],
      [499, 0],
      [644, 0],
      [499, 807],
      [0, 331],
      [0, 476],
      [1143, 331],
      [1143, 476],
      [300, 0],
      [1143, 600],
      [800, 807],
    ] as const) {
      expect(at(x, y), `(${x}, ${y})`).toBeNull();
      expect(inRect(mixerArea(1144, 808, false), x, y), `(${x}, ${y}) is in the margin`).toBe(false);
    }
  });

  it("gives the side grips the same length at every window size", () => {
    expectRect(grip(big, "North").rects[0], 500, 0, 144, 6);
    expectRect(grip(big, "South").rects[0], 500, 802, 144, 6);
    expectRect(grip(big, "West").rects[0], 0, 332, 6, 144);
    expectRect(grip(big, "East").rects[0], 1138, 332, 6, 144);

    const def = gripRects(808, 428);
    expectRect(grip(def, "North").rects[0], 332, 0, 144, 6);
    expectRect(grip(def, "West").rects[0], 0, 142, 6, 144);
    // The dead gaps from a corner's arm to the side grip.
    expect(grip(def, "North").rects[0]!.x - GRIP_ARM).toBe(292);
    expect(grip(def, "West").rects[0]!.y - GRIP_ARM).toBe(102);

    const min = gripRects(332, 252);
    expectRect(grip(min, "North").rects[0], 94, 0, 144, 6);
    expectRect(grip(min, "South").rects[0], 94, 246, 144, 6);
    expectRect(grip(min, "West").rects[0], 0, 54, 6, 144);
    expectRect(grip(min, "East").rects[0], 326, 54, 6, 144);
    expect(grip(min, "North").rects[0]!.x - GRIP_ARM).toBe(54);
    expect(grip(min, "West").rects[0]!.y - GRIP_ARM).toBe(14);
    expect([gripAt(min, 40, 0), gripAt(min, 93, 0), gripAt(min, 94, 0)]).toEqual([null, null, "North"]);
    expect([gripAt(min, 0, 53), gripAt(min, 0, 54)]).toEqual([null, "West"]);

    const wide = gripRects(2561, 1407);
    expectRect(grip(wide, "North").rects[0], 1208.5, 0, 144, 6);
    expectRect(grip(wide, "West").rects[0], 0, 631.5, 6, 144);
  });

  it("shortens a side grip to what lies between the arms on a side too short, and drops it when nothing is left", () => {
    expect(sideSpan(224)).toEqual({ start: 40, length: 144 });
    expect(sideSpan(223)).toEqual({ start: 40, length: 143 });
    expect(sideSpan(120)).toEqual({ start: 40, length: 40 });
    const small = gripRects(200, 200);
    expectRect(grip(small, "North").rects[0], 40, 0, 120, 6);
    expectRect(grip(small, "West").rects[0], 0, 40, 6, 120);
    expect(gripRects(80, 80).map((g) => g.edge)).toEqual(["NorthWest", "NorthEast", "SouthWest", "SouthEast"]);
  });

  it("builds each corner from exactly two rectangles, 40 × 6 and 6 × 40", () => {
    for (const edge of ["NorthWest", "NorthEast", "SouthWest", "SouthEast"] as const) {
      const sizes = grip(big, edge).rects.map((r) => `${r.width}x${r.height}`);
      expect(sizes, edge).toEqual(["40x6", "6x40"]);
    }
    expectRect(grip(big, "NorthWest").rects[0], 0, 0, 40, 6);
    expectRect(grip(big, "NorthWest").rects[1], 0, 0, 6, 40);
    expectRect(grip(big, "SouthEast").rects[0], 1104, 802, 40, 6);
    expectRect(grip(big, "SouthEast").rects[1], 1138, 768, 6, 40);
    for (const edge of ["North", "South", "East", "West"] as const) expect(grip(big, edge).rects, edge).toHaveLength(1);
    expect(big).toHaveLength(8);
  });

  it("never lets a grip contain a point of the mixer area, nor two grips share a point, at any integer point", () => {
    for (const [W, H] of [
      [1144, 808],
      [332, 252],
      [200, 200],
    ] as const) {
      expectGripsInMarginOnly(W, H);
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
    // In the margin (dead zone), not the mixer.
    for (const [x, y] of [[1, 1], [0, 0], [39, 5], [1, 806], [0, 807]] as const) {
      expect(gripAt(g, x, y), `(${x}, ${y})`).toBeNull();
      expect(inRect(area, x, y), `(${x}, ${y}) is in the margin`).toBe(false);
    }
    expect(gripAt(g, 572, 0)).toBe("North");
    expect(gripAt(g, 1143, 1)).toBe("NorthEast");
    expect(gripAt(g, 1143, 807)).toBe("SouthEast");
    // The remaining grips keep their rectangles.
    expectRect(grip(g, "North").rects[0], 500, 0, 144, 6);
    expectRect(grip(g, "South").rects[0], 500, 802, 144, 6);
    expectRect(grip(g, "East").rects[0], 1138, 332, 6, 144);
  });

  it("top-left quarter: only South, East and SouthEast", () => {
    const t = T({ top: true, left: true });
    expect(mixerArea(1144, 808, false, t)).toEqual({ x: 0, y: 0, width: 1138, height: 802 });
    expect(edges(t)).toEqual(new Set(["South", "East", "SouthEast"]));
    const g = gripRects(1144, 808, t);
    // (572, 0) is the mixer's (no margin at the top); (1143, 0) and (0, 807) are dead zone.
    expect(gripAt(g, 572, 0)).toBeNull();
    expect(inRect(mixerArea(1144, 808, false, t), 572, 0)).toBe(true);
    expect(gripAt(g, 1143, 0)).toBeNull();
    expect(gripAt(g, 1143, 1)).toBeNull();
    expect(gripAt(g, 0, 807)).toBeNull();
    expect(gripAt(g, 572, 807)).toBe("South");
    expect(gripAt(g, 1143, 404)).toBe("East");
    expect(gripAt(g, 1143, 807)).toBe("SouthEast");
  });

  it("left half: East only; all four: no margin and no grip", () => {
    const half = T({ top: true, bottom: true, left: true });
    expect(mixerArea(1144, 808, false, half)).toEqual({ x: 0, y: 0, width: 1138, height: 808 });
    expect(edges(half)).toEqual(new Set(["East"]));
    expectRect(grip(gripRects(1144, 808, half), "East").rects[0], 1138, 332, 6, 144);
    const lr = T({ left: true, right: true });
    expect(edges(lr)).toEqual(new Set(["North", "South"]));
    expectRect(grip(gripRects(1144, 808, lr), "North").rects[0], 500, 0, 144, 6);
    expectRect(grip(gripRects(1144, 808, lr), "South").rects[0], 500, 802, 144, 6);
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

  it("for all 16 combinations: no grip touches the mixer area or lies on a tiled edge", { timeout: 60_000 }, () => {
    const sides = { North: ["top"], South: ["bottom"], West: ["left"], East: ["right"], NorthWest: ["top", "left"], NorthEast: ["top", "right"], SouthWest: ["bottom", "left"], SouthEast: ["bottom", "right"] } as const;
    for (let bits = 0; bits < 16; bits++) {
      const t = T({ top: !!(bits & 1), right: !!(bits & 2), bottom: !!(bits & 4), left: !!(bits & 8) });
      const g = gripRects(1144, 808, t);
      for (const gr of g) for (const side of sides[gr.edge]) expect(t[side], `${gr.edge} with ${JSON.stringify(t)}`).toBe(false);
      expectGripsInMarginOnly(1144, 808, t);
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
