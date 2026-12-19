/** The interface's mixer state (chapter 30 §4.3–§4.4, chapter 60 §5.4): the
 *  last snapshot, the commands sent from it, optimism and the drag guard. */
import type {
  AppState,
  AvailableApp,
  BusId,
  BusState,
  CompParams,
  Device,
  EqParams,
  GateParams,
  LimiterParams,
  MeterFrame,
  ProgramStream,
  RackOrder,
  StreamKind,
  StripKind,
  StripState,
  Target,
} from "../types";
import type { Backend } from "../backend";
import { ipc } from "../ipc";
import { NODE_PREFIX } from "../product";
import { wireDb } from "../utils/fader";
import { columnKey } from "../utils/looks";
import {
  emptyOrder,
  isFolded,
  moveInView,
  normalizeOrder,
  orderOf,
  rackView,
  withFolded,
  type Column,
  type RackView,
  type ViewList,
} from "../utils/order";
import { prefs } from "./prefs.svelte";

/** Requests one animation frame (injectable so tests can drive it). */
export type RequestFrame = (cb: () => void) => void;

const defaultFrame: RequestFrame = (cb) => {
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => cb());
  else setTimeout(cb, 16);
};

/** How long start-up waits before asking for the state a second time. */
const RETRY_STATE_MS = 1000;

/** A deep copy that drops Svelte's proxies (records are plain JSON). */
const copy = <T>(v: T): T => JSON.parse(JSON.stringify(v)) as T;

const gainKey = (t: Target): string => ("strip" in t ? `s:${t.strip}` : `b:${t.bus}`);
const appKey = (strip: number, app: string): string => `a:${strip}:${app}`;

/** The node other programs see for a virtual strip or a B bus. */
export function stripNode(id: number): string {
  return `${NODE_PREFIX}strip.${id}`;
}
export function busNode(id: BusId): string {
  return `${NODE_PREFIX}bus.${id.toLowerCase()}`;
}

export class MixerStore {
  strips = $state<StripState[]>([]);
  buses = $state<BusState[]>([]);
  order = $state<RackOrder>(emptyOrder());
  miniMode = $state(false);
  devices = $state<Device[]>([]);
  streams = $state<ProgramStream[]>([]);
  apps = $state<AvailableApp[]>([]);
  /** Apps not heard for 60 s: the apps menu leaves them out (chapter 10 §5.4). */
  quietApps = $state<string[]>([]);
  profileName = $state("");
  profiles = $state<string[]>([]);
  takeDefaultOutput = $state(false);

  /** A snapshot is held: the rack is shown instead of "connecting…". */
  connected = $state(false);
  /** The last start-retry notice, or null before the first retry. */
  startRetry = $state<{ retry: number; of: number } | null>(null);
  /** The shell is reconnecting to a new engine. */
  reconnecting = $state(false);

  view: RackView = $derived(rackView(this.strips, this.buses, this.order));

  /** Receives every meter frame (the meter bank, outside reactive state). */
  meterListener: ((frame: MeterFrame) => void) | null = null;

  protected backend: Backend | null;
  protected requestFrame: RequestFrame;

  /** Gain drags in progress, by `s:<id>`, `b:<bus>` or `a:<strip>:<app>`;
   *  snapshots leave those gains alone. */
  #dragging = new Set<string>();
  /** Latest unsent value per throttled target, and how to send it. */
  #pending = new Map<string, () => void>();
  #frameRequested = false;
  #subscribed = false;

  constructor(backend: Backend | null = null, requestFrame: RequestFrame = defaultFrame) {
    this.backend = backend;
    this.requestFrame = requestFrame;
  }

  strip(id: number): StripState | undefined {
    return this.strips.find((s) => s.id === id);
  }

  bus(id: BusId): BusState | undefined {
    return this.buses.find((b) => b.id === id);
  }

  isFolded(column: Column): boolean {
    return isFolded(this.order, column);
  }

  /** The hardware sinks and sources present now. */
  get sinks(): Device[] {
    return this.devices.filter((d) => d.mediaClass === "Audio/Sink");
  }
  get sources(): Device[] {
    return this.devices.filter((d) => d.mediaClass === "Audio/Source");
  }

