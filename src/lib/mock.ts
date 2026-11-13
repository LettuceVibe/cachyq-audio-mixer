/** The simulated backend (chapter 30 §9): a plausible mixer with live meters,
 *  for the browser preview and for tests. It offers the same operations as
 *  the desktop shell. Exact names and numbers are free; what matters is that
 *  the meters answer gain, mute, solo, online state and routing, and that
 *  profile commands refuse what the engine refuses. */
import type { Backend, Unlisten } from "./backend";
import type {
  AppState,
  AvailableApp,
  BusId,
  BusState,
  Device,
  Levels,
  MeterFrame,
  ProgramStream,
  RackOrder,
  StartRetry,
  StripKind,
  StripState,
  Target,
  UiPrefs,
} from "./types";
import { APP, NODE_PREFIX } from "./product";
import { byBusOrder, canRemoveBus, canRemovePair, kindOf, nextPair, pairOf } from "./utils/buses";
import { defaultEqBands } from "./utils/eq";
import { normalizeOrder } from "./utils/order";
import { powerSum } from "./utils/power";
import { stockTheme } from "./utils/looks";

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

const FRAME_MS = 33;
const FLOOR = -90;
/** Gains at or below this are silence (chapter 20 §8). */
const SILENT_DB = -71;
/** Rise and fall time constants of the simulated sources, in s. */
const RISE_S = 1 / 30;
const FALL_S = 1 / 9;
const PREFS_KEY = `${APP}.mock.uiPrefs`;

type SourceKind = "speech" | "music" | "steady";
interface Source {
  kind: SourceKind;
  base: number;
  /** Smoothed level, dBFS. */
  level: number;
  /** Speech: talking now, and when the current phase ends (s). */
  talking: boolean;
  phaseEnd: number;
  drift: number;
}

interface ProfileSnapshot {
  strips: StripState[];
  buses: BusState[];
  miniMode: boolean;
  order: RackOrder;
  /** Where each app goes in this profile. */
  placements: Record<string, { playbackTarget: string | null; recordTarget: string | null }>;
}

const copy = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
const stripNode = (id: number) => `${NODE_PREFIX}strip.${id}`;
const busNode = (id: BusId) => `${NODE_PREFIX}bus.${id.toLowerCase()}`;

function newStrip(id: number, kind: StripKind, label: string, patch: Partial<StripState> = {}): StripState {
  return {
    id,
    kind,
    label,
    hwKey: null,
    online: true,
    gainDb: 0,
    mute: false,
    solo: false,
    routes: {},
    gate: { enabled: false, thresholdDb: -40, attackMs: 20, releaseMs: 100, holdMs: 50 },
    comp: { enabled: false, thresholdDb: -18, ratio: 4, attackMs: 20, releaseMs: 100, makeupDb: 0 },
    eq: { enabled: false, bands: defaultEqBands() },
    mini: false,
    appGains: {},
    ...patch,
  };
}

