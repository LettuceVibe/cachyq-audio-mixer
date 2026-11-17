/** Chapter 90 P-50: the window minimum follows the layout (chapter 50 §2,
 *  chapter 30 §7.10; owner requests, 2026-11-12 and 2026-11-17). The window
 *  module is driven against a fake window at scale factor 1.5 that records
 *  its calls; `IS_TAURI` is switchable. */
import { beforeEach, describe, expect, it, vi } from "vitest";

const fake = vi.hoisted(() => ({
  tauri: true,
  maximized: false,
  /** Inner size in physical px. */
  inner: { width: 0, height: 0 },
  calls: [] as Array<[string, number, number]>,
}));

vi.mock("./ipc", async (original) => ({
  ...(await original<typeof import("./ipc")>()),
  get IS_TAURI() {
    return fake.tauri;
  },
}));

vi.mock("@tauri-apps/api/window", async (original) => {
  const real = await original<typeof import("@tauri-apps/api/window")>();
  const win = {
    setMinSize: async (s: { width: number; height: number }) => void fake.calls.push(["min", s.width, s.height]),
    setSize: async (s: { width: number; height: number }) => void fake.calls.push(["size", s.width, s.height]),
    scaleFactor: async () => 1.5,
    innerSize: async () => new real.PhysicalSize(fake.inner.width, fake.inner.height),
    isMaximized: async () => fake.maximized,
  };
  return { ...real, getCurrentWindow: () => win };
});

import { FULL_MIN_MIXER, MINI_MIN_MIXER, applyMinSize, minWindowSize } from "./window";

/** Apply a layout's minimum to a window of the given physical inner size. */
async function apply(mini: boolean, width: number, height: number, maximized = false) {
  fake.inner = { width, height };
  fake.maximized = maximized;
  await applyMinSize(mini);
  return fake.calls;
}

beforeEach(() => {
  fake.tauri = true;
  fake.calls = [];
});

describe("P-50: window minimum by layout", () => {
  it("full layout: mixer 637 × 274 plus the margins", () => {
    expect(minWindowSize(false)).toEqual({ width: FULL_MIN_MIXER.width + 12, height: FULL_MIN_MIXER.height + 12 });
    expect(minWindowSize(false)).toEqual({ width: 649, height: 286 });
  });

  it("Mini: mixer 484 × 357 plus the margins, not the configured width 332", () => {
    expect(minWindowSize(true)).toEqual({ width: MINI_MIN_MIXER.width + 12, height: MINI_MIN_MIXER.height + 12 });
    expect(minWindowSize(true)).toEqual({ width: 496, height: 369 });
  });

  it("Mini on 600 × 450 physical (400 × 300): minimum, then size 496 × 369", async () => {
    expect(await apply(true, 600, 450)).toEqual([
      ["min", 496, 369],
      ["size", 496, 369],
    ]);
  });

  it("Mini on 1350 × 450 physical (900 × 300): only the height grows", async () => {
    expect(await apply(true, 1350, 450)).toEqual([
      ["min", 496, 369],
      ["size", 900, 369],
    ]);
  });

  it("a maximised window gets the minimum but no size", async () => {
    expect(await apply(true, 600, 450, true)).toEqual([["min", 496, 369]]);
  });

  it("full on 744 × 552 physical (496 × 368): size 649 × 368", async () => {
    expect(await apply(false, 744, 552)).toEqual([
      ["min", 649, 286],
      ["size", 649, 368],
    ]);
  });

  it("a window at or above the minimum gets no size call", async () => {
    expect(await apply(true, 744, 554)).toEqual([["min", 496, 369]]); // 496 × 369.33
    fake.calls = [];
    expect(await apply(false, 1212, 642)).toEqual([["min", 649, 286]]); // 808 × 428
  });

  it("outside the shell nothing is called", async () => {
    fake.tauri = false;
    expect(await apply(true, 600, 450)).toEqual([]);
    expect(await apply(false, 600, 450)).toEqual([]);
  });
});
