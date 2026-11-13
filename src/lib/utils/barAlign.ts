/** Easy route (owner request, 2026-11-12): the bar above the knobs sits at
 *  one height across the rack. Each card's part under its first bar is
 *  measured; the shorter ones get the difference as extra space above their
 *  bottom button, so every bar lines up with the one of the tallest part. */
export function barExtras(below: readonly number[]): number[] {
  const tallest = Math.max(0, ...below);
  return below.map((h) => Math.max(0, Math.round((tallest - h) * 100) / 100));
}
