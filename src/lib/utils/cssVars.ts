/** Svelte action: set CSS custom properties on an element, and remove the
 *  ones a later value no longer has (so the element inherits them again).
 *  Used for a column's own colours (utils/looks.ts `columnVars`). */
export function cssVars(el: HTMLElement, vars: Record<string, string>): { update(v: Record<string, string>): void; destroy(): void } {
  let set = new Set<string>();
  const apply = (next: Record<string, string>) => {
    for (const name of set) if (!(name in next)) el.style.removeProperty(name);
    for (const [name, value] of Object.entries(next)) el.style.setProperty(name, value);
    set = new Set(Object.keys(next));
  };
  apply(vars);
  return {
    update: apply,
    destroy() {
      for (const name of set) el.style.removeProperty(name);
    },
  };
}