function newBus(id: BusId, label: string, patch: Partial<BusState> = {}): BusState {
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

const DEVICES: Device[] = [
  { nodeName: "alsa_input.usb-Audio_Interface-00.analog-stereo", description: "USB Audio Interface", mediaClass: "Audio/Source", serial: 41, channels: 2 },
  { nodeName: "alsa_input.pci-0000_00_1f.3.analog-stereo", description: "Built-in Audio Analog Stereo", mediaClass: "Audio/Source", serial: 42, channels: 2 },
  { nodeName: "alsa_input.usb-Webcam-02.mono-fallback", description: "Webcam Microphone", mediaClass: "Audio/Source", serial: 43, channels: 2 },
  { nodeName: "alsa_output.pci-0000_01_00.1.hdmi-stereo", description: "HDMI Display Audio", mediaClass: "Audio/Sink", serial: 51, channels: 2 },
  { nodeName: "alsa_output.usb-Audio_Interface-00.analog-stereo", description: "USB Audio Interface", mediaClass: "Audio/Sink", serial: 52, channels: 2 },
];
const firstSource = DEVICES[0]!.nodeName;
const lineSource = DEVICES[1]!.nodeName;
const hdmiSink = DEVICES[3]!.nodeName;
const usbSink = DEVICES[4]!.nodeName;

/** The full layout of the initial state (chapter 30 §9.1). */
function fullLayout(): { strips: StripState[]; buses: BusState[] } {
  return {
    strips: [
      newStrip(1, "hardware", "Mic", { hwKey: firstSource, gainDb: -4, routes: { A2: true, B1: true } }),
      newStrip(2, "hardware", "Line In", { hwKey: lineSource, gainDb: -12, routes: { A1: true } }),
      newStrip(3, "virtual", "System", { routes: { A1: true, A2: true } }),
      newStrip(4, "virtual", "Music", { gainDb: -3.2, routes: { A1: true, A2: true, B1: true } }),
      newStrip(5, "virtual", "Chat", { gainDb: -6, routes: { A2: true, B1: true } }),
    ],
    buses: [
      newBus("A1", "Speakers", { targetHwKey: hdmiSink }),
      newBus("A2", "Headphones", { targetHwKey: usbSink, gainDb: -2.5 }),
      newBus("B1", "Stream Mic"),
      newBus("B2", "Aux", { gainDb: -6 }),
    ],
  };
}

/** The two-strip Mini layout: a microphone to B1, a mini strip to A1. */
function miniLayout(): { strips: StripState[]; buses: BusState[] } {
  return {
    strips: [
      newStrip(1, "hardware", "Mic", { hwKey: firstSource, routes: { B1: true } }),
      newStrip(2, "virtual", "Mini", { mini: true, routes: { A1: true } }),
    ],
    buses: [newBus("A1", "Output 1", { targetHwKey: hdmiSink }), newBus("B1", "Mic 1")],
  };
}

const SOURCES: Record<number, [SourceKind, number]> = {
  1: ["speech", -24],
  2: ["steady", -36],
  3: ["steady", -30],
  4: ["music", -11],
  5: ["speech", -22],
};

/** Simulated program sources (for per-app meters), by app id. */
const APP_SOURCES: Record<string, [SourceKind, number]> = {
  browser: ["steady", -18],
  player: ["music", -12],
  chat: ["speech", -20],
};

function initialApps(): AvailableApp[] {
  const app = (id: string, label: string, patch: Partial<AvailableApp>): AvailableApp => ({
    id,
    label,
    playing: false,
    recording: false,
    playbackTarget: null,
    recordTarget: null,
    ...patch,
  });
  return [
    app("browser", "Browser", { playing: true, playbackTarget: stripNode(3) }),
    app("player", "Music Player", { playing: true, playbackTarget: stripNode(4) }),
    app("chat", "Voice Chat", { playing: true, recording: true, playbackTarget: stripNode(5), recordTarget: busNode("B1") }),
    app("studio", "Broadcaster", { recording: true, recordTarget: DEVICES[0]!.nodeName }),
    app("editor", "Audio Editor", {}),
    app("game", "Game", { playbackTarget: stripNode(3) }),
  ];
}

function initialStreams(): ProgramStream[] {
  return [
    { id: 101, kind: "playback", app: "Browser", title: "Video", target: stripNode(3) },
    { id: 102, kind: "playback", app: "Music Player", title: "Track 4", target: stripNode(4) },
    { id: 103, kind: "playback", app: "Voice Chat", title: "Call", target: stripNode(5) },
    { id: 104, kind: "record", app: "Voice Chat", title: "Microphone", target: busNode("B1") },
    { id: 105, kind: "record", app: "Broadcaster", title: "Capture", target: DEVICES[0]!.nodeName },
  ];
}

/** The next free default profile name (chapter 30 §5.7). */
function defaultName(taken: string[]): string {
  const lower = new Set(taken.map((n) => n.toLowerCase()));
  if (!lower.has("default")) return "Default";
  for (let n = 2; ; n++) if (!lower.has(`default ${n}`)) return `Default ${n}`;
}

function stockPrefs(): UiPrefs {
  return { theme: stockTheme(), eqPresets: [] };
}

function storage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

export function createMockBackend(options: MockOptions = {}): MockBackend {
  const random = options.random ?? Math.random;
  const drift = options.drift ?? true;
  const pinned = options.sourceLevels ?? {};

  const layout = fullLayout();
  let strips = layout.strips;
  let buses = layout.buses;
  let miniMode = false;
  let order: RackOrder = normalizeOrder(undefined);
  let takeDefaultOutput = false;
  let profileName = "Default";
  let apps = initialApps();
  let streams = initialStreams();
  let autostart = false;
  let memoryPrefs: UiPrefs | null = null;
  const profiles = new Map<string, ProfileSnapshot>();

  const sources = new Map<string, Source>();
  let clock = 0;

  const listeners = {
    state: new Set<(s: AppState) => void>(),
    meters: new Set<(f: MeterFrame) => void>(),
    startRetry: new Set<(n: StartRetry) => void>(),
    reconnect: new Set<() => void>(),
  };
  let timer: ReturnType<typeof setInterval> | null = null;
  let seq = 0;

  // ---- state -------------------------------------------------------------------

  const placements = (): ProfileSnapshot["placements"] =>
    Object.fromEntries(apps.map((a) => [a.id, { playbackTarget: a.playbackTarget, recordTarget: a.recordTarget }]));

  const snapshotOf = (): ProfileSnapshot => copy({ strips, buses, miniMode, order, placements: placements() });

  const profileNames = (): string[] =>
    [...new Set([...profiles.keys(), profileName])].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));

  const state = (): AppState =>
    copy({
      strips,
      buses,
      devices: DEVICES,
      streams,
      apps,
      profileName,
      profiles: profileNames(),
      takeDefaultOutput,
      miniMode,
      order,
    });

  const emit = () => {
    const s = state();
    for (const cb of listeners.state) cb(copy(s));
  };

  const findStrip = (id: number) => strips.find((s) => s.id === id);
  const findBus = (id: BusId) => buses.find((b) => b.id === id);
  const target = (t: Target) => ("strip" in t ? findStrip(t.strip) : findBus(t.bus));
  const deviceExists = (key: string | null) => key !== null && DEVICES.some((d) => d.nodeName === key);
  const sinkKeys = () => DEVICES.filter((d) => d.mediaClass === "Audio/Sink").map((d) => d.nodeName);
  const sourceKeys = () => DEVICES.filter((d) => d.mediaClass === "Audio/Source").map((d) => d.nodeName);

  const prune = (o: RackOrder): RackOrder => {
    const ids = new Set(strips.map((s) => s.id));
    const bids = new Set(buses.map((b) => b.id));
    const uniq = <T>(xs: T[], keep: (x: T) => boolean) => xs.filter((x, i) => keep(x) && xs.indexOf(x) === i);
    const n = normalizeOrder(o);
    return {
      groups: uniq(n.groups, () => true),
      strips: uniq(n.strips, (x) => ids.has(x)),
      buses: uniq(n.buses, (x) => bids.has(x)),
      foldedStrips: uniq(n.foldedStrips, (x) => ids.has(x)),
      foldedBuses: uniq(n.foldedBuses, (x) => bids.has(x)),
    };
  };

  /** Apps whose node no longer exists are released, as the session manager
   *  would move them to the default device. */
  const releaseOrphans = () => {
    const nodes = new Set([...strips.filter((s) => s.kind === "virtual").map((s) => stripNode(s.id)), ...buses.map((b) => busNode(b.id)), ...DEVICES.map((d) => d.nodeName)]);
    for (const a of apps) {
      if (a.playbackTarget && !nodes.has(a.playbackTarget)) a.playbackTarget = null;
      if (a.recordTarget && !nodes.has(a.recordTarget)) a.recordTarget = null;
    }
    for (const s of streams) if (s.target && !nodes.has(s.target)) s.target = null;
  };

  const restore = (name: string, snap: ProfileSnapshot) => {
    profileName = name;
    strips = copy(snap.strips).map((s) => ({ ...s, solo: false }));
    buses = copy(snap.buses);
    miniMode = snap.miniMode;
    order = prune(snap.order);
    takeDefaultOutput = false;
    for (const a of apps) {
      const p = snap.placements[a.id];
      a.playbackTarget = p ? p.playbackTarget : null;
      a.recordTarget = p ? p.recordTarget : null;
    }
    for (const s of streams) {
      const a = apps.find((x) => x.label === s.app);
      if (a) s.target = s.kind === "playback" ? a.playbackTarget : a.recordTarget;
    }
    releaseOrphans();
  };

  const taken = (name: string) => profileNames().some((p) => p.toLowerCase() === name.toLowerCase());
  const refuse = (why: string): Promise<never> => {
    emit();
    return Promise.reject(new Error(why));
  };

  // A second profile in the Mini layout, so both layouts can be tried.
  {
    const mini = miniLayout();
    const place = Object.fromEntries(initialApps().map((a) => [a.id, { playbackTarget: null as string | null, recordTarget: null as string | null }]));
    place.browser = { playbackTarget: stripNode(2), recordTarget: null };
    place.player = { playbackTarget: stripNode(2), recordTarget: null };
    profiles.set("Streaming", { strips: mini.strips, buses: mini.buses, miniMode: true, order: normalizeOrder(undefined), placements: place });
  }

  // ---- meters ------------------------------------------------------------------

  const makeSource = (kind: SourceKind, base: number): Source => ({
    kind,
    base,
    level: FLOOR,
    talking: true,
    phaseEnd: 0,
    drift: 0,
  });

  const stripSource = (s: StripState): Source => {
    const key = `s:${s.id}`;
    let src = sources.get(key);
    if (!src) {
      const [kind, base] = SOURCES[s.id] ?? ["speech", -24];
      src = makeSource(kind, base);
      sources.set(key, src);
    }
    return src;
  };

  const appSource = (app: string): Source => {
    const key = `a:${app}`;
    let src = sources.get(key);
    if (!src) {
      const [kind, base] = APP_SOURCES[app] ?? ["speech", -24];
      src = makeSource(kind, base);
      sources.set(key, src);
    }
    return src;
  };

  /** Where a source wants to be now, before smoothing. */
  const raw = (src: Source, pin: number | undefined): number => {
    if (pin !== undefined && !drift) return pin;
    if (!drift) return src.base;
    const t = clock;
    const base = pin ?? src.base;
    src.drift = Math.max(-2, Math.min(2, src.drift + (random() - 0.5) * 0.3));
    switch (src.kind) {
      case "speech": {
        if (t >= src.phaseEnd) {
          src.talking = !src.talking;
          src.phaseEnd = t + (src.talking ? 2.5 + random() * 3 : 1 + random() * 2.5);
        }
        if (!src.talking) return FLOOR;
        const syllable = Math.sin(2 * Math.PI * 4.3 * t) * 4 + Math.sin(2 * Math.PI * 1.1 * t) * 3;
        return base + syllable + src.drift;
      }
      case "music": {
        const beat = (t * 1.9) % 1;
        return base + 7 * Math.exp(-beat * 6) - 2 + src.drift;
      }
      case "steady":
        return base + 2 * Math.sin(2 * Math.PI * 0.15 * t) + src.drift;
    }
  };

  /** Fast rise, slower fall. */
  const smooth = (src: Source, want: number, dt: number): number => {
    const tc = want > src.level ? RISE_S : FALL_S;
    src.level += (want - src.level) * (1 - Math.exp(-dt / tc));
    if (src.level < FLOOR + 0.01) src.level = FLOOR;
    return src.level;
  };

  const audible = (s: StripState, anySolo: boolean) => !s.mute && s.online && (!anySolo || s.solo);
  const silent = (db: number) => !(db > SILENT_DB);

  const jitter = () => random() * 1.2;

  const frame = (dt: number): MeterFrame => {
    clock += dt;
    const anySolo = strips.some((s) => s.solo);
    const levels = new Map<number, number>();
    const stripEntries: Levels[] = strips.map((s) => {
      const level = smooth(stripSource(s), raw(stripSource(s), pinned[s.id]), dt);
      const l = audible(s, anySolo) && !silent(s.gainDb) ? level + s.gainDb : FLOOR;
      if (l <= FLOOR) {
        levels.set(s.id, FLOOR);
        return [FLOOR, FLOOR, FLOOR, FLOOR];
      }
      levels.set(s.id, l);
      return [l + 0.6 + jitter(), l - 0.6 + jitter(), l - 2.5, l - 2.8];
    });
    const busEntries: Levels[] = buses.map((b) => {
      if (b.mute || silent(b.gainDb)) return [FLOOR, FLOOR, FLOOR, FLOOR];
      const p = powerSum(strips.filter((s) => s.routes[b.id]).map((s) => levels.get(s.id) ?? FLOOR));
      if (p <= FLOOR) return [FLOOR, FLOOR, FLOOR, FLOOR];
      const v = p + b.gainDb;
      return [v + 0.4, v - 0.4, v - 2.5, v - 2.7];
    });
    const appEntries: NonNullable<MeterFrame["apps"]> = [];
    for (const s of strips) {
      if (!s.mini || s.kind !== "virtual") continue;
      for (const a of apps) {
        if (a.playbackTarget !== stripNode(s.id)) continue;
        const src = appSource(a.id);
        const level = smooth(src, a.playing ? raw(src, undefined) : FLOOR, dt);
        const gain = s.appGains[a.id] ?? 0;
        // Provisional: chapter 30 §9.2 lays an app entry out like a strip
        // entry without the jitter and does not say whether a silent app
        // (−90) gets four −90s; the formula is applied as written (spec
        // question filed).
        const l = silent(gain) ? FLOOR : level <= FLOOR ? FLOOR : level + gain;
        appEntries.push({ strip: s.id, app: a.id, levels: [l + 0.6, l - 0.6, l - 2.5, l - 2.8] });
      }
    }
    seq = (seq + 1) >>> 0;
    return { seq, strips: stripEntries, buses: busEntries, apps: appEntries };
  };

  const startTimer = () => {
    if (timer !== null) return;
    timer = setInterval(() => {
      if (listeners.meters.size === 0) return;
      const f = frame(FRAME_MS / 1000);
      for (const cb of listeners.meters) cb(f);
    }, FRAME_MS);
  };

  const listen =
    <T>(set: Set<T>, onAdd?: () => void) =>
    async (cb: T): Promise<Unlisten> => {
      set.add(cb);
      onAdd?.();
      return () => {
        set.delete(cb);
      };
    };

  // ---- the backend -----------------------------------------------------------------

  const backend: MockBackend = {
    stop() {
      if (timer !== null) clearInterval(timer);
      timer = null;
    },

    getState: async () => state(),

    // Like the engine: no snapshot for these.
    setGain: async (t, db) => {
      const x = target(t);
      if (x) x.gainDb = db;
    },
    setMute: async (t, on) => {
      const x = target(t);
      if (x) x.mute = on;
    },
    setSolo: async (id, on) => {
      const s = findStrip(id);
      if (s) s.solo = on;
    },
    setRoute: async (id, bus, on) => {
      const s = findStrip(id);
      if (s) s.routes[bus] = on;
    },
    setGate: async (id, gate) => {
      const s = findStrip(id);
      if (s) s.gate = copy(gate);
    },
    setComp: async (id, comp) => {
      const s = findStrip(id);
      if (s) s.comp = copy(comp);
    },
    setEq: async (id, eq) => {
      const s = findStrip(id);
      if (s) s.eq = copy(eq);
    },
    setLimiter: async (id, limiter) => {
      const b = findBus(id);
      if (b) b.limiter = copy(limiter);
    },
    setStripDevice: async (id, device) => {
      const s = findStrip(id);
      if (!s || s.kind !== "hardware") return;
      s.hwKey = device;
      s.online = deviceExists(device);
    },
    setBusTarget: async (id, device) => {
      const b = findBus(id);
      if (!b || kindOf(id) !== "A") return;
      b.targetHwKey = device;
      b.waitsForDefault = false;
      b.online = deviceExists(device);
    },
    setDefaultOutput: async (on) => {
      takeDefaultOutput = on;
    },
    setAppGain: async (id, app, db) => {
      const s = findStrip(id);
      if (s) s.appGains[app] = db;
    },

    // Snapshot after these.
    setLabel: async (t, label) => {
      const x = target(t);
      const text = label.trim();
      if (!x || !text || text === x.label) return;
      x.label = text;
      emit();
    },
    moveStream: async (id, node) => {
      const s = streams.find((x) => x.id === id);
      if (!s) return;
      s.target = node;
      const a = apps.find((x) => x.label === s.app);
      if (a) {
        if (s.kind === "playback") a.playbackTarget = node;
        else a.recordTarget = node;
      }
      emit();
    },
    releaseStream: async (id) => {
      const s = streams.find((x) => x.id === id);
      if (!s) return;
      s.target = null;
      emit();
    },
    assignApp: async (id, kind, node) => {
      const a = apps.find((x) => x.id === id);
      if (!a) return;
      if (kind === "playback") a.playbackTarget = node;
      else a.recordTarget = node;
      for (const s of streams) if (s.app === a.label && s.kind === kind) s.target = node;
      emit();
    },
    addStrip: async (kind, mini = false) => {
      const id = strips.reduce((m, s) => Math.max(m, s.id), 0) + 1;
      if (kind === "hardware") {
        const sources = sourceKeys();
        if (sources.length === 0) return;
        const k = strips.filter((s) => s.kind === "hardware").length + 1;
        const first = !strips.some((s) => s.kind === "hardware");
        strips.push(newStrip(id, "hardware", `Input ${k}`, { hwKey: first ? sources[0]! : null, online: first }));
      } else {
        const lowestA = buses.map((b) => b.id).filter((b) => kindOf(b) === "A").sort(byBusOrder)[0];
        const routes = lowestA ? { [lowestA]: true } : {};
        if (mini) {
          const n = strips.filter((s) => s.kind === "virtual" && s.mini).length;
          strips.push(newStrip(id, "virtual", n === 0 ? "Mini" : `Mini ${n + 1}`, { mini: true, routes }));
        } else {
          const n = strips.filter((s) => s.kind === "virtual" && !s.mini).length;
          strips.push(newStrip(id, "virtual", `Virtual ${n + 1}`, { routes }));
        }
      }
      sources.delete(`s:${id}`);
      emit();
    },
    removeStrip: async (id) => {
      if (!findStrip(id)) return;
      strips = strips.filter((s) => s.id !== id);
      sources.delete(`s:${id}`);
      order = prune(order);
      releaseOrphans();
      emit();
    },
    resetStrip: async (id) => {
      const s = findStrip(id);
      if (!s) return;
      const fresh = newStrip(id, s.kind, s.label);
      Object.assign(s, { gainDb: 0, mute: false, solo: false, gate: fresh.gate, comp: fresh.comp, eq: fresh.eq });
      emit();
    },
    setRackOrder: async (o) => {
      order = prune(o);
      emit();
    },
    addBusPair: async () => {
      const ids = buses.map((b) => b.id);
      const n = nextPair(ids);
      const sink = sinkKeys()[0];
      if (n === null || !sink) return;
      buses.push(newBus(`A${n}` as BusId, `Output ${n}`, { targetHwKey: sink }), newBus(`B${n}` as BusId, `Mic ${n}`));
      emit();
    },
    addBus: async (id) => {
      const n = pairOf(id);
      if (!(n >= 1 && n <= 8) || findBus(id)) return;
      if (kindOf(id) === "A") {
        const sink = sinkKeys()[0];
        if (!sink) return;
        buses.push(newBus(id, `Output ${n}`, { targetHwKey: sink }));
      } else {
        buses.push(newBus(id, `Mic ${n}`));
      }
      emit();
    },
    removeBus: async (id) => {
      if (!canRemoveBus(buses.map((b) => b.id), id)) return;
      buses = buses.filter((b) => b.id !== id);
      for (const s of strips) delete s.routes[id];
      order = prune(order);
      releaseOrphans();
      emit();
    },
    removeBusPair: async (n) => {
      if (!canRemovePair(buses.map((b) => b.id), n)) return;
      buses = buses.filter((b) => pairOf(b.id) !== n);
      for (const s of strips) {
        delete s.routes[`A${n}` as BusId];
        delete s.routes[`B${n}` as BusId];
      }
      order = prune(order);
      releaseOrphans();
      emit();
    },

    // Profiles, kept in memory.
    loadProfile: async (name) => {
      if (name === profileName) return;
      const snap = profiles.get(name);
      if (!snap) {
        emit();
        return;
      }
      profiles.set(profileName, snapshotOf());
      restore(name, snap);
      emit();
    },
    saveProfileAs: async (raw) => {
      const name = raw.trim();
      if (!name) return;
      if (taken(name)) return refuse("name taken");
      profiles.set(profileName, snapshotOf());
      profileName = name;
      profiles.set(name, snapshotOf());
      emit();
    },
    newProfile: async (raw, mini) => {
      let name = raw.trim();
      if (name && taken(name)) return refuse("name taken");
      profiles.set(profileName, snapshotOf());
      if (!name) name = defaultName(profileNames());
      const fresh = mini ? miniLayout() : fullLayout();
      restore(name, { ...fresh, miniMode: mini, order: normalizeOrder(undefined), placements: {} });
      profiles.set(name, snapshotOf());
      emit();
    },
    deleteProfile: async (name) => {
      if (name !== profileName) {
        profiles.delete(name);
        emit();
        return;
      }
      profiles.delete(name);
      const next = profileNames().find((n) => n !== name && profiles.has(n));
      if (next) {
        restore(next, profiles.get(next)!);
      } else {
        const fresh = fullLayout();
        profileName = "";
        restore(defaultName([...profiles.keys()]), { ...fresh, miniMode: false, order: normalizeOrder(undefined), placements: {} });
      }
      emit();
    },
    renameProfile: async (from, rawTo) => {
      const to = rawTo.trim();
      const exists = from === profileName || profiles.has(from);
      const clash = profileNames().some((p) => p !== from && p.toLowerCase() === to.toLowerCase());
      if (!to || !exists || clash) return refuse("rename refused");
      if (from === to) {
        emit();
        return;
      }
      if (from === profileName) {
        profiles.delete(from);
        profileName = to;
        profiles.set(to, snapshotOf());
      } else {
        const snap = profiles.get(from)!;
        profiles.delete(from);
        profiles.set(to, snap);
      }
      emit();
    },
    restartEngine: async () => emit(),
    setMiniMode: async (on) => {
      miniMode = on;
      emit();
    },
    resetMixer: async () => emit(),

    // Preferences: the page's local storage stands in for ui.toml.
    getUiPrefs: async () => {
      const store = storage();
      const text = store?.getItem(PREFS_KEY);
      if (text) {
        try {
          return JSON.parse(text) as UiPrefs;
        } catch {
          // A broken record reads as stock, as the shell does.
        }
      }
      return copy(memoryPrefs ?? stockPrefs());
    },
    setUiPrefs: async (p) => {
      const store = storage();
      try {
        store?.setItem(PREFS_KEY, JSON.stringify(p));
      } catch {
        // Storage refused: keep it for this page only.
      }
      memoryPrefs = copy(p);
      return copy(p);
    },
    getStartRetry: async () => 0,
    getReconnecting: async () => false,
    getAutostart: async () => autostart,
    setAutostart: async (on) => {
      autostart = on;
    },

    onState: listen(listeners.state),
    onMeters: listen(listeners.meters, startTimer),
    onStartRetry: listen(listeners.startRetry),
    onReconnect: listen(listeners.reconnect),
  };
  return backend;
}
