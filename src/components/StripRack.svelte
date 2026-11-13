<script lang="ts">
  import { tick } from "svelte";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { logicalWindowSize, outerMargins, setUiZoom } from "../lib/window";
  import { MINI_ZOOM_STEPS, MIN_ZOOM, ZOOM_STEPS, fitZoom, rackMinWidth, shouldCompact } from "../lib/utils/fit";
  import { busAddItems } from "../lib/utils/buses";
  import { barExtras } from "../lib/utils/barAlign";
  import { reorder } from "../lib/utils/reorder";
  import { openMenu, type MenuItem } from "../lib/state/ui.svelte";
  import type { BusState, RackGroup, StripState } from "../lib/types";
  import InputStrip from "./InputStrip.svelte";
  import BusStrip from "./BusStrip.svelte";

  const GROUPS: Record<RackGroup, { title: string; aria: string }> = {
    hardware: { title: "Hardware", aria: "Hardware inputs" },
    virtual: { title: "Virtual", aria: "Virtual inputs" },
    buses: { title: "Buses", aria: "Buses" },
  };

  // The rack as arranged: sections, and the columns inside each, in the order
  // the user dragged them to (engine order is only the default — see utils/order).
  // Buses start as A1 A2 A3 B1 B2 B3, though the engine appends A1 A2 B1 B2 A3 B3.
  let view = $derived(mixer.view);
  let stripById = $derived(new Map(mixer.strips.map((s) => [s.id, s])));
  let busById = $derived(new Map(mixer.buses.map((b) => [b.id, b])));
  const present = <T,>(items: Array<T | undefined>): T[] => items.filter((x): x is T => x !== undefined);
  let inputs = $derived<Record<"hardware" | "virtual", StripState[]>>({
    hardware: present(view.hardware.map((id) => stripById.get(id))),
    virtual: present(view.virtual.map((id) => stripById.get(id))),
  });
  let buses = $derived<BusState[]>(present(view.buses.map((id) => busById.get(id))));
  // Extra width is shared among the columns that are open: a minimized one keeps
  // its thin tab (and a section of nothing but tabs does not grow at all).
  let counts = $derived({
    hardware: inputs.hardware.filter((s) => !mixer.isFolded({ strip: s.id })).length,
    virtual: inputs.virtual.filter((s) => !mixer.isFolded({ strip: s.id })).length,
    buses: buses.filter((b) => !mixer.isFolded({ bus: b.id })).length,
  });
  /** Changes whenever a column is minimized or restored (the natural size changes with it). */
  let folds = $derived(`${mixer.order.foldedStrips?.join(",")}|${mixer.order.foldedBuses?.join(",")}`);

  /** Columns run left to right in the full layout, top to bottom in Mini mode. */
  const axis = (): "x" | "y" => (mixer.miniMode ? "y" : "x");

  let rack = $state(undefined as unknown as HTMLElement);

  // Right-click on a group's heading or empty space: the same "add" options
  // as a strip's name menu. Parts of a strip with their own menu (name,
  // fader, knobs, routing buttons) already handled the event — skip those.
  function inputMenu(e: MouseEvent) {
    if (e.defaultPrevented) return;
    openMenu(
      e,
      [
        { label: "Add hardware input", action: () => mixer.addStrip("hardware") },
        { label: "Add virtual input", action: () => mixer.addStrip("virtual") },
        { label: "Add virtual mini input", action: () => mixer.addStrip("virtual", true) },
      ],
      "Inputs",
    );
  }
  function busMenu(e: MouseEvent) {
    if (e.defaultPrevented) return;
    const items: MenuItem[] = busAddItems(
      mixer.buses.map((b) => b.id),
      { addPair: () => mixer.addBusPair(), addBus: (b) => mixer.addBus(b) },
    );
    if (items.length) openMenu(e, items, "Buses");
    else e.preventDefault();
  }

  // The window is resizable. Above the strips' natural size they stretch to
  // fill it; below it the whole UI zooms out so every strip stays visible —
  // never any scrolling. `need` is the natural size at zoom 1 (CSS px, which
  // zoom doesn't change), re-measured only when the strip population changes.
  let need = { width: 0, height: 0 };
  /** Strip-height need with the faders shortened (see `.rack.compact`). */
  let needCompactH = 0;
  /** Height is the tight dimension: shorten the faders before zooming. */
  let compact = $state(false);
  /** Per-group minimum width, applied as each group's min-width so layout and
   *  fit agree on one number. Keyed by section, so moving one doesn't mix them up. */
  let groupMin = $state<Record<RackGroup, number>>({ hardware: 0, virtual: 0, buses: 0 });

  /** Mini mode: groups stacked, each strip a row. The natural size is the
   *  rack laid out at its min-content width with rows at natural height. */
  function measureMini() {
    const prev: [string, string, string] = [rack.style.flex, rack.style.width, rack.style.height];
    rack.style.flex = "none";
    rack.style.width = "min-content";
    rack.style.height = "auto";
    // The width to the fraction (offsetWidth rounds): a zoom fitted to a
    // rounded-down width runs the rows a fraction of a pixel past the window,
    // and the overflow check then shrinks them away from its side.
    const scale = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--ui-zoom")) || 1;
    const w = rack.getBoundingClientRect().width / scale;
    const h = rack.offsetHeight;
    [rack.style.flex, rack.style.width, rack.style.height] = prev;
    const topbar = document.querySelector<HTMLElement>(".topbar")?.offsetHeight ?? 0;
    groupMin = { hardware: 0, virtual: 0, buses: 0 };
    need = { width: Math.ceil(w * MINI_ZOOM_STEPS) / MINI_ZOOM_STEPS, height: Math.ceil(topbar + h) };
    needCompactH = need.height; // rows have no tall faders to shorten
  }

  function measure() {
    if (mixer.miniMode) return measureMini();
    const groups = Array.from(rack.querySelectorAll<HTMLElement>(".group"));
    if (groups.length === 0) return;
    const px = (v: string) => parseFloat(v) || 0;
    const rs = getComputedStyle(rack);
    const stripGap = px(getComputedStyle(groups[0]!.querySelector(".striprow")!).columnGap);
    const groupGap = px(getComputedStyle(groups[0]!).rowGap);
    // Computed, not measured: flex intrinsic sizes follow the strips' current
    // (stretched) widths, which would feed back into the floor.
    const measures = groups.map((g) => ({
      strips: Array.from(g.querySelectorAll<HTMLElement>(".strip")).map((s) => px(getComputedStyle(s).minWidth)),
      label: labelWidth(g.querySelector<HTMLElement>(".grouplabel")!),
    }));
    const mins = measures.map((m) => rackMinWidth([m], stripGap, 0, 0));
    groupMin = Object.fromEntries(groups.map((g, i) => [g.dataset.group, mins[i]])) as Record<RackGroup, number>;
    const width = rackMinWidth(measures, stripGap, px(rs.columnGap), px(rs.paddingLeft));
    // Tallest strip at its intrinsic minimum (faders at minimum travel), in
    // both normal and compact form. offsetHeight is layout px (zoom-free).
    const tallest = (asCompact: boolean) => {
      const was = rack.classList.contains("compact");
      rack.classList.toggle("compact", asCompact);
      let h = 0;
      for (const s of rack.querySelectorAll<HTMLElement>(".strip")) {
        const prev = s.style.height;
        s.style.height = "min-content";
        h = Math.max(h, s.offsetHeight);
        s.style.height = prev;
      }
      rack.classList.toggle("compact", was);
      return h;
    };
    const label = groups[0]!.querySelector<HTMLElement>(".grouplabel")!.offsetHeight;
    const topbar = document.querySelector<HTMLElement>(".topbar")?.offsetHeight ?? 0;
    const chrome = topbar + px(rs.paddingTop) + px(rs.paddingBottom) + label + groupGap;
    need = { width: Math.ceil(width), height: Math.ceil(chrome + tallest(false)) };
    needCompactH = Math.ceil(chrome + tallest(true));
  }

  /** A group label's text width (the label itself stretches to its group). */
  function labelWidth(el: HTMLElement): number {
    const prev = el.style.width;
    el.style.width = "max-content";
    const w = el.offsetWidth;
    el.style.width = prev;
    return w;
  }

  let fitQueued = false;
  function refit() {
    if (fitQueued) return;
    fitQueued = true;
    // A timer, not rAF: rAF is paused while the window is hidden/minimized,
    // and the fit must still be right when it is shown again.
    setTimeout(async () => {
      fitQueued = false;
      if (!need.width) return;
      const have = await logicalWindowSize();
      // Compact when the UI is shrunk substantially, or height is what binds.
      compact = !mixer.miniMode && needCompactH > 0 && shouldCompact(have.width, have.height, need.width, need.height);
      const h = compact ? needCompactH : need.height;
      const steps = mixer.miniMode ? MINI_ZOOM_STEPS : ZOOM_STEPS;
      let z = fitZoom(have.width, have.height, need.width, h, steps);
      await setUiZoom(z);
      // The measured need can fall short: a strip's knob row scales with its
      // width, and zooming out widens every strip, so the zoomed layout comes
      // out taller than measured (by ~20 px in WebKitGTK,
      // which pushed the M/S row off the bottom). Check the real result and
      // shrink until it fits.
      for (let i = 0; i < 5; i++) {
        const over = overflow(z);
        if (over <= 1) break;
        z = Math.max(MIN_ZOOM, Math.min(z - 1 / steps, Math.floor((z / over) * steps) / steps));
        await setUiZoom(z);
      }
    }, 0);
  }

  /** How far the laid-out strips run past the window: >1 means they overflow
   *  by that factor. Reading rects forces the layout for the zoom just set. */
  function overflow(z: number): number {
    const pad = (parseFloat(getComputedStyle(rack).paddingBottom) || 0) * z;
    let bottom = 0;
    let right = 0;
    for (const s of rack.querySelectorAll<HTMLElement>(".strip")) {
      const r = s.getBoundingClientRect();
      bottom = Math.max(bottom, r.bottom);
      right = Math.max(right, r.right);
    }
    // The mixer area's far edges, as `logicalWindowSize` reports them (chapter 50 §3.6):
    // the cards end inside the mixer, never in the outer margin.
    // Up to 1 px into the rack's padding is no overflow: the window's inner
    // size is whole pixels while the true one may be a fraction less (scaled
    // displays), and shrinking for that left the Mini rows' right ends a few
    // pixels off the window's side (owner request, 2026-11-12).
    const m = outerMargins();
    return Math.max((bottom - 1) / (window.innerHeight - m.bottom - pad), (right - 1) / (window.innerWidth - m.right - pad));
  }
  function remeasure() {
    if (!rack) return;
    measure();
    refit();
    alignBars();
  }

  /** Easy route: line up the bar above the knobs on every card (utils/barAlign). */
  function alignBars() {
    if (!rack) return;
    const cards = [...rack.querySelectorAll<HTMLElement>(".strip.card")];
    for (const c of cards) c.style.removeProperty("--bar-extra");
    if (!prefs.easyRoute.on || mixer.miniMode) return;
    // Sub-pixel, in layout px (the zoom root may be scaled).
    const below = cards.map((c) => {
      const bar = c.querySelector<HTMLElement>(":scope > .sep");
      if (!bar) return 0;
      const r = c.getBoundingClientRect();
      const k = c.offsetHeight > 0 ? r.height / c.offsetHeight : 1;
      return (r.bottom - bar.getBoundingClientRect().top) / (k || 1);
    });
    barExtras(below).forEach((x, i) => x > 0 && cards[i]!.style.setProperty("--bar-extra", `${x}px`));
  }
  // Knob sizes follow the strips' widths, so check again whenever the rack resizes.
  $effect(() => {
    if (!rack || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(() => alignBars());
    watch.observe(rack);
    return () => watch.disconnect();
  });

  $effect(() => {
    void mixer.strips.length;
    void mixer.buses.length;
    void mixer.miniMode;
    void folds;
    // Easy route swaps the routing and M/S buttons for one button.
    void prefs.easyRoute.on;
    void tick().then(remeasure);
  });
  // Web fonts change label widths and strip heights once they load.
  $effect(() => {
    void document.fonts?.ready.then(remeasure);
  });
</script>

<svelte:window onresize={refit} />

<!-- Sections are dragged by their heading. Columns (rows in Mini mode) are
     dragged by their top only — their name and the empty surface from their upper
     edge down to the top of the faders — and a minimized column, which has no
     faders, by any part of it: see utils/reorder. -->
<main
  class="rack"
  class:compact
  class:minimode={mixer.miniMode}
  bind:this={rack}
  use:reorder={{ item: ".group", handle: ".grouplabel", axis, onmove: (from, to) => mixer.moveColumn("groups", from, to) }}
>
  {#each view.groups as g (g)}
    <section
      class="group"
      class:busgroup={g === "buses"}
      data-group={g}
      style:flex-grow={counts[g]}
      style:min-width="{groupMin[g]}px"
      oncontextmenu={g === "buses" ? busMenu : inputMenu}
      role="group"
      aria-label={GROUPS[g].aria}
    >
      <div class="grouplabel" title="Drag to move this section">{GROUPS[g].title}</div>
      <div
        class="striprow"
        use:reorder={{ item: ".strip", above: "[data-faders]", axis, onmove: (from, to) => mixer.moveColumn(g, from, to) }}
      >
        {#if g === "buses"}
          {#each buses as bus (bus.id)}
            <BusStrip {bus} />
          {/each}
        {:else}
          {#each inputs[g] as strip (strip.id)}
            <InputStrip {strip} />
          {/each}
        {/if}
      </div>
    </section>
  {/each}
</main>

<style>
  .rack {
    flex: 1 1 auto;
    min-height: 0;
    display: flex;
    /* Tight by design, and even: the same small gap between every column,
       between groups and at the bezel. */
    gap: var(--col-gap);
    padding: var(--col-gap);
    align-items: stretch;
    /* Never scrolls: below the natural size the UI zooms to fit instead. */
    overflow: hidden;
  }
  /* Short windows: faders give up a little travel before the whole UI has
     to zoom out. */
  .rack.compact {
    --fader-h: 140px;
  }
  .group {
    display: flex;
    flex-direction: column;
    gap: 8px;
    /* flex-grow (inline) = strip count, so extra width is shared evenly per
       strip; min-width (inline) = the computed minimum the fit zoom uses.
       Basis 0: never start from max-content (long device names). */
    flex-shrink: 0;
    flex-basis: 0;
    /* No paint containment: it clipped open dropdowns at the group's edge. */
    contain: layout style;
  }
  /* Mini mode: Hardware, Virtual and Buses stacked top to bottom, each
     strip a full-width row (InputStrip/BusStrip .row); extra height is
     shared by the rows. */
  .rack.minimode {
    flex-direction: column;
  }
  .rack.minimode .group {
    min-width: 0 !important;
    flex-basis: auto;
  }
  .rack.minimode .striprow {
    flex-direction: column;
  }
  /* The group title nestles into its first row instead of taking a line
     above it: a tab hanging down from that row's top edge, like an upside-
     down file-folder tab. The first row makes room under it, so the space
     between any two rows — in a group or across groups — is --col-gap. */
  .rack.minimode .group {
    position: relative;
    gap: 0;
  }
  .rack.minimode .grouplabel {
    position: absolute;
    top: 1px;
    left: 10px;
    height: var(--row-tab-h);
    z-index: 1;
    padding: 0 8px;
    display: flex;
    align-items: center;
    font-size: 9px;
    letter-spacing: 0.12em;
    color: var(--text-2);
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-top: none;
    border-radius: 0 0 4px 4px;
    /* The tab is the section's drag handle; the first row leaves room under it. */
  }
  .rack.minimode .striprow > :global(.strip.row:first-child) {
    padding-top: calc(var(--row-tab-h) + var(--btn-gap));
  }
  /* ...and a minimized first row, which is only a thin bar, grows by the same
     amount so its name sits under the section tab rather than behind it. */
  .rack.minimode .striprow > :global(.strip.folded.row:first-child) {
    flex-basis: calc(var(--fold-h) + var(--row-tab-h) + var(--btn-gap));
    height: calc(var(--fold-h) + var(--row-tab-h) + var(--btn-gap));
  }

  /* Full mode: a divider in the gap after each group's last column, before
     the next group's heading. */
  .rack:not(.minimode) .group:not(:last-child)::after {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    right: calc(var(--col-gap) / -2 - 0.5px);
    width: 1px;
    background: var(--border-1);
    pointer-events: none;
  }
  .rack:not(.minimode) .group {
    position: relative;
  }
  .grouplabel {
    display: flex;
    align-items: center;
    gap: 8px;
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.2em;
    text-shadow: 0 0 5px color-mix(in srgb, var(--neon-glow) 75%, transparent);
    text-transform: uppercase;
    white-space: nowrap;
    color: var(--neon);
    padding-left: 2px;
    cursor: grab;
  }
  /* The rule after the label, to the group's right edge (chapter 50 §3.1;
     chapter 60 §7.9): decorative, it takes no press and no width of its own. */
  .grouplabel::after {
    content: "";
    flex: 1 1 0;
    min-width: 0;
    height: 1px;
    background: var(--border-1);
    pointer-events: none;
  }
  .grouplabel:hover {
    color: var(--text-1);
  }
  /* Columns (rows, in Mini mode) are picked up by their name and the empty
     surface above their faders: utils/reorder marks the column under the pointer
     `grabbable` only while the pointer is in that part. The things with a job of
     their own keep their own cursors, and a minimized column keeps its pointer
     (a click brings it back). */
  .striprow > :global(.strip.grabbable:not(.folded)),
  .striprow > :global(.strip.grabbable:not(.folded) .name) {
    cursor: grab;
  }
  /* A dragged column or section floats above its neighbours as they slide aside. */
  :global(.reorder-lifted) {
    z-index: 30;
    filter: drop-shadow(0 8px 14px rgba(0, 0, 0, 0.55));
  }
  :global(body.reordering),
  :global(body.reordering *) {
    cursor: grabbing !important;
  }
  .striprow {
    display: flex;
    align-items: stretch;
    gap: var(--col-gap);
    flex: 1 1 auto;
  }
</style>
