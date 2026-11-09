/** Chapter 90 I-01 to I-06, I-12 and the store half of W-08: the interface's
 *  mixer state against a recording backend (chapter 30 §4.3–§4.4). */
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Backend } from "../backend";
import type { AppState, Target } from "../types";
import { appState, clone, defaultComp, defaultGate, defaultBands } from "../../test/fixtures";
import { fakeBackend, manualFrames, type FakeBackend } from "../../test/fakeBackend";
import { MixerStore } from "./mixer.svelte";

const settle = async () => {
  for (let i = 0; i < 20; i++) await Promise.resolve();
};

/** A store holding the fixture snapshot, with hand-driven frames. */
function loaded(state: AppState = appState()) {
  const fb = fakeBackend(state);
  const frames = manualFrames();
  const store = new MixerStore(fb.backend, frames.request);
  store.applySnapshot(clone(state));
  return { fb, frames, store };
}

afterEach(() => {
  vi.useRealTimers();
});

describe("I-01 optimistic controls", () => {
  type Case = {
    name: string;
    op: keyof Backend;
    act: (s: MixerStore) => void;
    check: (s: MixerStore) => void;
  };
  const gate = { ...defaultGate(), enabled: true, thresholdDb: -30 };
  const comp = { ...defaultComp(), enabled: true, ratio: 6 };
  const eq = { enabled: true, bands: defaultBands().map((b, i) => (i === 1 ? { ...b, gainDb: 4 } : b)) };
  const lim = { enabled: false, thresholdDb: -3, releaseMs: 20 };
  const cases: Case[] = [
    { name: "strip mute", op: "setMute", act: (s) => s.setMute({ strip: 1 }, true), check: (s) => expect(s.strip(1)!.mute).toBe(true) },
    { name: "bus mute", op: "setMute", act: (s) => s.setMute({ bus: "A1" }, true), check: (s) => expect(s.bus("A1")!.mute).toBe(true) },
    { name: "solo", op: "setSolo", act: (s) => s.setSolo(3, true), check: (s) => expect(s.strip(3)!.solo).toBe(true) },
    { name: "route", op: "setRoute", act: (s) => s.setRoute(1, "A2", true), check: (s) => expect(s.strip(1)!.routes.A2).toBe(true) },
    { name: "gate", op: "setGate", act: (s) => s.setGate(1, gate), check: (s) => expect(s.strip(1)!.gate).toEqual(gate) },
    { name: "compressor", op: "setComp", act: (s) => s.setComp(1, comp), check: (s) => expect(s.strip(1)!.comp).toEqual(comp) },
    { name: "EQ", op: "setEq", act: (s) => s.setEq(1, eq), check: (s) => expect(s.strip(1)!.eq).toEqual(eq) },
    { name: "limiter", op: "setLimiter", act: (s) => s.setLimiter("A1", lim), check: (s) => expect(s.bus("A1")!.limiter).toEqual(lim) },
    {
      name: "strip device",
      op: "setStripDevice",
      act: (s) => s.setStripDevice(1, null),
      check: (s) => expect(s.strip(1)!.hwKey).toBeNull(),
    },
    {
      name: "bus target",
      op: "setBusTarget",
      act: (s) => s.setBusTarget("A2", "alsa_output.hdmi"),
      check: (s) => expect(s.bus("A2")!.targetHwKey).toBe("alsa_output.hdmi"),
    },
    {
      name: "default output",
      op: "setDefaultOutput",
      act: (s) => s.setDefaultOutput(true),
      check: (s) => expect(s.takeDefaultOutput).toBe(true),
    },
    { name: "label", op: "setLabel", act: (s) => s.setLabel({ strip: 3 }, "Voice"), check: (s) => expect(s.strip(3)!.label).toBe("Voice") },
    {
      name: "stream move",
      op: "moveStream",
      act: (s) => s.moveStream(77, "cachyq.strip.3"),
      check: (s) => expect(s.streams.find((x) => x.id === 77)!.target).toBe("cachyq.strip.3"),
    },
    {
      name: "stream release",
      op: "releaseStream",
      act: (s) => s.releaseStream(77),
      check: (s) => expect(s.streams.find((x) => x.id === 77)!.target).toBeNull(),
    },
    {
      name: "app assignment",
      op: "assignApp",
      act: (s) => s.assignApp("brave", "playback", "cachyq.strip.3"),
      check: (s) => expect(s.apps.find((a) => a.id === "brave")!.playbackTarget).toBe("cachyq.strip.3"),
    },
    {
      name: "rack order",
      op: "setRackOrder",
      act: (s) => s.moveColumn("virtual", 0, 1),
      check: (s) => expect(s.view.virtual).toEqual([3, 2]),
    },
    {
      name: "minimise",
      op: "setRackOrder",
      act: (s) => s.setFolded({ strip: 3 }, true),
      check: (s) => expect(s.isFolded({ strip: 3 })).toBe(true),
    },
  ];

  it.each(cases)("$name changes local state before the call resolves, and sends once", async ({ op, act, check }) => {
    const { fb, store } = loaded();
    let resolve!: () => void;
    fb.override(op, (() => new Promise<void>((r) => (resolve = r))) as never);
    act(store);
    check(store);
    await settle();
    expect(fb.callsOf(op)).toHaveLength(1);
    resolve?.();
  });

  it("gain changes at once and is sent once", async () => {
    const { fb, frames, store } = loaded();
    store.setGain({ strip: 2 }, -9);
    expect(store.strip(2)!.gainDb).toBe(-9);
    frames.flush();
    store.endGainDrag({ strip: 2 });
    await settle();
    expect(fb.callsOf("setGain").at(-1)).toEqual([{ strip: 2 }, -9]);
  });

  it("per-app gain changes at once", () => {
    const { store } = loaded();
    store.setAppGain(2, "brave", -2);
    expect(store.strip(2)!.appGains.brave).toBe(-2);
  });
});

