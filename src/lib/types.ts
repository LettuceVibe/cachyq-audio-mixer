/** The records the interface exchanges with the shell, in their wire form
 *  (chapter 30 §2; chapter 60 §5.1 fixes the shapes the carried-over files
 *  build by literal). */

/** A1…A8, B1…B8. */
export type BusId = `${"A" | "B"}${number}`;
export type StripKind = "virtual" | "hardware";
export type RackGroup = "hardware" | "virtual" | "buses";
export type StreamKind = "playback" | "record";
export type BandKind = "low_shelf" | "peak" | "high_shelf";

/** A command's target: a strip or a bus. */
export type Target = { strip: number } | { bus: BusId };

export interface RackOrder {
  groups: RackGroup[];
  strips: number[];
  buses: BusId[];
  foldedStrips?: number[];
  foldedBuses?: BusId[];
}

export interface EqBand {
  kind: BandKind;
  freqHz: number;
  gainDb: number;
  q: number;
}

export interface EqPreset {
  name: string;
  bands: EqBand[];
}

export interface GateParams {
  enabled: boolean;
  thresholdDb: number;
  attackMs: number;
  releaseMs: number;
  holdMs: number;
}

export interface CompParams {
  enabled: boolean;
  thresholdDb: number;
  ratio: number;
  attackMs: number;
  releaseMs: number;
  makeupDb: number;
}

export interface LimiterParams {
  enabled: boolean;
  thresholdDb: number;
  releaseMs: number;
}

export interface EqParams {
  enabled: boolean;
  bands: EqBand[];
}

export interface StripState {
  id: number;
  kind: StripKind;
  label: string;
  hwKey: string | null;
  online: boolean;
  gainDb: number;
  mute: boolean;
  solo: boolean;
  routes: Partial<Record<BusId, boolean>>;
  gate: GateParams;
  comp: CompParams;
  eq: EqParams;
  mini: boolean;
  appGains: Record<string, number>;
}

export interface BusState {
  id: BusId;
  label: string;
  targetHwKey: string | null;
  waitsForDefault: boolean;
  online: boolean;
  gainDb: number;
  mute: boolean;
  limiter: LimiterParams;
}

export interface Device {
  nodeName: string;
  description: string;
  mediaClass: string;
  serial: number;
  channels: number;
}

export interface ProgramStream {
  id: number;
  kind: StreamKind;
  app: string;
  title: string;
  target: string | null;
}

export interface AvailableApp {
  id: string;
  label: string;
  playing: boolean;
  recording: boolean;
  playbackTarget: string | null;
  recordTarget: string | null;
}

export interface AppState {
  strips: StripState[];
  buses: BusState[];
  devices: Device[];
  streams?: ProgramStream[];
  apps?: AvailableApp[];
  /** App ids not heard for 60 s (chapter 20 §12.9); absent from older engines. */
  quietApps?: string[];
  profileName: string;
  profiles?: string[];
  takeDefaultOutput: boolean;
  miniMode?: boolean;
  order?: RackOrder;
}

/** Peak L, peak R, RMS L, RMS R in dBFS. */
export type Levels = number[];

export interface AppMeterEntry {
  strip: number;
  app: string;
  levels: Levels;
}

export interface MeterFrame {
  seq: number;
  strips: Levels[];
  buses: Levels[];
  apps?: AppMeterEntry[];
}

/** One column's own colours (`#RRGGBB` or unset). */
export interface Look {
  knobColor: string | null;
  knobPointer: string | null;
  buttonA: string | null;
  buttonB: string | null;
  buttonMute: string | null;
  buttonSolo: string | null;
  /** Lit DYN, EQ and COLOR buttons (since 2026-11-10). Optional so that older
   *  literals compile; absent and `null` both mean unset (chapter 60 §5.1). */
  buttonDyn?: string | null;
  buttonEq?: string | null;
  buttonColor?: string | null;
  ledColors: string[];
}

export interface Theme extends Look {
  meterBottom: string | null;
  meterTop: string | null;
  /** The MAIN APP colour (since 2026-11-11). Optional so that older literals
   *  compile; absent and `null` both mean unset (chapter 60 §5.1, §7.10). */
  mainColor?: string | null;
  /** How far the MAIN APP look is dimmed, 0 (not at all) to 1; absent, `null`
   *  and 0 all mean not dimmed. */
  mainDim?: number | null;
  columns: Record<string, Look>;
}

export interface UiPrefs {
  theme: Theme;
  eqPresets: EqPreset[];
  /** The Easy route view (owner request, 2026-11-12). Optional so that older
   *  literals compile; absent means off with nothing bound. */
  easyRoute?: EasyRoute;
}

/** One input's MUTE and SOLO keys: the bound key (`utils/easyRoute.ts`
 *  `keyName`) and whether it acts while held or flips. */
export interface StripKeys {
  muteHold: boolean;
  soloHold: boolean;
  muteKey: string | null;
  soloKey: string | null;
}

/** Whether Easy route replaces the rack, and the keys per input column
 *  (`in:<label>`, like the column colours). */
export interface EasyRoute {
  on: boolean;
  strips: Record<string, StripKeys>;
}

/** The start-retry notice's payload. */
export interface StartRetry {
  retry: number;
  of: number;
}