  // ---- start-up and snapshots -----------------------------------------------

  /** Start-up (chapter 30 §4.4): loads state, subscribes, listens for notices. */
  async start(backend?: Backend): Promise<void> {
    if (backend) this.backend = backend;
    const b = this.backend;
    if (!b) return;
    // Notices first: a page loaded mid-retry or mid-reconnect shows it at once.
    void b.onReconnect(() => this.#lostEngine()).catch(() => {});
    void b
      .onStartRetry((n) => {
        if (!this.connected) this.startRetry = { retry: n.retry, of: n.of };
      })
      .catch(() => {});
    void b
      .getStartRetry()
      .then((n) => {
        if (!this.connected && n > 0) this.startRetry = { retry: n, of: 4 };
      })
      .catch(() => {});
    void b
      .getReconnecting()
      .then((on) => {
        if (!this.connected && on) {
          this.reconnecting = true;
          this.startRetry = null;
        }
      })
      .catch(() => {});

    let first: AppState | null = null;
    try {
      first = await b.getState();
    } catch {
      await new Promise((r) => setTimeout(r, RETRY_STATE_MS));
      try {
        first = await b.getState();
      } catch {
        // Keep listening: the first snapshot event brings the rack, however late.
      }
    }
    if (first) this.applySnapshot(first);
    await this.#subscribe(b);
  }

  async #subscribe(b: Backend): Promise<void> {
    if (this.#subscribed) return;
    this.#subscribed = true;
    await Promise.all([
      b.onState((s) => this.applySnapshot(s)).catch(() => undefined),
      b.onMeters((f) => this.meterListener?.(f)).catch(() => undefined),
    ]);
  }

  #lostEngine(): void {
    this.connected = false;
    this.reconnecting = true;
    this.startRetry = null;
  }

  /** A snapshot arrived (drag guard and order normalising apply). */
  applySnapshot(state: AppState): void {
    const strips = copy(state.strips);
    const buses = copy(state.buses);
    for (const key of this.#dragging) {
      const [kind, id, app] = key.split(":");
      if (kind === "s") {
        const s = strips.find((x) => x.id === Number(id));
        const mine = this.strip(Number(id));
        if (s && mine) s.gainDb = mine.gainDb;
      } else if (kind === "b") {
        const bus = buses.find((x) => x.id === id);
        const mine = this.bus(id as BusId);
        if (bus && mine) bus.gainDb = mine.gainDb;
      } else if (kind === "a" && app !== undefined) {
        const s = strips.find((x) => x.id === Number(id));
        const mine = this.strip(Number(id))?.appGains[app];
        if (s && mine !== undefined) s.appGains = { ...s.appGains, [app]: mine };
      }
    }
    this.strips = strips;
    this.buses = buses;
    this.devices = copy(state.devices ?? []);
    this.streams = copy(state.streams ?? []);
    this.apps = copy(state.apps ?? []);
    this.quietApps = [...(state.quietApps ?? [])];
    this.profileName = state.profileName;
    this.profiles = [...(state.profiles ?? [])];
    this.takeDefaultOutput = state.takeDefaultOutput;
    this.miniMode = state.miniMode ?? false;
    this.order = normalizeOrder(state.order);
    this.connected = true;
    this.reconnecting = false;
    this.startRetry = null;
  }

  // ---- sending --------------------------------------------------------------

