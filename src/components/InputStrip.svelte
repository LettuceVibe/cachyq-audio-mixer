<script lang="ts">
  /** One input column (chapter 50 §3.2, §3.4; chapter 10 §5): a card in the
   *  full layout, a row in Mini mode, or the kept minimised tab. Its single
   *  root element is the column the rack reorders. */
  import { addStripItems, busAddMenuItems, busMenuFor } from "../lib/state/actions";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { openMenu, ui } from "../lib/state/ui.svelte";
  import { busRows, kindOf, pairOf, byBusOrder } from "../lib/utils/buses";
  import { cssVars } from "../lib/utils/cssVars";
  import { formatGain } from "../lib/utils/fader";
  import { columnKey, columnVars, stripDimmed } from "../lib/utils/looks";
  import { REMOVE_CONFIRM, joinGroups } from "../lib/utils/menus";
  import type { BusId, StripState } from "../lib/types";
  import ColumnHeader from "./ColumnHeader.svelte";
  import Fader from "./Fader.svelte";
  import FaderStack from "./FaderStack.svelte";
  import FoldedColumn from "./FoldedColumn.svelte";
  import KnobRow from "./KnobRow.svelte";
  import Meter from "./Meter.svelte";
  import Scale from "./Scale.svelte";

  let { strip }: { strip: StripState } = $props();

  const target = $derived({ strip: strip.id });
  /** Dimmed only when its chosen device is missing (chapter 10 §5.10). */
  const dim = $derived(stripDimmed(strip));
  const folded = $derived(mixer.isFolded({ strip: strip.id }));
  const vars = $derived(columnVars(prefs.theme, columnKey("strip", strip.label)));
  const meterKey = $derived(`s:${strip.id}`);
  const busIds = $derived(mixer.buses.map((b) => b.id));
  const rows = $derived(busRows(busIds));
  /** Mini rows: one line in pair order, A1 B1 A2 B2 … */
  const pairOrder = $derived(
    [...busIds].sort((a, b) => pairOf(a) - pairOf(b) || (kindOf(a) === "A" ? -1 : 1) || byBusOrder(a, b)),
  );

  const nameMenu = () =>
    joinGroups(addStripItems(), [
      { label: "Remove strip", danger: true, confirm: REMOVE_CONFIRM, action: () => void mixer.removeStrip(strip.id) },
    ]);

  const routed = (b: BusId) => !!strip.routes[b];
  function routeMenu(e: MouseEvent, b: BusId) {
    openMenu(e, busMenuFor(b), "Buses");
  }
  function gridMenu(e: MouseEvent) {
    if (e.defaultPrevented || e.target !== e.currentTarget) return;
    openMenu(e, busAddMenuItems(), "Buses");
  }
</script>

