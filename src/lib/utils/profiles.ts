/** Profile names: they become file names (`profiles/<name>.toml`), so the rules
 *  are the engine's — this only lets the UI refuse a name before it is sent. */

/** Mirrors `persist::valid_profile_name`: not empty, at most 64 bytes, no
 *  surrounding whitespace, no leading dot, no path separators or control
 *  characters. */
export function validProfileName(n: string): boolean {
  return (
    n.length > 0 &&
    new TextEncoder().encode(n).length <= 64 &&
    n.trim() === n &&
    !n.startsWith(".") &&
    !/[/\\\u0000-\u001f\u007f-\u009f]/.test(n)
  );
}

/** Whether profile `from` can be renamed to `to`: a valid name that no *other*
 *  profile has, in any case ("gaming" can't sit beside "Gaming"). Changing only
 *  the case of its own name is fine. The engine applies the same rule. */
export function canRename(profiles: readonly string[], from: string, to: string): boolean {
  const wanted = to.toLowerCase();
  return validProfileName(to) && !profiles.some((p) => p !== from && p.toLowerCase() === wanted);
}
