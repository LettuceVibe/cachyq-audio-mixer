/** Every operation the interface can ask of its backend: the desktop shell
 *  (chapter 30 §7.2) or the simulated one (§9). Each returns a promise; a
 *  forwarded command rejects with "engine unavailable" when no engine runs. */
import type {
  AppState,
  BusId,
  CompParams,
  EqParams,
  GateParams,
  LimiterParams,
  MeterFrame,
  RackOrder,
  StartRetry,
  StreamKind,
  StripKind,
  Target,
  UiPrefs,
} from "./types";

export type Unlisten = () => void;

export interface Backend {
  getState(): Promise<AppState>;
  setGain(target: Target, db: number): Promise<void>;
  setMute(target: Target, on: boolean): Promise<void>;
  setSolo(strip: number, on: boolean): Promise<void>;
  setRoute(strip: number, bus: BusId, on: boolean): Promise<void>;
  setGate(strip: number, gate: GateParams): Promise<void>;
  setComp(strip: number, comp: CompParams): Promise<void>;
  setEq(strip: number, eq: EqParams): Promise<void>;
  setLimiter(bus: BusId, limiter: LimiterParams): Promise<void>;
  setStripDevice(strip: number, device: string | null): Promise<void>;
  setBusTarget(bus: BusId, device: string | null): Promise<void>;
  setDefaultOutput(on: boolean): Promise<void>;
  setLabel(target: Target, label: string): Promise<void>;
  moveStream(stream: number, target: string): Promise<void>;
  releaseStream(stream: number): Promise<void>;
  assignApp(app: string, kind: StreamKind, target: string | null): Promise<void>;
  addStrip(kind: StripKind, mini?: boolean): Promise<void>;
  removeStrip(strip: number): Promise<void>;
  resetStrip(strip: number): Promise<void>;
  setRackOrder(order: RackOrder): Promise<void>;
  addBusPair(): Promise<void>;
  removeBusPair(n: number): Promise<void>;
  addBus(bus: BusId): Promise<void>;
  removeBus(bus: BusId): Promise<void>;
  setAppGain(strip: number, app: string, db: number): Promise<void>;
  loadProfile(name: string): Promise<void>;
  saveProfileAs(name: string): Promise<void>;
  newProfile(name: string, mini: boolean): Promise<void>;
  deleteProfile(name: string): Promise<void>;
  renameProfile(from: string, to: string): Promise<void>;
  /** Rows (Mini) or columns (full) for the open profile, kept with it. */
  setMiniMode(on: boolean): Promise<void>;
  restartEngine(): Promise<void>;
  resetMixer(): Promise<void>;
  getUiPrefs(): Promise<UiPrefs>;
  setUiPrefs(prefs: UiPrefs): Promise<UiPrefs>;
  getStartRetry(): Promise<number>;
  getReconnecting(): Promise<boolean>;
  getAutostart(): Promise<boolean>;
  setAutostart(on: boolean): Promise<void>;

  /** Pushed events. Each resolves to a function that stops listening. */
  onState(cb: (state: AppState) => void): Promise<Unlisten>;
  onMeters(cb: (frame: MeterFrame) => void): Promise<Unlisten>;
  onStartRetry(cb: (notice: StartRetry) => void): Promise<Unlisten>;
  onReconnect(cb: () => void): Promise<Unlisten>;
}
