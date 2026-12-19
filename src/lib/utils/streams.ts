/** The "Available apps" menus on virtual strips and B buses. */
import type { AvailableApp, StreamKind } from "../types";

/** The "Available apps" menu for a virtual strip (playback) or B bus (record):
 *  every open app, with a note on those using audio right now; the ones
 *  routed (or assigned) to `node` are ticked and named in the closed menu. */
export function appMenu(apps: AvailableApp[], kind: StreamKind, node: string, quiet: readonly string[] = []) {
  // Apps not heard for 60 s are left out of the playback list, ticked or
  // not (chapter 10 §5.4); the recording list keeps them.
  if (kind === "playback" && quiet.length) {
    const hide = new Set(quiet);
    apps = apps.filter((a) => !hide.has(a.id));
  }
  const active = (a: AvailableApp) => (kind === "playback" ? a.playing : a.recording);
  const target = (a: AvailableApp) => (kind === "playback" ? a.playbackTarget : a.recordTarget);
  const here = apps.filter((a) => target(a) === node);
  return {
    options: apps.map((a) => ({
      value: a.id,
      label: a.label,
      note: active(a) ? (kind === "playback" ? "playing" : "recording") : undefined,
    })),
    selected: here.map((a) => a.id),
    display: here.length ? here.map((a) => a.label).join(", ") : "no apps",
  };
}
