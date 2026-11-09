/** Chapter 90 I-09 to I-11: the mock backend (chapter 30 §9). */
import { afterEach, describe, expect, it, vi } from "vitest";
import type { AppState, Levels, MeterFrame } from "./types";
import { createMockBackend, type MockBackend } from "./mock";

let mock: MockBackend | null = null;

afterEach(() => {
  mock?.stop();
  mock = null;
  vi.useRealTimers();
});

describe("I-09 the mock's initial state", () => {
  it("has a representative mixer", async () => {
    mock = createMockBackend();
    const s = await mock.getState();
    expect(s.strips.some((x) => x.kind === "hardware")).toBe(true);
    expect(s.strips.some((x) => x.kind === "virtual")).toBe(true);
    expect(s.buses.some((b) => b.id.startsWith("A"))).toBe(true);
    expect(s.buses.some((b) => b.id.startsWith("B"))).toBe(true);
    expect(s.devices.some((d) => d.mediaClass === "Audio/Source")).toBe(true);
    expect(s.devices.some((d) => d.mediaClass === "Audio/Sink")).toBe(true);
    expect((s.profiles ?? []).length).toBeGreaterThanOrEqual(2);
    expect((s.streams ?? []).length).toBeGreaterThan(0);
    expect((s.apps ?? []).length).toBeGreaterThan(0);
  });

  it("never reports a start retry", async () => {
    vi.useFakeTimers();
    mock = createMockBackend();
    expect(await mock.getStartRetry()).toBe(0);
    const notices: unknown[] = [];
    await mock.onStartRetry((n) => notices.push(n));
    await vi.advanceTimersByTimeAsync(5000);
    expect(notices).toEqual([]);
  });

  it("sends no snapshot for mute, solo or route", async () => {
    vi.useFakeTimers();
    mock = createMockBackend();
    const s = await mock.getState();
    const snapshots: AppState[] = [];
    await mock.onState((x) => snapshots.push(x));
    const id = s.strips[0]!.id;
    await mock.setMute({ strip: id }, true);
    await mock.setSolo(id, true);
    await mock.setRoute(id, s.buses[0]!.id, true);
    await vi.advanceTimersByTimeAsync(1000);
    expect(snapshots).toEqual([]);
  });
});

describe("I-10 the mock's meters", () => {
  /** Strips 1 and 2 pinned at −20 dBFS with no drift, gain 0, routed to A1 only;
   *  nothing else routed to A1. */
  async function setup() {
    vi.useFakeTimers();
    mock = createMockBackend({ drift: false, sourceLevels: { 1: -20, 2: -20 } });
    const s = await mock.getState();
    for (const strip of s.strips) {
      const want = strip.id === 1 || strip.id === 2;
      for (const bus of s.buses) await mock.setRoute(strip.id, bus.id, want && bus.id === "A1");
    }
    await mock.setGain({ strip: 1 }, 0);
    await mock.setGain({ strip: 2 }, 0);
    await mock.setGain({ bus: "A1" }, 0);
    let last: MeterFrame | null = null;
    await mock.onMeters((f) => (last = f));
    const busIndex = s.buses.findIndex((b) => b.id === "A1");
    const stripIndex = (id: number) => s.strips.findIndex((x) => x.id === id);
    const settleFrame = async (): Promise<MeterFrame> => {
      await vi.advanceTimersByTimeAsync(2000);
      expect(last).not.toBeNull();
      return last!;
    };
    return { m: mock, busIndex, stripIndex, settleFrame };
  }

  const near = (a: number, b: number, what: string) => expect(Math.abs(a - b), `${what}: ${a} vs ${b}`).toBeLessThanOrEqual(0.05);
  const silent = (e: Levels, what: string) => {
    expect(e[0]!, what).toBeLessThanOrEqual(-88.2);
    expect(e[1]!, what).toBeLessThanOrEqual(-88.2);
    expect(e[2]!, what).toBeLessThanOrEqual(-90);
    expect(e[3]!, what).toBeLessThanOrEqual(-90);
  };

  it("lays out strip and bus entries", async () => {
    const { busIndex, stripIndex, settleFrame } = await setup();
    const f = await settleFrame();
    for (const id of [1, 2]) {
      const e = f.strips[stripIndex(id)]!;
      expect(e[0]!).toBeGreaterThanOrEqual(-19.4 - 0.05);
      expect(e[0]!).toBeLessThanOrEqual(-18.2 + 0.05);
      expect(e[1]!).toBeGreaterThanOrEqual(-20.6 - 0.05);
      expect(e[1]!).toBeLessThanOrEqual(-19.4 + 0.05);
      near(e[2]!, -22.5, `strip ${id} RMS L`);
      near(e[3]!, -22.8, `strip ${id} RMS R`);
    }
    const p = -16.99;
    const a1 = f.buses[busIndex]!;
    near(a1[0]!, p + 0.4, "A1 peak L");
    near(a1[1]!, p - 0.4, "A1 peak R");
    near(a1[2]!, p - 2.5, "A1 RMS L");
    near(a1[3]!, p - 2.7, "A1 RMS R");
  });

  it("follows mute", async () => {
    const { m, busIndex, settleFrame } = await setup();
    await m.setMute({ strip: 1 }, true);
    near((await settleFrame()).buses[busIndex]![0]!, -20 + 0.4, "A1 with strip 1 muted");
  });

  it("follows solo", async () => {
    const { m, stripIndex, settleFrame } = await setup();
    await m.setSolo(2, true);
    silent((await settleFrame()).strips[stripIndex(1)]!, "strip 1 while 2 is soloed");
  });

  it("silences an offline strip and a strip at −∞", async () => {
    const { m, stripIndex, settleFrame } = await setup();
    await m.setStripDevice(1, null);
    silent((await settleFrame()).strips[stripIndex(1)]!, "strip 1 offline");
    await m.setGain({ strip: 2 }, -Infinity);
    silent((await settleFrame()).strips[stripIndex(2)]!, "strip 2 at −∞");
  });

  it("silences a muted bus and a bus with nothing routed", async () => {
    const { m, busIndex, settleFrame } = await setup();
    await m.setMute({ bus: "A1" }, true);
    expect((await settleFrame()).buses[busIndex]![0]!).toBeLessThanOrEqual(-89.5);
    await m.setMute({ bus: "A1" }, false);
    await m.setRoute(1, "A1", false);
    await m.setRoute(2, "A1", false);
    expect((await settleFrame()).buses[busIndex]![0]!).toBeLessThanOrEqual(-89.5);
  });
});

describe("I-11 the mock's profile names", () => {
  it("refuses a taken name in another case and numbers a blank new profile", async () => {
    mock = createMockBackend();
    const s = await mock.getState();
    const existing = (s.profiles ?? []).find((n) => n !== s.profileName) ?? s.profileName;
    await expect(mock.saveProfileAs(existing.toUpperCase())).rejects.toBeDefined();
    expect((s.profiles ?? []).map((n) => n.toLowerCase())).toContain("default");
    await mock.newProfile("", false);
    const after = await mock.getState();
    expect(after.profiles).toContain("Default 2");
    expect(after.profileName).toBe("Default 2");
  });
});
