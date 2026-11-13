/** The one gateway to the backend: the desktop shell when running inside it,
 *  otherwise the simulated backend (chapter 30 §9). */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Backend, Unlisten } from "./backend";
import { createMockBackend } from "./mock";

/** True only inside the desktop shell; evaluated once. */
export const IS_TAURI: boolean = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** The names the shell answers to. Commands are snake case on the Rust side;
 *  Tauri 2 matches the camel-case argument names below to snake-case
 *  parameters (chapter 30 §7.2). The shell (build step B3) must offer exactly
 *  these. */
export const SHELL_COMMANDS = {
  getState: "get_state",
  setGain: "set_gain",
  setMute: "set_mute",
  setSolo: "set_solo",
  setRoute: "set_route",
  setGate: "set_gate",
  setComp: "set_comp",
  setEq: "set_eq",
  setLimiter: "set_limiter",
  setStripDevice: "set_strip_device",
  setBusTarget: "set_bus_target",
  setDefaultOutput: "set_default_output",
  setLabel: "set_label",
  moveStream: "move_stream",
  releaseStream: "release_stream",
  assignApp: "assign_app",
  addStrip: "add_strip",
  removeStrip: "remove_strip",
  resetStrip: "reset_strip",
  setRackOrder: "set_rack_order",
  addBusPair: "add_bus_pair",
  removeBusPair: "remove_bus_pair",
  addBus: "add_bus",
  removeBus: "remove_bus",
  setAppGain: "set_app_gain",
  loadProfile: "load_profile",
  saveProfileAs: "save_profile_as",
  newProfile: "new_profile",
  deleteProfile: "delete_profile",
  renameProfile: "rename_profile",
  setMiniMode: "set_mini_mode",
  restartEngine: "restart_engine",
  resetMixer: "reset_mixer",
  getUiPrefs: "get_ui_prefs",
  setUiPrefs: "set_ui_prefs",
  getStartRetry: "get_start_retry",
  getReconnecting: "get_reconnecting",
  getAutostart: "get_autostart",
  setAutostart: "set_autostart",
} as const satisfies Partial<Record<keyof Backend, string>>;

/** The four events the shell pushes (chapter 30 §1). */
export const SHELL_EVENTS = {
  state: "state",
  meters: "meters",
  startRetry: "start-retry",
  reconnect: "reconnect",
} as const;

/** A gain that is −∞ (or not a number) would be sent as null and fail to
 *  decode in the shell (chapter 30 §1), so it goes as −72 dB, which the
 *  engine treats as silence. */
const finite = (db: number) => (Number.isFinite(db) ? db : -72);

/** The backend the shell offers (Tauri commands and events). */
export function shellBackend(): Backend {
  const c = SHELL_COMMANDS;
  const call = <T = void>(cmd: string, args?: Record<string, unknown>) => invoke<T>(cmd, args);
  const on =
    <T>(event: string) =>
    (cb: (payload: T) => void): Promise<Unlisten> =>
      listen<T>(event, (e) => cb(e.payload));
  return {
    getState: () => call(c.getState),
    setGain: (target, db) => call(c.setGain, { target, db: finite(db) }),
    setMute: (target, on) => call(c.setMute, { target, on }),
    setSolo: (strip, on) => call(c.setSolo, { strip, on }),
    setRoute: (strip, bus, on) => call(c.setRoute, { strip, bus, on }),
    setGate: (strip, gate) => call(c.setGate, { strip, gate }),
    setComp: (strip, comp) => call(c.setComp, { strip, comp }),
    setEq: (strip, eq) => call(c.setEq, { strip, eq }),
    setLimiter: (bus, limiter) => call(c.setLimiter, { bus, limiter }),
    setStripDevice: (strip, device) => call(c.setStripDevice, { strip, device }),
    setBusTarget: (bus, device) => call(c.setBusTarget, { bus, device }),
    setDefaultOutput: (on) => call(c.setDefaultOutput, { on }),
    setLabel: (target, label) => call(c.setLabel, { target, label }),
    moveStream: (stream, target) => call(c.moveStream, { stream, target }),
    releaseStream: (stream) => call(c.releaseStream, { stream }),
    assignApp: (app, kind, target) => call(c.assignApp, { app, kind, target }),
    addStrip: (kind, mini = false) => call(c.addStrip, { kind, mini }),
    removeStrip: (strip) => call(c.removeStrip, { strip }),
    resetStrip: (strip) => call(c.resetStrip, { strip }),
    setRackOrder: (order) => call(c.setRackOrder, { order }),
    addBusPair: () => call(c.addBusPair),
    removeBusPair: (n) => call(c.removeBusPair, { n }),
    addBus: (bus) => call(c.addBus, { bus }),
    removeBus: (bus) => call(c.removeBus, { bus }),
    setAppGain: (strip, app, db) => call(c.setAppGain, { strip, app, db: finite(db) }),
    loadProfile: (name) => call(c.loadProfile, { name }),
    saveProfileAs: (name) => call(c.saveProfileAs, { name }),
    newProfile: (name, mini) => call(c.newProfile, { name, mini }),
    deleteProfile: (name) => call(c.deleteProfile, { name }),
    renameProfile: (from, to) => call(c.renameProfile, { from, to }),
    setMiniMode: (on) => call(c.setMiniMode, { on }),
    restartEngine: () => call(c.restartEngine),
    resetMixer: () => call(c.resetMixer),
    getUiPrefs: () => call(c.getUiPrefs),
    setUiPrefs: (prefs) => call(c.setUiPrefs, { prefs }),
    getStartRetry: () => call<number>(c.getStartRetry),
    getReconnecting: () => call<boolean>(c.getReconnecting),
    getAutostart: () => call<boolean>(c.getAutostart),
    setAutostart: (on) => call(c.setAutostart, { on }),
    onState: on(SHELL_EVENTS.state),
    onMeters: on(SHELL_EVENTS.meters),
    onStartRetry: on(SHELL_EVENTS.startRetry),
    onReconnect: (cb) => listen(SHELL_EVENTS.reconnect, () => cb()),
  };
}

export const ipc: Backend = IS_TAURI ? shellBackend() : createMockBackend();