{#snippet route(b: BusId)}
  <button
    class="route"
    class:b={kindOf(b) === "B"}
    class:lit={routed(b)}
    aria-pressed={routed(b)}
    title="Send to {b}"
    onclick={() => mixer.setRoute(strip.id, b, !routed(b))}
    oncontextmenu={(e) => routeMenu(e, b)}>{b}</button
  >
{/snippet}

{#snippet muteSolo()}
  <button class="mute" class:lit={strip.mute} aria-pressed={strip.mute} title="Mute" onclick={() => mixer.setMute(target, !strip.mute)}
    >M</button
  >
  <button class="solo" class:lit={strip.solo} aria-pressed={strip.solo} title="Solo" onclick={() => mixer.setSolo(strip.id, !strip.solo)}
    >S</button
  >
{/snippet}

{#snippet easyButton()}
  <button class="easybtn" title="Open Easy route" onclick={() => (ui.easyRouteOpen = true)}><span>EASY ROUTE</span></button>
{/snippet}

{#if folded}
  <FoldedColumn label={strip.label} offline={dim} onrestore={() => mixer.setFolded({ strip: strip.id }, false)} />
{:else if mixer.miniMode}
  <div class="strip row input" class:offline={dim} use:cssVars={vars}>
    <ColumnHeader {target} label={strip.label} part="tab" onreset={() => void mixer.resetStrip(strip.id)} more={nameMenu} />
    <div class="rowbody" data-faders>
      <div class="fadercol">
        <div class="titleline" class:easyline={prefs.easyRoute.on}>
          <ColumnHeader {target} label={strip.label} part="line" />
          {#if prefs.easyRoute.on}
            <!-- Easy route: the knob cluster sits beside EASY ROUTE, the two
                 lifted to 2 px under the row's top (owner requests, 2026-11-12). -->
            <div class="rowtools">
              <div class="lifted">
                <div class="rowbtns">{@render easyButton()}</div>
                <div class="rowknobs"><KnobRow {strip} mini /></div>
              </div>
            </div>
          {:else}
            <div class="rowbtns">
              {#each pairOrder as b (b)}{@render route(b)}{/each}
              {@render muteSolo()}
            </div>
          {/if}
        </div>
        <FaderStack {target} title={strip.mini ? "MAIN" : "GAIN"} gainDb={strip.gainDb} {meterKey} apps={strip.mini} />
      </div>
      {#if !prefs.easyRoute.on}<div class="knobcol"><KnobRow {strip} mini /></div>{/if}
    </div>
  </div>
{:else}
  <div class="strip card input" class:offline={dim} use:cssVars={vars}>
    <ColumnHeader {target} label={strip.label} onreset={() => void mixer.resetStrip(strip.id)} more={nameMenu} />
    {#if strip.mini}
      <div class="ministack"><FaderStack {target} title="MAIN" gainDb={strip.gainDb} {meterKey} apps /></div>
    {:else}
      <div class="faderarea">
        <Meter key={meterKey} />
        <Scale />
        <Fader value={strip.gainDb} onchange={(db) => mixer.setGain(target, db)} oncommit={() => mixer.endGainDrag(target)} />
      </div>
      <div class="readout">{formatGain(strip.gainDb)}</div>
    {/if}
    <div class="sep"></div>
    <div class="knobs"><KnobRow {strip} /></div>
    <div class="sep"></div>
    {#if prefs.easyRoute.on}
      <div class="ms">{@render easyButton()}</div>
    {:else}
      <div class="routing" oncontextmenu={gridMenu} role="group" aria-label="Routing">
        {#each rows as r (r.n)}
          <div class="pairrow" class:single={!r.a || !r.b}>
            {#if r.a}{@render route(r.a)}{/if}
            {#if r.b}{@render route(r.b)}{/if}
          </div>
        {/each}
      </div>
      <div class="ms">{@render muteSolo()}</div>
    {/if}
  </div>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    flex: 1 1 0;
    min-width: var(--input-col-w);
    padding: 8px;
    background: linear-gradient(to top, color-mix(in srgb, var(--haze) 55%, transparent), transparent 22%), var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 5px;
    box-shadow: inset 0 1px 0 var(--hl-top), 0 0 6px color-mix(in srgb, var(--panel-glow) 35%, transparent);
    container-type: inline-size;
    contain: layout style;
    position: relative;
  }
  .offline {
    opacity: 0.45;
  }
  .faderarea {
    display: flex;
    justify-content: center;
    gap: 5px;
    flex: 1 1 auto;
    padding-top: 8px;
    min-height: calc(var(--fader-h) + 8px);
  }
  .ministack {
    flex: 1 1 auto;
    min-height: 0;
  }
  .readout {
    margin-top: -2px;
    text-align: center;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 11px;
    letter-spacing: 0.02em;
    color: var(--text-1);
  }
  .sep {
    flex: none;
    height: 1px;
    margin: 0 -8px;
    background: var(--border-0);
  }
  /* The lower block: one evenly spaced grid whose margin to the card edge
     equals its inner gaps (chapter 50 §3.2). */
  .knobs {
    margin: -6px -8px;
  }
  .routing {
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
    margin: -6px calc(var(--btn-gap) - 8px) 0;
  }
  .pairrow {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--btn-gap);
  }
  .pairrow.single {
    grid-template-columns: calc(50% - var(--btn-gap) / 2);
    justify-content: center;
  }
  .ms {
    display: flex;
    gap: var(--btn-gap);
    margin: -6px calc(var(--btn-gap) - 8px) calc(var(--btn-gap) - 8px);
    /* Easy route: room that lines the bar above the knobs up with the buses',
       split above and below so the button stays centred in its section
       (4 px either side before the extra). */
    margin-top: calc(-6px + var(--bar-extra, 0px) / 2);
    margin-bottom: calc(var(--btn-gap) - 8px + var(--bar-extra, 0px) / 2);
  }
  .ms button {
    flex: 1 1 0;
  }

  /* Easy route on: one button in place of the routing and M/S plates. */
  .easybtn {
    flex: 1 1 auto;
    height: 26px;
    min-width: 0;
    padding: 0 4px;
    /* Unlit like the buses' M (owner request, 2026-11-12). */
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
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .easybtn:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  /* Mini: 20 % smaller than its first size (87 × 34 px, 10 px text), then
     turned on its side and made the size of COLOR, with COLOR's lettering
     (owner requests, 2026-11-12). */
  .rowbtns .easybtn {
    width: calc(13 * var(--cluster-u));
    height: calc(44 * var(--cluster-u));
    padding: 0;
    font-size: 8.5px;
    letter-spacing: 0.08em;
    line-height: 1;
  }
  .rowbtns .easybtn span {
    display: inline-block;
    writing-mode: vertical-rl;
    transform: rotate(180deg);
  }
  /* Plates for routing, M and S (chapter 50 §4.8). */
  .route,
  .mute,
  .solo {
    height: 22px;
    min-width: 0;
    padding: 0;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 10px;
    letter-spacing: 0.06em;
    color: var(--text-3);
    overflow: hidden;
  }
  .route:hover,
  .mute:hover,
  .solo:hover {
    background: var(--bg-4);
    color: var(--text-2);
  }
  .route.lit {
    --lit: var(--btn-a, var(--look-lit));
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
  }
  .route.b.lit {
    --lit: var(--btn-b, var(--look-lit));
  }
  /* M and S light like A and B: the lit-routing recipe, no ink (chapter 50 §1.5, §4.8). */
  .mute.lit,
  .solo.lit {
    background: color-mix(in srgb, var(--lit) 14%, transparent);
    color: var(--lit);
    border-color: var(--lit);
  }
  .mute.lit {
    --lit: var(--btn-mute, var(--look-lit));
  }
  .solo.lit {
    --lit: var(--btn-solo, var(--look-lit));
  }
  /* The DIM control darkens every lit button (chapter 50 §6.5). */
  .route.lit,
  .mute.lit,
  .solo.lit {
    filter: brightness(var(--dim-factor, 1));
  }

  /* Mini rows (chapter 50 §3.4): the row tab on top, the row body under it.
     No top padding, so the tab hangs from the card's edge; set with a selector
     no stronger than one class, so the rack's padding on a group's first row
     still wins (chapter 60 §6.1). */
  .row {
    position: relative;
    /* The Mini cluster's width and unit; EASY ROUTE shares the unit. */
    --cluster-w: calc(var(--mini-knobs-w) + 24px);
    --cluster-u: calc((var(--cluster-w) - 3px) / 99);
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
    flex: 1 0 auto;
    background: var(--bg-2);
    border: 1px solid var(--border-0);
    border-radius: 4px;
    box-shadow: inset 0 1px 0 var(--hl-top);
  }
  :where(.row) {
    padding: 0 8px var(--btn-gap);
  }
  .rowbody {
    display: flex;
    align-items: center;
    gap: var(--mini-gap);
    flex: 1 1 auto;
  }
  .fadercol {
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
    flex: 1 0 auto;
    min-width: var(--mini-fader-min);
  }
  .titleline {
    display: flex;
    align-items: center;
    gap: var(--mini-gap);
  }
  /* Mini (owner request, 2026-11-12): the row's name and its dropdown may come
     together before anything shrinks. The top line rises by the name tab and
     the gap under it into the band beside the tab (its knobs and buttons lie
     right of the tab), bottom-aligned; the dropdown sits just under the tab.
     With room to spare the row centres its body as before, so the gap only
     closes, to nothing, once the window is too short for more. */
  .titleline {
    align-items: flex-end;
    margin-top: calc(-1 * (var(--row-name-tab-h) + var(--btn-gap)));
  }
  .titleline > :global(.header.inline) {
    align-self: flex-start;
    margin-top: var(--row-name-tab-h);
  }
  /* Risen over the name tab, the line's own box would take the tab's clicks
     (its minimize and reset); only what is drawn in it takes them. */
  .titleline {
    pointer-events: none;
  }
  .titleline > :global(*) {
    pointer-events: auto;
  }
  .rowbtns {
    display: flex;
    gap: var(--btn-gap);
    flex-wrap: nowrap;
  }
  .rowbtns button {
    width: var(--row-btn-w);
    height: var(--row-btn-h);
    flex: none;
  }
  /* The cluster takes the room EASY ROUTE gave up and comes to 1 px from it;
     COLOR, GATE, COMP and EQ/DYN grow together (one unit, --u) until each is
     1 px from the next (owner request, 2026-11-12). Its 99 units and three
     1 px gaps fill the width. */
  .rowknobs {
    /* As wide as when EASY ROUTE lay flat (70 px): the turn left it as it was. */
    flex: none;
    width: var(--cluster-w);
  }
  /* Easy route in Mini: EASY ROUTE and the cluster hang 2 px under the row's
     top edge, wherever the row centres the rest (owner request, 2026-11-12).
     .rowtools keeps their width in the line, so the row narrows and the zoom
     starts as before, and keeps the row tall enough for them; .lifted is
     placed from the row (top) and from .rowtools (left, its static place). */
  .rowtools {
    flex: none;
    align-self: flex-start;
    width: calc(13 * var(--cluster-u) + 1px + var(--cluster-w));
    height: calc(2px + 44 * var(--cluster-u));
  }
  /* A section's first row starts its line lower, under the section tab (the
     rack's padding there), while the two still hang from the row's top. */
  :global(.striprow) > .row:first-child .rowtools {
    height: calc(2px + 44 * var(--cluster-u) - var(--row-tab-h) - var(--btn-gap));
  }
  .lifted {
    position: absolute;
    top: 2px;
    display: flex;
    align-items: flex-start;
    gap: 1px;
  }
  .rowknobs :global(.knobrow) {
    --u: var(--cluster-u);
    column-gap: 1px;
    justify-content: start;
  }
  .rowknobs :global(.pair) {
    gap: 1px;
  }
  /* Easy route in Mini (owner requests, 2026-11-12): nothing shrinks until
     EQ and DYN are 3 px from the row's wall (its border). DYN sits at the
     cluster's right end, and the top line reaches into the row's 8 px right
     padding up to 3 px inside the border, so the row's narrowest width (where
     the zoom starts) leaves 3 px between DYN and the wall. Past that the zoom
     keeps it there (StripRack: fine steps in Mini). */
  .easyline {
    margin-right: -5px;
  }
  .knobcol {
    flex: none;
    width: var(--mini-knobs-w);
    display: flex;
    flex-direction: column;
    gap: var(--btn-gap);
  }
</style>
