import { describe, expect, it, vi } from "vitest";
import { holdPointer, type Lockable } from "./pointerHold";

/** A fake element + document with just enough of the Pointer Lock API:
 *  `grant()` / `refuse()` play the browser answering a request later. */
function rig(opts: { supported?: boolean; promise?: boolean; throws?: boolean } = {}) {
  const listeners = new Map<string, Set<() => void>>();
  const doc = {
    pointerLockElement: null as Element | null,
    addEventListener: (type: string, cb: () => void) => void (listeners.get(type) ?? listeners.set(type, new Set()).get(type)!).add(cb),
    removeEventListener: (type: string, cb: () => void) => void listeners.get(type)?.delete(cb),
    exitPointerLock: vi.fn(() => {
      doc.pointerLockElement = null;
      queueMicrotask(() => fire("pointerlockchange")); // browsers report an exit asynchronously
    }),
  };
  const fire = (type: string) => [...(listeners.get(type) ?? [])].forEach((cb) => cb());
  const el = {
    ownerDocument: doc,
    requestPointerLock: (opts.supported ?? true)
      ? vi.fn(() => {
          if (opts.throws) throw new Error("NotSupportedError");
          return opts.promise ? Promise.resolve() : undefined;
        })
      : undefined,
  } as unknown as Lockable;
  return {
    doc,
    el,
    count: (type: string) => listeners.get(type)?.size ?? 0,
    grant: () => {
      doc.pointerLockElement = el as unknown as Element;
      fire("pointerlockchange");
    },
    refuse: () => fire("pointerlockerror"),
    /** The browser took the lock away (Esc, alt-tab). */
    lose: () => {
      doc.pointerLockElement = null;
      fire("pointerlockchange");
    },
    settle: () => new Promise((r) => setTimeout(r, 0)),
  };
}

describe("holdPointer", () => {
  it("asks for the lock and reports it once granted", () => {
    const r = rig();
    const hold = holdPointer(r.el, vi.fn());
    expect(r.el.requestPointerLock).toHaveBeenCalledOnce();
    expect(hold.active()).toBe(false); // not until the browser says so
    r.grant();
    expect(hold.active()).toBe(true);
  });

  it("gives the lock back and stops listening when released", async () => {
    const r = rig();
    const onLost = vi.fn();
    const hold = holdPointer(r.el, onLost);
    r.grant();
    hold.release();
    expect(r.doc.exitPointerLock).toHaveBeenCalledOnce();
    await r.settle();
    expect(hold.active()).toBe(false);
    expect(onLost).not.toHaveBeenCalled(); // our own release is not a loss
    expect(r.count("pointerlockchange")).toBe(0);
    expect(r.count("pointerlockerror")).toBe(0);
  });

  /** A click that is over before the browser grants the lock must not leave
   *  the pointer locked, hidden and unmoving. */
  it("undoes a lock that is granted after the press was already released", async () => {
    const r = rig();
    const hold = holdPointer(r.el, vi.fn());
    hold.release(); // the button went up first
    expect(r.count("pointerlockchange")).toBe(1); // still listening: a grant is on its way
    r.grant();
    expect(r.doc.exitPointerLock).toHaveBeenCalledOnce();
    await r.settle();
    expect(hold.active()).toBe(false);
    expect(r.count("pointerlockchange")).toBe(0);
  });

  it("carries on with a visible cursor when the lock is refused", () => {
    const r = rig({ promise: true });
    const onLost = vi.fn();
    const hold = holdPointer(r.el, onLost);
    r.refuse();
    expect(hold.active()).toBe(false);
    expect(onLost).not.toHaveBeenCalled();
    hold.release();
    expect(r.doc.exitPointerLock).not.toHaveBeenCalled();
    expect(r.count("pointerlockchange")).toBe(0);
  });

  it("reports losing the lock mid-drag exactly once", () => {
    const r = rig();
    const onLost = vi.fn();
    holdPointer(r.el, onLost);
    r.grant();
    r.lose();
    expect(onLost).toHaveBeenCalledOnce();
    r.lose();
    expect(onLost).toHaveBeenCalledOnce();
  });

  it("works without the API at all (and listens for nothing it needs)", () => {
    const r = rig({ supported: false });
    const hold = holdPointer(r.el, vi.fn());
    expect(hold.active()).toBe(false);
    hold.release();
    expect(r.count("pointerlockchange")).toBe(0);
  });

  it("survives a request that throws", () => {
    const r = rig({ throws: true });
    const hold = holdPointer(r.el, vi.fn());
    hold.release();
    expect(r.count("pointerlockchange")).toBe(0);
  });

  it("can be released twice", () => {
    const r = rig();
    const hold = holdPointer(r.el, vi.fn());
    r.grant();
    hold.release();
    expect(() => hold.release()).not.toThrow();
  });
});

