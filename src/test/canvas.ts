/** A canvas that draws nothing, for component tests under jsdom.
 *
 *  jsdom has no 2D context: `getContext("2d")` returns null. The kept
 *  `LedPreview` (on the Colors panel's METERS tab) takes the context as given
 *  and draws on every animation frame, so a frame that fires while it is on
 *  screen throws an unhandled error and fails the run even when every test
 *  passes. Tests that show the METERS tab call this in `beforeEach`; the spy
 *  is undone by `vi.restoreAllMocks()`. Every method is a no-op, and the two
 *  that hand something back return a stand-in. */
import { vi } from "vitest";

export function stubCanvas(): void {
  const ctx = new Proxy(
    {},
    {
      get: (_t, p) =>
        p === "measureText" ? () => ({ width: 0 }) : p === "createLinearGradient" ? () => ({ addColorStop() {} }) : () => {},
      set: () => true,
    },
  );
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as never);
}
