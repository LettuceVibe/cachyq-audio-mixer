/** Shared records for the interface tests (chapter 90 groups D, I, P).
 *  Not a test file itself: vitest only collects `*.test.ts`. */
import type {
  AppState,
  BusId,
  BusState,
  CompParams,
  EqBand,
  EqParams,
  GateParams,
  StripState,
} from "../lib/types";

/** The engine's eight default bands: four panel bands, then the voice-colour
 *  pad's four (chapter 30 §2.4). */
export function defaultBands(): EqBand[] {
  return [
    { kind: "low_shelf", freqHz: 100, gainDb: 0, q: 0.7 },
    { kind: "peak", freqHz: 400, gainDb: 0, q: 1 },
    { kind: "peak", freqHz: 2500, gainDb: 0, q: 1 },
    { kind: "high_shelf", freqHz: 8000, gainDb: 0, q: 0.7 },
    { kind: "low_shelf", freqHz: 300, gainDb: 0, q: 0.7 },
    { kind: "peak", freqHz: 400, gainDb: 0, q: 0.8 },
    { kind: "peak", freqHz: 3000, gainDb: 0, q: 0.8 },
    { kind: "high_shelf", freqHz: 3500, gainDb: 0, q: 0.7 },
  ];
}

export function bell(freqHz: number, gainDb = 0, q = 1): EqBand {
  return { kind: "peak", freqHz, gainDb, q };
}

export function eqOff(bands: EqBand[] = defaultBands()): EqParams {
  return { enabled: false, bands };
}

export function defaultGate(): GateParams {
  return { enabled: false, thresholdDb: -40, attackMs: 20, releaseMs: 100, holdMs: 50 };
}

export function defaultComp(): CompParams {
  return { enabled: false, thresholdDb: -18, ratio: 4, attackMs: 20, releaseMs: 100, makeupDb: 0 };
}

export function strip(id: number, label: string, patch: Partial<StripState> = {}): StripState {
  return {
    id,
    kind: "virtual",
    label,
    hwKey: null,
    online: true,
    gainDb: 0,
    mute: false,
    solo: false,
    routes: { A1: true },
    gate: defaultGate(),
    comp: defaultComp(),
    eq: eqOff(),
    mini: false,
    appGains: {},
    ...patch,
  };
}

export function bus(id: BusId, label: string, patch: Partial<BusState> = {}): BusState {
  return {
    id,
    label,
    targetHwKey: null,
    waitsForDefault: false,
    online: true,
    gainDb: 0,
    mute: false,
    limiter: { enabled: true, thresholdDb: -1, releaseMs: 20 },
    ...patch,
  };
}

/** A small mixer: hardware Mic (1), virtual Music (2, a mini strip with a
 *  per-app gain), virtual Chat (3); buses A1, A2, B1. */
export function appState(patch: Partial<AppState> = {}): AppState {
  return {
    strips: [
      strip(1, "Mic", { kind: "hardware", hwKey: "alsa_input.usb", routes: { B1: true } }),
      strip(2, "Music", { mini: true, appGains: { brave: -6 } }),
      strip(3, "Chat"),
    ],
    buses: [bus("A1", "Speakers", { targetHwKey: "alsa_output.hdmi" }), bus("A2", "Phones"), bus("B1", "Stream")],
    devices: [
      { nodeName: "alsa_input.usb", description: "USB In", mediaClass: "Audio/Source", serial: 10, channels: 2 },
      { nodeName: "alsa_output.hdmi", description: "HDMI", mediaClass: "Audio/Sink", serial: 11, channels: 2 },
    ],
    streams: [{ id: 77, kind: "playback", app: "brave", title: "Video", target: "cachyq.strip.2" }],
    apps: [
      {
        id: "brave",
        label: "Brave",
        playing: true,
        recording: false,
        playbackTarget: "cachyq.strip.2",
        recordTarget: null,
      },
    ],
    profileName: "Gaming",
    profiles: ["Gaming", "Podcast"],
    takeDefaultOutput: false,
    miniMode: false,
    order: { groups: [], strips: [], buses: [], foldedStrips: [], foldedBuses: [] },
    ...patch,
  };
}

/** A deep copy, so tests can change a snapshot without touching the store's. */
export const clone = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
