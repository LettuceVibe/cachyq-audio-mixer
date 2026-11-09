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
  ProgramStream,
  RackOrder,
  StreamKind,
  StripKind,
  StripState,
  Target,
} from "../types";
import type { Backend } from "../backend";
import { emptyOrder, isFolded, rackView, type Column, type RackView, type ViewList } from "../utils/order";
import { todo } from "../todo";

/** Requests one animation frame (injectable so tests can drive it). */
export type RequestFrame = (cb: () => void) => void;

const defaultFrame: RequestFrame = (cb) => {
  if (typeof requestAnimationFrame === "function") requestAnimationFrame(() => cb());
  else setTimeout(cb, 16);
};

export class MixerStore {
  strips = $state<StripState[]>([]);
  buses = $state<BusState[]>([]);
  order = $state<RackOrder>(emptyOrder());
  miniMode = $state(false);
  devices = $state<Device[]>([]);
  streams = $state<ProgramStream[]>([]);
  apps = $state<AvailableApp[]>([]);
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

  protected backend: Backend | null;
  protected requestFrame: RequestFrame;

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

  /** Start-up (chapter 30 §4.4): loads state, subscribes, listens for notices. */
  start(_backend?: Backend): Promise<void> {
    return todo("MixerStore.start (chapter 30 §4.4)");
  }

  /** A snapshot arrived (drag guard and order normalising apply). */
  applySnapshot(_state: AppState): void {
    todo("MixerStore.applySnapshot (chapter 30 §4.3)");
  }

  moveColumn(_list: ViewList, _from: number, _to: number): void {
    todo("MixerStore.moveColumn (chapter 60 §5.4)");
  }
  setFolded(_column: Column, _folded: boolean): void {
    todo("MixerStore.setFolded (chapter 30 §4.3)");
  }

  /** One pointer move of a gain drag (or a single change): throttled to one
   *  command per target per frame. */
  setGain(_target: Target, _db: number): void {
    todo("MixerStore.setGain (chapter 30 §4.3)");
  }
  /** The gain drag on `target` ended: the final value is sent. */
  endGainDrag(_target: Target): void {
    todo("MixerStore.endGainDrag (chapter 30 §4.3)");
  }
  setAppGain(_strip: number, _app: string, _db: number): void {
    todo("MixerStore.setAppGain (chapter 30 §4.3)");
  }
  endAppGainDrag(_strip: number, _app: string): void {
    todo("MixerStore.endAppGainDrag (chapter 30 §4.3)");
  }

  setMute(_target: Target, _on: boolean): void {
    todo("MixerStore.setMute");
  }
  setSolo(_strip: number, _on: boolean): void {
    todo("MixerStore.setSolo");
  }
  setRoute(_strip: number, _bus: BusId, _on: boolean): void {
    todo("MixerStore.setRoute");
  }
  setGate(_strip: number, _gate: GateParams): void {
    todo("MixerStore.setGate");
  }
  setComp(_strip: number, _comp: CompParams): void {
    todo("MixerStore.setComp");
  }
  setEq(_strip: number, _eq: EqParams): void {
    todo("MixerStore.setEq");
  }
  setLimiter(_bus: BusId, _limiter: LimiterParams): void {
    todo("MixerStore.setLimiter");
  }
  setStripDevice(_strip: number, _device: string | null): void {
    todo("MixerStore.setStripDevice");
  }
  setBusTarget(_bus: BusId, _device: string | null): void {
    todo("MixerStore.setBusTarget");
  }
  setDefaultOutput(_on: boolean): void {
    todo("MixerStore.setDefaultOutput");
  }
  setLabel(_target: Target, _label: string): void {
    todo("MixerStore.setLabel");
  }
  moveStream(_stream: number, _target: string): void {
    todo("MixerStore.moveStream");
  }
  releaseStream(_stream: number): void {
    todo("MixerStore.releaseStream");
  }
  assignApp(_app: string, _kind: StreamKind, _target: string | null): void {
    todo("MixerStore.assignApp");
  }

  // Not optimistic: the snapshot carries the result.
  addStrip(_kind: StripKind, _mini = false): Promise<void> {
    return todo("MixerStore.addStrip");
  }
  removeStrip(_strip: number): Promise<void> {
    return todo("MixerStore.removeStrip");
  }
  resetStrip(_strip: number): Promise<void> {
    return todo("MixerStore.resetStrip");
  }
  addBusPair(): Promise<void> {
    return todo("MixerStore.addBusPair");
  }
  addBus(_bus: BusId): Promise<void> {
    return todo("MixerStore.addBus");
  }
  removeBusPair(_n: number): Promise<void> {
    return todo("MixerStore.removeBusPair");
  }
  removeBus(_bus: BusId): Promise<void> {
    return todo("MixerStore.removeBus");
  }
  loadProfile(_name: string): Promise<void> {
    return todo("MixerStore.loadProfile");
  }
  saveProfileAs(_name: string): Promise<void> {
    return todo("MixerStore.saveProfileAs");
  }
  newProfile(_name: string, _mini: boolean): Promise<void> {
    return todo("MixerStore.newProfile");
  }
  deleteProfile(_name: string): Promise<void> {
    return todo("MixerStore.deleteProfile");
  }
  renameProfile(_from: string, _to: string): Promise<void> {
    return todo("MixerStore.renameProfile");
  }
  restartEngine(): Promise<void> {
    return todo("MixerStore.restartEngine");
  }
  resetMixer(): Promise<void> {
    return todo("MixerStore.resetMixer");
  }
}

export const mixer = new MixerStore();
