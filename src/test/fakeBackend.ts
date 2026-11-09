/** A recording stand-in for the backend (chapter 30 §7.2): every call is
 *  logged and resolves at once unless a test overrides it, and the four
 *  pushed events can be fired by hand. */
import type { Backend, Unlisten } from "../lib/backend";
import type { AppState, MeterFrame, StartRetry, UiPrefs } from "../lib/types";
import { clone } from "./fixtures";

export interface Call {
  name: string;
  args: unknown[];
}

type Listener<T> = (v: T) => void;

export interface FakeBackend {
  backend: Backend;
  calls: Call[];
  /** Calls of one operation, in order. */
  callsOf(name: keyof Backend): unknown[][];
  /** Replace one operation (e.g. to make it reject). */
  override<K extends keyof Backend>(name: K, impl: Backend[K]): void;
  emitState(state: AppState): void;
  emitMeters(frame: MeterFrame): void;
  emitStartRetry(notice: StartRetry): void;
  emitReconnect(): void;
  /** How many listeners each event has now. */
  listeners(): { state: number; meters: number; startRetry: number; reconnect: number };
}

const stockPrefs = (): UiPrefs => ({
  theme: {
    knobColor: null,
    knobPointer: null,
    buttonA: null,
    buttonB: null,
    buttonMute: null,
    buttonSolo: null,
    ledColors: [],
    meterBottom: null,
    meterTop: null,
    columns: {},
  },
  eqPresets: [],
});

export function fakeBackend(state: AppState): FakeBackend {
  const calls: Call[] = [];
  const subs = {
    state: new Set<Listener<AppState>>(),
    meters: new Set<Listener<MeterFrame>>(),
    startRetry: new Set<Listener<StartRetry>>(),
    reconnect: new Set<Listener<void>>(),
  };
  const subscribe =
    <T>(set: Set<Listener<T>>) =>
    async (cb: Listener<T>): Promise<Unlisten> => {
      set.add(cb);
      return () => set.delete(cb);
    };
  // Answers for the operations that return something; everything else
  // resolves to undefined.
  const answers: Partial<Record<keyof Backend, () => unknown>> = {
    getState: () => clone(state),
    getUiPrefs: () => stockPrefs(),
    setUiPrefs: () => stockPrefs(),
    getStartRetry: () => 0,
    getReconnecting: () => false,
    getAutostart: () => false,
  };
  const overrides: Partial<Record<keyof Backend, (...a: unknown[]) => unknown>> = {
    onState: subscribe(subs.state) as (...a: unknown[]) => unknown,
    onMeters: subscribe(subs.meters) as (...a: unknown[]) => unknown,
    onStartRetry: subscribe(subs.startRetry) as (...a: unknown[]) => unknown,
    onReconnect: subscribe(subs.reconnect) as (...a: unknown[]) => unknown,
  };

  const backend = new Proxy({} as Backend, {
    get(_t, prop: string) {
      return (...args: unknown[]) => {
        calls.push({ name: prop, args });
        const own = overrides[prop as keyof Backend];
        if (own) return own(...args);
        const answer = answers[prop as keyof Backend];
        return Promise.resolve(answer ? answer() : undefined);
      };
    },
  });

  return {
    backend,
    calls,
    callsOf: (name) => calls.filter((c) => c.name === name).map((c) => c.args),
    override: (name, impl) => {
      overrides[name] = impl as unknown as (...a: unknown[]) => unknown;
    },
    emitState: (s) => subs.state.forEach((cb) => cb(clone(s))),
    emitMeters: (f) => subs.meters.forEach((cb) => cb(f)),
    emitStartRetry: (n) => subs.startRetry.forEach((cb) => cb(n)),
    emitReconnect: () => subs.reconnect.forEach((cb) => cb()),
    listeners: () => ({
      state: subs.state.size,
      meters: subs.meters.size,
      startRetry: subs.startRetry.size,
      reconnect: subs.reconnect.size,
    }),
  };
}

/** A hand-driven animation-frame source: callbacks queue until `flush`. */
export function manualFrames(): { request: (cb: (t: number) => void) => void; flush: (t?: number) => number; pending: () => number } {
  let queue: Array<(t: number) => void> = [];
  return {
    request: (cb) => {
      queue.push(cb);
    },
    flush: (t = 0) => {
      const run = queue;
      queue = [];
      run.forEach((cb) => cb(t));
      return run.length;
    },
    pending: () => queue.length,
  };
}
