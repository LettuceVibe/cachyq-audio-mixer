<script lang="ts">
  /** Settings → Colors…: one colour for every lit button (A / B routing, M,
   *  S, DYN, EQ, COLOR together) and the knobs, on one tab, and the 75 lights of every level meter — each light
   *  paintable on its own, or the lot set by a pattern. The menu left of the
   *  tabs picks what is being coloured: every column, or one column on its own
   *  (which then follows "All columns" in whatever it does not set itself).
   *  Changes show live everywhere and are saved for every profile (ui.toml).
   *  The panel reopens on the tab, swatch, column and meter brushes it was
   *  left with. */
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { ui } from "../lib/state/ui.svelte";
  import ColorPicker from "./ColorPicker.svelte";
  import LedStrip from "./LedStrip.svelte";
  import LedPreview from "./LedPreview.svelte";
  import Knob from "./Knob.svelte";
  import PopMenu from "./PopMenu.svelte";
  import {
    classicPalette,
    firePalette,
    gradientPalette,
    icePalette,
    normalizeHex,
    rainbowPalette,
    solidPalette,
    stripesPalette,
  } from "../lib/utils/led";
  import { COLOR_FIELDS, columnKey, hasLook, hasOwn, lookOf, lookVars, type ColorField } from "../lib/utils/looks";
  import { cssVars } from "../lib/utils/cssVars";
  import { mainColorOf, mainDimOf } from "../lib/utils/mainColor";
  import MainAppPreview from "./MainAppPreview.svelte";

  /** BUTTONS & KNOBS is one tab since 2026-11-12 (owner request). */
  type Tab = "buttons" | "meters" | "main";
  /** Which swatch the colour picker is editing. "buttons" is the one colour
   *  of every lit button (A, B, M, S, DYN, EQ, COLOR together). */
  type Target = "ring" | "pointer" | "bottom" | "top" | "buttons" | "main";

  /** The fields the one BUTTONS colour sets, all together. */
  const BUTTON_FIELDS: ColorField[] = ["buttonA", "buttonB", "buttonMute", "buttonSolo", "buttonDyn", "buttonEq", "buttonColor"];

  const TABS: Array<{ tab: Tab; label: string }> = [
    { tab: "buttons", label: "BUTTONS & KNOBS" },
    { tab: "meters", label: "METERS" },
    { tab: "main", label: "MAIN APP" },
  ];
  const SWATCHES: Record<Tab, Array<{ t: Target; label: string }>> = {
    buttons: [
      { t: "buttons", label: "BUTTONS" },
      { t: "ring", label: "KNOB RING" },
      { t: "pointer", label: "KNOB POINTER" },
    ],
    meters: [
      { t: "bottom", label: "BOTTOM" },
      { t: "top", label: "TOP" },
    ],
    // The one app-wide colour the whole look is worked out from (chapter 50 §1.9).
    main: [{ t: "main", label: "MAIN APP" }],
  };
  /** The theme field behind each swatch (the meter brushes are tools, not colours of the mixer). */
  const FIELD: Partial<Record<Target, ColorField>> = {
    ring: "knobColor",
    pointer: "knobPointer",
  };
  const tabOf = (t: Target): Tab => (Object.keys(SWATCHES) as Tab[]).find((k) => SWATCHES[k].some((s) => s.t === t))!;
  const labelOf = (t: Target) => SWATCHES[tabOf(t)].find((s) => s.t === t)!.label;

  // ---- where the panel was left (ui.colorsNav) -------------------------------
  const nav = ui.colorsNav;
  // A panel left on the old KNOBS tab reopens on BUTTONS & KNOBS.
  const startTab: Tab = nav.tab === "knobs" ? "buttons" : nav.tab;
  let tab = $state<Tab>(startTab);
  let target = $state<Target>(SWATCHES[startTab].some((s) => s.t === nav.target) ? (nav.target as Target) : SWATCHES[startTab][0]!.t);
  /** The column being coloured; null = all of them. */
  let column = $state<string | null>(nav.column);
  $effect(() => {
    ui.colorsNav = { tab, target, column };
  });

  /** BOTTOM paints; TOP is the far end of gradients and stripes. Remembered in ui.toml. */
  const STOCK_BOTTOM = "#00BA69";
  const STOCK_TOP = "#8D00B8";
  let brushBottom = $state(prefs.theme.meterBottom ?? STOCK_BOTTOM);
  let brushTop = $state(prefs.theme.meterTop ?? STOCK_TOP);
  $effect(() => prefs.setBrushes(brushBottom, brushTop));

  // ---- the columns ---------------------------------------------------------
  interface ColumnItem {
    key: string;
    label: string;
  }
  let columns = $derived.by(() => {
    const seen = new Set<string>();
    const list = (items: ColumnItem[]) => items.filter((c) => !seen.has(c.key) && seen.add(c.key));
    const v = mixer.view;
    const strip = (id: number) => mixer.strip(id);
    const inputs = list(
      [...v.hardware, ...v.virtual]
        .map(strip)
        .filter((s) => s !== undefined)
        .map((s) => ({ key: columnKey("strip", s.label), label: s.label })),
    );
    const buses = list(
      v.buses
        .map((id) => mixer.bus(id))
        .filter((b) => b !== undefined)
        .map((b) => ({ key: columnKey("bus", b.label), label: b.label })),
    );
    return { inputs, buses };
  });
  // A column that is gone (removed, renamed, another profile) leaves "All columns" chosen.
  $effect(() => {
    if (column !== null && ![...columns.inputs, ...columns.buses].some((c) => c.key === column)) column = null;
  });
  let columnName = $derived(
    column === null
      ? "INDIVIDUAL SLIDERS"
      : ([...columns.inputs, ...columns.buses].find((c) => c.key === column)?.label ?? "INDIVIDUAL SLIDERS"),
  );
  let columnOpen = $state(false);
  let copyOpen = $state(false);

  // ---- colours -------------------------------------------------------------
  // What everything looks like with nothing set.
  const css = getComputedStyle(document.documentElement);
  const read = (name: string, fallback: string) => normalizeHex(css.getPropertyValue(name)) ?? fallback;
  const lit = read("--look-lit", "#00BA69");
  const STOCK: Record<ColorField, string> = {
    knobColor: lit,
    knobPointer: read("--look-pointer", "#B4B4B4"),
    buttonA: lit,
    buttonB: lit,
    buttonMute: lit,
    buttonSolo: lit,
    buttonDyn: lit,
    buttonEq: lit,
    buttonColor: lit,
  };

  let look = $derived(lookOf(prefs.theme, column));
  /** The look in force for the column, as CSS variables, for the previews. */
  let previewVars = $derived(lookVars(look));
  let leds = $derived(prefs.ledsFor(column));

  function valueOf(t: Target): string {
    if (t === "bottom") return brushBottom;
    if (t === "top") return brushTop;
    if (t === "main") return mainColorOf(prefs.theme);
    if (t === "buttons") return look.buttonA ?? STOCK.buttonA;
    const f = FIELD[t]!;
    return look[f] ?? STOCK[f];
  }
  /** In a column: the swatch follows "All columns" (the column does not set it). */
  function inherited(t: Target): boolean {
    if (t === "buttons") return column !== null && BUTTON_FIELDS.every((f) => !hasOwn(prefs.theme, column!, f));
    const f = FIELD[t];
    return column !== null && f !== undefined && !hasOwn(prefs.theme, column, f);
  }
  let current = $derived(valueOf(target));

  function setTarget(t: Target, hex: string) {
    if (t === "bottom") brushBottom = hex;
    else if (t === "top") brushTop = hex;
    else if (t === "main") prefs.setMainColor(hex);
    else if (t === "buttons") prefs.setColors(column, BUTTON_FIELDS, hex);
    else prefs.setColor(column, FIELD[t]!, hex);
  }
  const edit = (hex: string) => setTarget(target, hex);

  function pickTab(t: Tab) {
    tab = t;
    target = SWATCHES[t][0]!.t;
  }

  /** The plate in every tab's tools row (chapter 50 §6.5): RESET with "All
   *  sliders" chosen unsets every app-wide colour of all three tabs, brushes
   *  included, in one change; USE ALL with a column chosen clears all ten
   *  fields of that column's look. Neither asks, and neither touches the tab,
   *  the swatch or the column chosen. */
  /** RESET (or USE ALL) asks first: the first click arms it, the second acts. */
  let resetArmed = $state(false);
  let resetTimer: ReturnType<typeof setTimeout> | undefined;
  function armReset() {
    if (!resetArmed) {
      resetArmed = true;
      clearTimeout(resetTimer);
      resetTimer = setTimeout(() => (resetArmed = false), 4000);
      return;
    }
    clearTimeout(resetTimer);
    resetArmed = false;
    reset();
  }
  // Another column chosen: start unarmed.
  $effect(() => {
    void column;
    resetArmed = false;
  });

  function reset() {
    if (column !== null) {
      prefs.reset(column, COLOR_FIELDS, true);
      return;
    }
    brushBottom = STOCK_BOTTOM;
    brushTop = STOCK_TOP;
    prefs.resetAllColors(STOCK_BOTTOM, STOCK_TOP);
  }
  const resetTitle = $derived(
    column !== null
      ? "Clear every color of this column and use the All sliders colors again"
      : "Reset all colors on every tab (buttons, knobs, meters and main app) to the defaults",
  );

  /** COPY: every other swatch, on every tab. */
  let copySources = $derived((Object.keys(SWATCHES) as Tab[]).flatMap((tb) => SWATCHES[tb].filter((s) => s.t !== target).map((s) => ({ tab: tb, ...s }))));
  function copyFrom(t: Target) {
    setTarget(target, valueOf(t));
    copyOpen = false;
  }

  // Knobs to try the colours on.
  let demo = $state([0.2, 0.55, 0.9]);
  const demoLabels = ["LOW", "MID", "HIGH"];
  // Buttons to try them on: lit to start with, click to toggle.
  let litDemo = $state<Record<string, boolean>>({ A1: true, B1: true, A2: false, B2: true, M: true, S: true, DYN: true, EQ: true, COLOR: true });

  const patterns: Array<{ label: string; title: string; make: () => string[] }> = [
    { label: "CLASSIC", title: "Green, amber and red, as the meters first came", make: () => classicPalette() },
    { label: "RAINBOW", title: "Blue when quiet through to red when loud", make: rainbowPalette },
    { label: "FIRE", title: "Embers to white-hot", make: firePalette },
    { label: "ICE", title: "Deep blue to white", make: icePalette },
    { label: "GRADIENT", title: "The bottom color at the quiet end blending to the top color at the loud end", make: () => gradientPalette(brushBottom, brushTop) },
    { label: "SOLID", title: "Every light in the bottom color", make: () => solidPalette(brushBottom) },
    { label: "STRIPES", title: "Blocks of five lights alternating bottom and top", make: () => stripesPalette(brushBottom, brushTop) },
  ];

  function close() {
    ui.colorsOpen = false;
  }
  function onkeydown(e: KeyboardEvent) {
    // Esc in an open menu closes only the menu.
    if (e.key === "Escape" && !columnOpen && !copyOpen) close();
  }
