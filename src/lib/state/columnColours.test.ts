// @vitest-environment jsdom
/** Chapter 90 I-08: renaming a column carries its colours (chapter 30 §4.3,
 *  §5.6), through the carried-over prefs store. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Look } from "../types";
import { appState, clone } from "../../test/fixtures";
import { fakeBackend, manualFrames } from "../../test/fakeBackend";
import { MixerStore } from "./mixer.svelte";
import { prefs } from "./prefs.svelte";

const look = (): Look => ({
  knobColor: "#112233",
  knobPointer: null,
  buttonA: null,
  buttonB: null,
  buttonMute: null,
  buttonSolo: null,
  ledColors: [],
});

beforeEach(() => {
  // The prefs store saves after a delay; keep that timer from firing.
  vi.useFakeTimers();
  prefs.theme = { ...prefs.theme, columns: { "in:Mic": look() } };
});

afterEach(() => {
  vi.useRealTimers();
});

describe("I-08 column colours follow a rename", () => {
  it("moves them when no other column has the old name", () => {
    const state = appState();
    const store = new MixerStore(fakeBackend(state).backend, manualFrames().request);
    store.applySnapshot(clone(state));
    store.setLabel({ strip: 1 }, "Vox");
    expect(prefs.theme.columns["in:Vox"]).toEqual(look());
    expect(prefs.theme.columns["in:Mic"]).toBeUndefined();
  });

  it("copies them when another input is still called Mic", () => {
    const state = appState();
    state.strips[2]!.label = "Mic";
    const store = new MixerStore(fakeBackend(state).backend, manualFrames().request);
    store.applySnapshot(clone(state));
    store.setLabel({ strip: 1 }, "Vox");
    expect(prefs.theme.columns["in:Vox"]).toEqual(look());
    expect(prefs.theme.columns["in:Mic"]).toEqual(look());
  });
});
