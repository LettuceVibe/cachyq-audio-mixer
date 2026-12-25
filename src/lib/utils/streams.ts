/** The "Available apps" menus on virtual strips and B buses. */
import type { AvailableApp, StreamKind } from "../types";

/** The "Available apps" menu for a virtual strip (playback) or B bus (record):
 *  every open app, with a note on those using audio right now; the ones
 *  routed (or assigned) to `node` are ticked and named in the closed menu. */
export function appMenu(
  apps: AvailableApp[],
  kind: StreamKind,
  node: string,
  quiet: readonly string[] = [],
  keepTicked = false,
) {
  const active = (a: AvailableApp) => (kind === "playback" ? a.playing : a.recording);
  const target = (a: AvailableApp) => (kind === "playback" ? a.playbackTarget : a.recordTarget);
  // Apps not heard for 60 s are left out of the playback list, ticked or
  // not; a mini strip keeps its own ticked ones so they can be unticked, but
  // still leaves them out of the closed button's names (chapter 10 §5.4).
  // The recording list keeps them all.
  const hide = new Set(kind === "playback" ? quiet : []);
  apps = apps.filter((a) => !hide.has(a.id) || (keepTicked && target(a) === node));
  const here = apps.filter((a) => target(a) === node);
  const named = here.filter((a) => !hide.has(a.id));
  return {
    options: apps.map((a) => ({
      value: a.id,
      label: a.label,
      note: active(a) ? (kind === "playback" ? "playing" : "recording") : hide.has(a.id) ? "quiet" : undefined,
    })),
    selected: here.map((a) => a.id),
    display: named.length ? named.map((a) => a.label).join(", ") : "no apps",
  };
}