</script>

{#snippet swatch(t: Target, label: string)}
  <button
    class="sw"
    class:sel={target === t}
    class:inh={inherited(t)}
    aria-pressed={target === t}
    title={inherited(t) ? `Edit ${label.toLowerCase()} (now following All sliders)` : `Edit ${label.toLowerCase()}`}
    onclick={() => (target = t)}
  >
    <span class="chip" style:background={valueOf(t)}></span>
    <span class="swl">{label}</span>
    <span class="swh">{inherited(t) ? "ALL" : valueOf(t)}</span>
  </button>
{/snippet}

{#snippet tools()}
  <div class="tools">
    <PopMenu bind:open={copyOpen} align="right" width={190}>
      {#snippet trigger()}
        <button class="enbtn" class:active={copyOpen} title="Copy another swatch's color into {labelOf(target).toLowerCase()}" onclick={() => (copyOpen = !copyOpen)}>
          COPY ▾
        </button>
      {/snippet}
      <div class="mlabel">Copy into {labelOf(target)} from</div>
      {#each copySources as s, i (s.t)}
        {#if i > 0 && copySources[i - 1]!.tab !== s.tab}<div class="msep"></div>{/if}
        <button class="mi" role="menuitem" onclick={() => copyFrom(s.t)}>
          <span class="chip" style:background={valueOf(s.t)}></span>
          <span class="mtab">{TABS.find((t) => t.tab === s.tab)!.label}</span>
          <span class="mlbl">{s.label}</span>
          <span class="mhex">{valueOf(s.t)}</span>
        </button>
      {/each}
    </PopMenu>
    <button class="enbtn" class:armed={resetArmed} title={resetArmed ? "Are you sure? Click again to reset" : resetTitle} onclick={armReset}
      >{resetArmed ? "ARE YOU SURE?" : column !== null ? "USE ALL" : "RESET"}</button
    >
  </div>
{/snippet}

<svelte:window {onkeydown} />

<!-- scrim click closes; Esc handled on window -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="panel" role="dialog" aria-label="Colors">
    <header>
      <PopMenu bind:open={columnOpen} width={200}>
        {#snippet trigger()}
          <button class="enbtn colsel" class:own={column !== null} title="Which column these colors are for" onclick={() => (columnOpen = !columnOpen)}>
            <span class="colname">{columnName}</span> ▾
          </button>
        {/snippet}
        <button class="mi" class:selected={column === null} role="menuitemradio" aria-checked={column === null} onclick={() => ((column = null), (columnOpen = false))}>
          All sliders
        </button>
        {#each [{ title: "Inputs", items: columns.inputs }, { title: "Buses", items: columns.buses }] as group (group.title)}
          {#if group.items.length > 0}
            <div class="msep"></div>
            <div class="mlabel">{group.title}</div>
            {#each group.items as c (c.key)}
              <button class="mi" class:selected={column === c.key} role="menuitemradio" aria-checked={column === c.key} onclick={() => ((column = c.key), (columnOpen = false))}>
                <span class="mname">{c.label}</span>
                {#if hasLook(prefs.theme, c.key)}<span class="dot" title="Has colors of its own"></span>{/if}
              </button>
            {/each}
          {/if}
        {/each}
      </PopMenu>
      <div class="tabs" role="tablist">
        {#each TABS as t (t.tab)}
          <button class="enbtn" class:active={tab === t.tab} role="tab" aria-selected={tab === t.tab} onclick={() => pickTab(t.tab)}>{t.label}</button>
        {/each}
      </div>
      <button class="closebtn" title="Close" onclick={close}>
        <svg width="11" height="11" viewBox="0 0 12 12"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.25" /></svg>
      </button>
    </header>

    <!-- One dim for every colour the panel sets, on every tab: the lit
         buttons, the knobs, the meters and the main app look together. -->
    <label class="dimrow">
      <span class="dimlabel">DIM</span>
      <input type="range" min="0" max="100" step="1" value={Math.round(mainDimOf(prefs.theme) * 100)} oninput={(e) => prefs.setMainDim(Number(e.currentTarget.value) / 100)} />
      <span class="dimvalue">{Math.round(mainDimOf(prefs.theme) * 100)}%</span>
    </label>

    {#if tab === "buttons"}
      <section>
        <div class="sechead">
          <span class="secname">BUTTON & KNOB COLORS</span>
          {@render tools()}
        </div>
        <div class="knobrow">
          <ColorPicker value={current} onchange={edit} />
          <div class="side">
            <div class="swatches">
              {#each SWATCHES.buttons as s (s.t)}{@render swatch(s.t, s.label)}{/each}
            </div>
            <div class="demo buttons" use:cssVars={previewVars}>
              <div class="dgrid">
                {#each ["A1", "B1", "A2", "B2"] as id (id)}
                  <button class="dbtn route" class:b={id.startsWith("B")} class:active={litDemo[id]} onclick={() => (litDemo[id] = !litDemo[id])}>{id}</button>
                {/each}
                <button class="dbtn m" class:active={litDemo.M} onclick={() => (litDemo.M = !litDemo.M)}>M</button>
                <button class="dbtn s" class:active={litDemo.S} onclick={() => (litDemo.S = !litDemo.S)}>S</button>
                <button class="dbtn dyn" class:active={litDemo.DYN} onclick={() => (litDemo.DYN = !litDemo.DYN)}>DYN</button>
                <button class="dbtn eq" class:active={litDemo.EQ} onclick={() => (litDemo.EQ = !litDemo.EQ)}>EQ</button>
                <button class="dbtn color" class:active={litDemo.COLOR} onclick={() => (litDemo.COLOR = !litDemo.COLOR)}>COLOR</button>
              </div>
            </div>
            <div class="demo" use:cssVars={previewVars}>
              {#each demo as _, i (i)}
                <Knob
                  label={demoLabels[i]!}
                  min={0}
                  max={1}
                  value={demo[i]!}
                  defaultValue={0.5}
                  fmt={(v) => `${Math.round(v * 100)}%`}
                  onchange={(v) => (demo[i] = v)}
                />
              {/each}
            </div>
          </div>
        </div>
      </section>
    {:else if tab === "main"}
      <section>
        <div class="sechead">
          <span class="secname">MAIN APP COLOR</span>
          {@render tools()}
        </div>
        <div class="knobrow">
          <ColorPicker value={current} onchange={edit} />
          <div class="side">
            <div class="swatches">
              {#each SWATCHES.main as s (s.t)}{@render swatch(s.t, s.label)}{/each}
            </div>
            <div class="demo"><MainAppPreview color={current} dim={mainDimOf(prefs.theme)} /></div>
          </div>
        </div>
      </section>
    {:else}
      <section>
        <div class="sechead">
          <span class="secname">METER LIGHTS · 75{column !== null && !hasOwn(prefs.theme, column, "ledColors") ? " · FOLLOWING ALL" : ""}</span>
          {@render tools()}
        </div>
        <LedStrip colors={leds} brush={brushBottom} brushB={brushTop} onchange={(c) => prefs.setLeds(column, c)} onpick={(hex) => ((brushBottom = hex), (target = "bottom"))} />
        <div class="mgrid">
          <div class="pick">
            <div class="swatches row">
              {#each SWATCHES.meters as s (s.t)}{@render swatch(s.t, s.label)}{/each}
            </div>
            <ColorPicker value={current} onchange={edit} />
          </div>
          <div class="patterns">
            <span class="secname">PATTERNS</span>
            {#each patterns as p (p.label)}
              <button class="enbtn pat" title={p.title} onclick={() => prefs.setLeds(column, p.make())}>{p.label}</button>
            {/each}
          </div>
          <LedPreview colors={leds} />
        </div>
      </section>
    {/if}
  </div>
</div>

<style>
  .dimrow {
    display: flex;
    margin: 0 12px 8px;
    align-items: center;
    gap: 8px;
    font-family: var(--mono);
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .dimrow input {
    flex: 1 1 auto;
    min-width: 0;
    accent-color: var(--accent);
  }
  .dimrow .dimvalue {
    width: 32px;
    text-align: right;
    color: var(--text-1);
  }
  /* Chapter 50 §6.5; the frame is that of every floating panel (§4.11). */
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(10, 11, 13, 0.7);
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 500px;
    max-width: calc(100% - 16px);
    padding: 12px;
    background: var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 6px;
    box-shadow:
      inset 0 1px 0 var(--hl-top),
      0 8px 24px rgba(0, 0, 0, 0.6);
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .enbtn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    height: 22px;
    padding: 0 10px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--text-3);
    white-space: nowrap;
  }
  .enbtn:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .enbtn.armed {
    color: var(--mute);
    border-color: var(--mute);
    background: color-mix(in srgb, var(--mute) 14%, transparent);
  }
  .enbtn.active {
    background: var(--accent-glow);
    color: var(--accent);
    border-color: var(--accent);
  }
  .colsel {
    display: flex;
    align-items: center;
    gap: 4px;
    max-width: 170px;
    color: var(--text-2);
  }
  .colsel.own {
    color: var(--accent);
    border-color: var(--accent);
  }
  .colname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-transform: uppercase;
  }
  .tabs {
    display: flex;
    gap: 4px;
  }
  .closebtn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 24px;
    height: 22px;
    border-radius: 2px;
    color: var(--text-2);
  }
  .closebtn:hover {
    background: var(--mute);
    color: #fff;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .sechead {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }
  .secname {
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.08em;
    color: var(--text-2);
  }
  .patterns .secname {
    margin-bottom: 2px;
  }
  .tools {
    display: flex;
    gap: 4px;
  }
  .knobrow {
    display: flex;
    align-items: flex-start;
    gap: 14px;
  }
  .side {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .swatches {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .swatches.row {
    flex-direction: row;
  }
  .sw {
    flex: 1 1 auto;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 6px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
  }
  .sw:hover {
    background: var(--bg-4);
  }
  .sw.sel {
    border-color: var(--accent);
  }
  .sw.sel .swl {
    color: var(--accent);
  }
  .sw.inh .swh {
    letter-spacing: 0.08em;
  }
  .chip {
    flex: none;
    width: 14px;
    height: 14px;
    border-radius: 2px;
    border: 1px solid rgba(255, 255, 255, 0.25);
  }
  .swl {
    font-family: var(--mono);
    font-weight: 600;
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-2);
  }
  .swh {
    margin-left: auto;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    color: var(--text-3);
  }
  .demo {
    display: flex;
    justify-content: space-around;
    padding: 8px 0;
    background: var(--bg-1);
    border: 1px solid var(--border-0);
    border-radius: 2px;
  }
  .demo.buttons {
    padding: 10px;
  }
  .dgrid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--btn-gap, 4px);
    width: 120px;
  }
  .dbtn {
    height: 22px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .dbtn:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .dbtn.route.active {
    --lit: var(--btn-a, var(--look-lit));
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    border-color: var(--lit);
    color: var(--lit);
  }
  .dbtn.route.b.active {
    --lit: var(--btn-b, var(--look-lit));
  }
  /* M, S, DYN, EQ and COLOR: the lit-routing recipe with their own colours (chapter 50 §1.5, §6.5). */
  .dbtn.m.active,
  .dbtn.s.active,
  .dbtn.dyn.active,
  .dbtn.eq.active,
  .dbtn.color.active {
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    border-color: var(--lit);
    color: var(--lit);
  }
  .dbtn.m.active {
    --lit: var(--btn-mute, var(--look-lit));
  }
  .dbtn.s.active {
    --lit: var(--btn-solo, var(--look-lit));
  }
  .dbtn.dyn.active {
    --lit: var(--btn-dyn, var(--look-lit));
  }
  .dbtn.eq.active {
    --lit: var(--btn-eq, var(--look-lit));
  }
  .dbtn.color.active {
    --lit: var(--btn-color, var(--look-lit));
  }
  .dbtn.color {
    grid-column: 1 / -1;
  }
  .mgrid {
    display: grid;
    grid-template-columns: 168px 1fr auto;
    gap: 14px;
    align-items: start;
  }
  .pick {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .patterns {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .pat {
    justify-content: flex-start;
    padding: 0 8px;
  }
  .mtab {
    flex: none;
    width: 52px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    letter-spacing: 0.06em;
    color: var(--text-3);
  }
  .mlbl {
    font-family: var(--mono);
    font-weight: 600;
    font-size: 9px;
    letter-spacing: 0.08em;
  }
  .mhex {
    margin-left: auto;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    color: var(--text-3);
  }
  .mname {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    margin-left: auto;
    border-radius: 50%;
    background: var(--accent);
  }
</style>