describe("I-02 throttled fader drags", () => {
  it("sends one set-gain per frame with the latest value, and the final value at drag end", async () => {
    const { fb, frames, store } = loaded();
    const target: Target = { strip: 2 };
    for (let i = 0; i < 10; i++) store.setGain(target, -1 - i * 0.5);
    frames.flush();
    await settle();
    expect(fb.callsOf("setGain")).toEqual([[target, -5.5]]);

    store.endGainDrag(target);
    await settle();
    expect(fb.callsOf("setGain")).toEqual([
      [target, -5.5],
      [target, -5.5],
    ]);
  });

  it("does the same for per-app faders", async () => {
    const { fb, frames, store } = loaded();
    for (let i = 0; i < 10; i++) store.setAppGain(2, "brave", -i);
    frames.flush();
    await settle();
    expect(fb.callsOf("setAppGain")).toEqual([[2, "brave", -9]]);
    store.endAppGainDrag(2, "brave");
    await settle();
    expect(fb.callsOf("setAppGain")).toEqual([
      [2, "brave", -9],
      [2, "brave", -9],
    ]);
  });
});

describe("W-08 silence on the wire (store half)", () => {
  it("sends a finite gain at or below −71 dB for −∞", async () => {
    const { fb, frames, store } = loaded();
    store.setGain({ strip: 2 }, -Infinity);
    frames.flush();
    store.endGainDrag({ strip: 2 });
    store.setAppGain(2, "brave", -Infinity);
    frames.flush();
    store.endAppGainDrag(2, "brave");
    await settle();
    const sent = [...fb.callsOf("setGain").map((a) => a[1]), ...fb.callsOf("setAppGain").map((a) => a[2])] as number[];
    expect(sent.length).toBeGreaterThanOrEqual(2);
    for (const db of sent) {
      expect(Number.isFinite(db)).toBe(true);
      expect(db).toBeLessThanOrEqual(-71);
    }
  });
});

describe("I-03 the drag guard", () => {
  it("keeps dragged gains through a snapshot until the drags end", () => {
    const { store } = loaded();
    store.setGain({ strip: 2 }, -7.3);
    store.setAppGain(2, "brave", -4);

    const snap = appState();
    snap.strips[1]!.gainDb = -3;
    snap.strips[1]!.appGains = { brave: -3 };
    snap.strips[1]!.label = "Tunes";
    snap.strips[0]!.gainDb = -10;
    store.applySnapshot(clone(snap));
    expect(store.strip(2)!.gainDb).toBe(-7.3);
    expect(store.strip(2)!.appGains.brave).toBe(-4);
    expect(store.strip(2)!.label).toBe("Tunes");
    expect(store.strip(1)!.gainDb).toBe(-10);

    store.endGainDrag({ strip: 2 });
    store.endAppGainDrag(2, "brave");
    store.applySnapshot(clone(snap));
    expect(store.strip(2)!.gainDb).toBe(-3);
    expect(store.strip(2)!.appGains.brave).toBe(-3);
  });
});

