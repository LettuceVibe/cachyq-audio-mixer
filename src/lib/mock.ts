/** The simulated backend (chapter 30 §9): a plausible mixer with live meters,
 *  for the browser preview and for tests. */
import type { Backend } from "./backend";
import { todo } from "./todo";

export interface MockOptions {
  /** Random source in [0, 1); defaults to Math.random. */
  random?: () => number;
  /** Turn the simulated sources' drift and waveforms off: each strip then
   *  sits at its pinned level (or its base level) exactly. */
  drift?: boolean;
  /** Pin strips' source levels, in dBFS, by strip id. */
  sourceLevels?: Record<number, number>;
}

export interface MockBackend extends Backend {
  /** Stops the meter timer. */
  stop(): void;
}

export function createMockBackend(_options: MockOptions = {}): MockBackend {
  return todo("mock backend (chapter 30 §9)");
}
