/** What the person keeps about the built-in EQ preset library (owner
 *  decision, 2026-11-11): the presets starred as favourites, and whether a
 *  game's preset is applied by itself when the game starts playing. Kept in
 *  the web view's local storage, like the window's remembered size. */
import { mixer, stripNode } from "./mixer.svelte";
import { applyPanelBands } from "../utils/eqPresets";
import { gamePresetFor, libraryKey, libraryPresets, type LibraryCategory, type LibraryPreset } from "../utils/eqLibrary";

const FAVOURITES_KEY = "cachyq.eqLibrary.favourites";
const AUTO_KEY = "cachyq.eqLibrary.autoGames";

function read<T>(key: string, fallback: T): T {
  try {
    const raw = typeof localStorage === "undefined" ? null : localStorage.getItem(key);
    return raw === null ? fallback : (JSON.parse(raw) as T);
  } catch {
    return fallback;
  }
}
function write(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // No storage: the choice lasts until the app closes.
  }
}

class EqLibraryState {
  favourites = $state<string[]>(read<string[]>(FAVOURITES_KEY, []).filter((k) => typeof k === "string"));
  /** Apply a game's preset when the game starts playing. On unless switched off. */
  autoGames = $state<boolean>(read<boolean>(AUTO_KEY, true) !== false);
  /** What the automatic choice last did, for the menu to show. */
  lastAuto = $state<{ app: string; preset: string; strip: string } | null>(null);

  isFavourite(category: LibraryCategory, name: string): boolean {
    return this.favourites.includes(libraryKey(category, name));
  }
  toggleFavourite(category: LibraryCategory, name: string): void {
    const key = libraryKey(category, name);
    this.favourites = this.favourites.includes(key) ? this.favourites.filter((k) => k !== key) : [...this.favourites, key];
    write(FAVOURITES_KEY, this.favourites);
  }
  setAutoGames(on: boolean): void {
    this.autoGames = on;
    write(AUTO_KEY, on);
  }
}

export const eqLibrary = new EqLibraryState();

/** The programs already seen playing, so that a game's preset is applied
 *  once, when it starts, and not again while it keeps playing. */
const seen = new Set<string>();
let primed = false;

/** Looks at the programs that are playing: a newly playing one whose name is
 *  a GAMES preset gets that preset on the strip it plays into. Programs
 *  already playing when the app starts are only noted, never acted on. */
export function watchGames(games: readonly LibraryPreset[] = libraryPresets("games")): void {
  const playing = (mixer.apps ?? []).filter((a) => a.playing && a.playbackTarget);
  // A program is forgotten only when it is gone, not when it falls silent:
  // a game that pauses its sound does not get its preset a second time.
  const now = new Set((mixer.apps ?? []).map((a) => a.id));
  for (const id of [...seen]) if (!now.has(id)) seen.delete(id);
  for (const a of playing) {
    if (seen.has(a.id)) continue;
    seen.add(a.id);
    if (!primed || !eqLibrary.autoGames) continue;
    const preset = gamePresetFor(a.label, games);
    const strip = mixer.strips.find((s) => stripNode(s.id) === a.playbackTarget);
    if (!preset || !strip) continue;
    mixer.setEq(strip.id, { enabled: true, bands: applyPanelBands(strip.eq.bands, preset.bands.map((b) => ({ ...b }))) });
    eqLibrary.lastAuto = { app: a.label, preset: preset.name, strip: strip.label };
  }
  if (mixer.connected) primed = true;
}

/** Forgets every program seen, as when the app has just started (tests). */
export function forgetGames(): void {
  seen.clear();
  primed = false;
}