describe("I-04 commands that wait for the snapshot", () => {
  const ops: Array<[string, keyof Backend, (s: MixerStore) => Promise<void>]> = [
    ["add strip", "addStrip", (s) => s.addStrip("virtual")],
    ["remove strip", "removeStrip", (s) => s.removeStrip(3)],
    ["reset strip", "resetStrip", (s) => s.resetStrip(1)],
    ["add bus pair", "addBusPair", (s) => s.addBusPair()],
    ["add bus", "addBus", (s) => s.addBus("B2")],
    ["remove bus", "removeBus", (s) => s.removeBus("A2")],
    ["remove bus pair", "removeBusPair", (s) => s.removeBusPair(1)],
    ["load profile", "loadProfile", (s) => s.loadProfile("Podcast")],
    ["save profile as", "saveProfileAs", (s) => s.saveProfileAs("Studio")],
    ["new profile", "newProfile", (s) => s.newProfile("Studio", false)],
    ["delete profile", "deleteProfile", (s) => s.deleteProfile("Podcast")],
    ["rename profile", "renameProfile", (s) => s.renameProfile("Gaming", "Studio")],
  ];

  it.each(ops)("%s leaves local state alone", async (_name, op, act) => {
    const { fb, store } = loaded();
    const before = clone({ strips: store.strips, buses: store.buses, profileName: store.profileName, profiles: store.profiles });
    await act(store).catch(() => {});
    expect(fb.callsOf(op)).toHaveLength(1);
    expect(clone({ strips: store.strips, buses: store.buses, profileName: store.profileName, profiles: store.profiles })).toEqual(before);
  });

  it("a refused rename leaves the menu as it was", async () => {
    const { fb, store } = loaded();
    fb.override("renameProfile", () => Promise.reject(new Error("name taken")));
    await store.renameProfile("Gaming", "podcast").catch(() => {});
    expect(store.profileName).toBe("Gaming");
    expect([...store.profiles]).toEqual(["Gaming", "Podcast"]);
  });
});

describe("I-05 order on arrival", () => {
  it("fills absent folded lists", () => {
    const { store } = loaded(appState({ order: { groups: ["virtual"], strips: [3, 2], buses: ["A2"] } }));
    expect(store.order.foldedStrips).toEqual([]);
    expect(store.order.foldedBuses).toEqual([]);
    expect(store.order.strips).toEqual([3, 2]);
  });

  it("fills an absent order", () => {
    const snap = appState();
    delete snap.order;
    const { store } = loaded(snap);
    expect(store.order).toEqual({ groups: [], strips: [], buses: [], foldedStrips: [], foldedBuses: [] });
  });
});

describe("I-06 start-up when get-state fails twice", () => {
  function failing(retry = 0): { fb: FakeBackend; store: MixerStore } {
    const fb = fakeBackend(appState());
    fb.override("getState", () => Promise.reject(new Error("no snapshot within 5 s")));
    fb.override("getStartRetry", () => Promise.resolve(retry));
    return { fb, store: new MixerStore(fb.backend, manualFrames().request) };
  }

  it("still subscribes and shows the rack on the first snapshot", async () => {
    vi.useFakeTimers();
    const { fb, store } = failing();
    void store.start().catch(() => {});
    await vi.advanceTimersByTimeAsync(1500);
    expect(fb.callsOf("getState")).toHaveLength(2);
    expect(store.connected).toBe(false);
    expect(fb.listeners().state).toBeGreaterThan(0);

    fb.emitState(appState());
    expect(store.connected).toBe(true);
    expect(store.strips.map((s) => s.id)).toEqual([1, 2, 3]);
  });

  it("shows the retry count read at start", async () => {
    vi.useFakeTimers();
    const { store } = failing(2);
    void store.start().catch(() => {});
    await vi.advanceTimersByTimeAsync(1500);
    expect(store.startRetry).toEqual({ retry: 2, of: 4 });
  });

  it("shows a retry notice that arrives while waiting", async () => {
    vi.useFakeTimers();
    const { fb, store } = failing();
    void store.start().catch(() => {});
    await vi.advanceTimersByTimeAsync(1500);
    expect(store.startRetry).toBeNull();
    fb.emitStartRetry({ retry: 2, of: 4 });
    expect(store.startRetry).toEqual({ retry: 2, of: 4 });
  });
});

describe("I-12 reconnect notice", () => {
  it("drops the rack on the notice and brings it back on the snapshot", async () => {
    const fb = fakeBackend(appState());
    const store = new MixerStore(fb.backend, manualFrames().request);
    await store.start();
    expect(store.connected).toBe(true);

    fb.emitReconnect();
    expect(store.connected).toBe(false);
    expect(store.reconnecting).toBe(true);
    expect(store.startRetry).toBeNull();

    fb.emitState(appState());
    expect(store.connected).toBe(true);
    expect(store.reconnecting).toBe(false);
  });

  it("shows the reconnect line for a page loaded mid-reconnect", async () => {
    const fb = fakeBackend(appState());
    fb.override("getReconnecting", () => Promise.resolve(true));
    fb.override("getState", () => new Promise(() => {}));
    const store = new MixerStore(fb.backend, manualFrames().request);
    void store.start().catch(() => {});
    await settle();
    expect(store.connected).toBe(false);
    expect(store.reconnecting).toBe(true);
  });
});