  /** Fire and forget: command errors are ignored (chapter 30 §7.12). */
  #send(call: (b: Backend) => Promise<unknown>): void {
    const b = this.backend;
    if (b) void call(b).catch(() => {});
  }

  /** Waits for the backend; never rejects. */
  async #ask(call: (b: Backend) => Promise<unknown>): Promise<void> {
    const b = this.backend;
    if (!b) return;
    try {
      await call(b);
    } catch {
      // Refusals arrive as an unchanged snapshot; errors are ignored.
    }
  }

  #throttle(key: string, send: () => void): void {
    this.#pending.set(key, send);
    if (this.#frameRequested) return;
    this.#frameRequested = true;
    this.requestFrame(() => {
      this.#frameRequested = false;
      const due = [...this.#pending.values()];
      this.#pending.clear();
      for (const f of due) f();
    });
  }

  // ---- rack order -------------------------------------------------------------

  #setOrder(order: RackOrder): void {
    this.order = order;
    const sent = copy(order);
    this.#send((b) => b.setRackOrder(sent));
  }

  moveColumn(list: ViewList, from: number, to: number): void {
    if (from === to) return;
    this.#setOrder(orderOf(moveInView(this.view, list, from, to), this.order));
  }

  setFolded(column: Column, folded: boolean): void {
    if (this.isFolded(column) === folded) return;
    this.#setOrder(withFolded(this.order, column, folded));
  }

  // ---- gains (throttled, guarded) ---------------------------------------------

  /** One pointer move of a gain drag (or a single change): throttled to one
   *  command per target per frame. */
  setGain(target: Target, db: number): void {
    const item = "strip" in target ? this.strip(target.strip) : this.bus(target.bus);
    if (item) item.gainDb = db;
    const key = gainKey(target);
    this.#dragging.add(key);
    const t = { ...target } as Target;
    this.#throttle(key, () => this.#send((b) => b.setGain(t, wireDb(db))));
  }

  /** The gain drag on `target` ended: the final value is sent. */
  endGainDrag(target: Target): void {
    const key = gainKey(target);
    this.#dragging.delete(key);
    this.#pending.delete(key);
    const item = "strip" in target ? this.strip(target.strip) : this.bus(target.bus);
    if (!item) return;
    const db = item.gainDb;
    const t = { ...target } as Target;
    this.#send((b) => b.setGain(t, wireDb(db)));
  }

  setAppGain(strip: number, app: string, db: number): void {
    const s = this.strip(strip);
    if (s) s.appGains[app] = db;
    const key = appKey(strip, app);
    this.#dragging.add(key);
    this.#throttle(key, () => this.#send((b) => b.setAppGain(strip, app, wireDb(db))));
  }

  endAppGainDrag(strip: number, app: string): void {
    const key = appKey(strip, app);
    this.#dragging.delete(key);
    this.#pending.delete(key);
    const db = this.strip(strip)?.appGains[app];
    if (db === undefined) return;
    this.#send((b) => b.setAppGain(strip, app, wireDb(db)));
  }

  // ---- optimistic controls ------------------------------------------------------

  setMute(target: Target, on: boolean): void {
    const item = "strip" in target ? this.strip(target.strip) : this.bus(target.bus);
    if (item) item.mute = on;
    const t = { ...target } as Target;
    this.#send((b) => b.setMute(t, on));
  }

  setSolo(strip: number, on: boolean): void {
    const s = this.strip(strip);
    if (s) s.solo = on;
    this.#send((b) => b.setSolo(strip, on));
  }

  setRoute(strip: number, bus: BusId, on: boolean): void {
    const s = this.strip(strip);
    if (s) s.routes[bus] = on;
    this.#send((b) => b.setRoute(strip, bus, on));
  }

  setGate(strip: number, gate: GateParams): void {
    const s = this.strip(strip);
    if (s) s.gate = copy(gate);
    const sent = copy(gate);
    this.#send((b) => b.setGate(strip, sent));
  }

  setComp(strip: number, comp: CompParams): void {
    const s = this.strip(strip);
    if (s) s.comp = copy(comp);
    const sent = copy(comp);
    this.#send((b) => b.setComp(strip, sent));
  }

  setEq(strip: number, eq: EqParams): void {
    const s = this.strip(strip);
    if (s) s.eq = copy(eq);
    const sent = copy(eq);
    this.#send((b) => b.setEq(strip, sent));
  }

  setLimiter(bus: BusId, limiter: LimiterParams): void {
    const x = this.bus(bus);
    if (x) x.limiter = copy(limiter);
    const sent = copy(limiter);
    this.#send((b) => b.setLimiter(bus, sent));
  }

  #present(device: string | null): boolean {
    return device !== null && this.devices.some((d) => d.nodeName === device);
  }

  setStripDevice(strip: number, device: string | null): void {
    const s = this.strip(strip);
    if (s && s.kind === "hardware") {
      s.hwKey = device;
      s.online = this.#present(device);
    }
    this.#send((b) => b.setStripDevice(strip, device));
  }

  setBusTarget(bus: BusId, device: string | null): void {
    const x = this.bus(bus);
    if (x && x.id.startsWith("A")) {
      x.targetHwKey = device;
      x.waitsForDefault = false;
      x.online = this.#present(device);
    }
    this.#send((b) => b.setBusTarget(bus, device));
  }

  setDefaultOutput(on: boolean): void {
    this.takeDefaultOutput = on;
    this.#send((b) => b.setDefaultOutput(on));
  }

  /** Renames a column; its colours follow the name (chapter 30 §4.3). */
  setLabel(target: Target, label: string): void {
    const text = label.trim();
    const isStrip = "strip" in target;
    const item = isStrip ? this.strip(target.strip) : this.bus(target.bus);
    if (!item || text === "" || text === item.label) return;
    const old = item.label;
    item.label = text;
    const kind = isStrip ? "strip" : "bus";
    const others: Array<{ label: string }> = isStrip ? this.strips : this.buses;
    const stillUsed = others.some((o) => o !== item && o.label === old);
    prefs.renameColumn(columnKey(kind, old), columnKey(kind, text), stillUsed);
    const t = { ...target } as Target;
    this.#send((b) => b.setLabel(t, text));
  }

  moveStream(stream: number, target: string): void {
    const s = this.streams.find((x) => x.id === stream);
    if (s) s.target = target;
    this.#send((b) => b.moveStream(stream, target));
  }

  releaseStream(stream: number): void {
    const s = this.streams.find((x) => x.id === stream);
    if (s) s.target = null;
    this.#send((b) => b.releaseStream(stream));
  }

  assignApp(app: string, kind: StreamKind, target: string | null): void {
    const a = this.apps.find((x) => x.id === app);
    if (a) {
      if (kind === "playback") a.playbackTarget = target;
      else a.recordTarget = target;
    }
    this.#send((b) => b.assignApp(app, kind, target));
  }

  // ---- not optimistic: the snapshot carries the result ---------------------------

  addStrip(kind: StripKind, mini = false): Promise<void> {
    return this.#ask((b) => b.addStrip(kind, mini));
  }
  removeStrip(strip: number): Promise<void> {
    return this.#ask((b) => b.removeStrip(strip));
  }
  resetStrip(strip: number): Promise<void> {
    return this.#ask((b) => b.resetStrip(strip));
  }
  addBusPair(): Promise<void> {
    return this.#ask((b) => b.addBusPair());
  }
  addBus(bus: BusId): Promise<void> {
    return this.#ask((b) => b.addBus(bus));
  }
  removeBusPair(n: number): Promise<void> {
    return this.#ask((b) => b.removeBusPair(n));
  }
  removeBus(bus: BusId): Promise<void> {
    return this.#ask((b) => b.removeBus(bus));
  }
  loadProfile(name: string): Promise<void> {
    return this.#ask((b) => b.loadProfile(name));
  }
  saveProfileAs(name: string): Promise<void> {
    return this.#ask((b) => b.saveProfileAs(name));
  }
  newProfile(name: string, mini: boolean): Promise<void> {
    return this.#ask((b) => b.newProfile(name, mini));
  }
  deleteProfile(name: string): Promise<void> {
    return this.#ask((b) => b.deleteProfile(name));
  }
  renameProfile(from: string, to: string): Promise<void> {
    return this.#ask((b) => b.renameProfile(from, to));
  }
  restartEngine(): Promise<void> {
    return this.#ask((b) => b.restartEngine());
  }
  setMiniMode(on: boolean): Promise<void> {
    return this.#ask((b) => b.setMiniMode(on));
  }

  resetMixer(): Promise<void> {
    return this.#ask((b) => b.resetMixer());
  }
}

export const mixer = new MixerStore(ipc);
