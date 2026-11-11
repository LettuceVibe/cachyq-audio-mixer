/** The EQ panel's built-in preset library (owner decision, 2026-11-11): four
 *  lists, CHAT, GAMES, MIC and MUSIC, of ready-made curves, each already in
 *  the panel's own bands (the four fixed slots, then extra bells). The data is
 *  rebuilt from exported preset files by `scripts/import_eq_library.py`.
 *  Unlike the person's own presets (`ui.toml`), the library is part of the
 *  app and cannot be renamed, updated or deleted. */
import type { EqBand } from "../types";
import data from "../data/eqLibrary.json";

export type LibraryCategory = "chat" | "games" | "mic" | "music";

export interface LibraryPreset {
  name: string;
  bands: EqBand[];
  /** The source had a filter the equaliser has no counterpart for (a
   *  high-pass, low-pass or notch), which was left out. */
  partial?: boolean;
}

/** The four buttons, in the order they are shown. */
export const LIBRARY_CATEGORIES: ReadonlyArray<{ key: LibraryCategory; label: string }> = [
  { key: "chat", label: "CHAT" },
  { key: "games", label: "GAMES" },
  { key: "mic", label: "MIC" },
  { key: "music", label: "MUSIC" },
];

const LIBRARY = data as unknown as Record<LibraryCategory, LibraryPreset[]>;

/** The presets of one list, by name. */
export const libraryPresets = (category: LibraryCategory): readonly LibraryPreset[] => LIBRARY[category] ?? [];

/** A library preset with the list it belongs to. */
export interface LibraryEntry extends LibraryPreset {
  category: LibraryCategory;
}

/** A preset's key in the favourites: its list and its name. */
export const libraryKey = (category: LibraryCategory, name: string): string => `${category}/${name}`;

/** The favourites that still exist in the library, in the order of the lists. */
export function favouriteEntries(keys: readonly string[]): LibraryEntry[] {
  const want = new Set(keys);
  return LIBRARY_CATEGORIES.flatMap((c) =>
    libraryPresets(c.key)
      .filter((p) => want.has(libraryKey(c.key, p.name)))
      .map((p) => ({ ...p, category: c.key })),
  );
}

/** The entries whose name contains every word typed, whatever its case. */
export function searchLibrary<T extends { name: string }>(entries: readonly T[], typed: string): T[] {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...entries];
  return entries.filter((e) => {
    const name = e.name.toLowerCase();
    return words.every((w) => name.includes(w));
  });
}

/** A name's words, lower case: split at anything that is not a letter or a
 *  digit, and where a lower-case letter meets a capital ("RustClient"). */
const words = (s: string): string[] =>
  s
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter(Boolean);

/** Entries of the GAMES list that are not games. */
const NOT_GAMES = new Set(["flat", "custom"]);

/** The GAMES preset for a program by the name it shows (its window or
 *  stream name): the preset whose name's words appear in the program's name
 *  as whole words, in order and side by side ("Rust" in "RustClient.exe",
 *  not in "rustdesk"), or whose name equals it with spaces and punctuation
 *  left out. The preset with the longest name wins. */
export function gamePresetFor<T extends { name: string } = LibraryPreset>(app: string, games: readonly T[] = libraryPresets("games") as unknown as readonly T[]): T | undefined {
  const a = words(app);
  if (a.length === 0) return undefined;
  const joined = a.join("");
  let best: T | undefined;
  let bestLen = 0;
  for (const p of games) {
    const n = words(p.name);
    const len = n.join("").length;
    if (len === 0 || len <= bestLen || NOT_GAMES.has(n.join(" "))) continue;
    let hit = n.join("") === joined;
    for (let i = 0; !hit && i + n.length <= a.length; i++) hit = n.every((w, k) => a[i + k] === w);
    if (hit) {
      best = p;
      bestLen = len;
    }
  }
  return best;
}
