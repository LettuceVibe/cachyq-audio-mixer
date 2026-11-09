<script lang="ts">
  /** The EQ panel (chapter 50 §4.12; chapter 10 §9.3): the response graph
   *  with a handle per panel band, the band chips, and the presets menu.
   *  Every band edit switches the EQ on; RESET, + BAND and removing a band
   *  leave the on/off state alone. */
  import { tick } from "svelte";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { openMenu, ui, type MenuItem } from "../lib/state/ui.svelte";
  import { snapPx } from "../lib/utils/detent";
  import { EQ_FIRST_EXTRA, EQ_PANEL_DEFAULTS, userBandIndices } from "../lib/utils/eq";
  import { EQ_CANVAS, EQ_GRAPH_DB, curveSamples, freqForX, gainForY, xForFreq, yForGain } from "../lib/utils/eqCurve";
  import {
    addBand,
    bandChip,
    canAddBand,
    defaultQ,
    deleteSelected,
    dragBand,
    fixedBandsUnsorted,
    freqText,
    kindText,
    presetSaveLabel,
    removeBand,
    resetAllBands,
    resetBand,
    resetBandFreq,
    resetBandQ,
    sortFixedBands,
    wheelBand,
    zeroBandGain,
  } from "../lib/utils/eqPanel";
  import { PRESET_NAME_MAX, applyPanelBands, cleanName, findPreset, matchingPreset, suggestName } from "../lib/utils/eqPresets";
  import { clamp } from "../lib/utils/round";
  import { inTextField } from "../lib/utils/screen";
  import type { EqParams } from "../lib/types";
  import Panel from "./Panel.svelte";
  import PopMenu from "./PopMenu.svelte";

  let { strip: id }: { strip: number } = $props();

  const strip = $derived(mixer.strip(id));
  const eq = $derived(strip?.eq);
  const close = () => (ui.eqStrip = null);
  const copy = <T,>(v: T): T => JSON.parse(JSON.stringify(v)) as T;
  const setEq = (next: EqParams) => mixer.setEq(id, copy(next));

  const slots = $derived(eq ? userBandIndices(eq.bands) : []);
  let selected = $state<number | null>(null);

  // Opening the panel tidies fixed bands found out of order.
  let tidied = false;
  $effect(() => {
    if (tidied || !eq) return;
    tidied = true;
    if (fixedBandsUnsorted(eq.bands)) setEq({ ...eq, bands: sortFixedBands(eq.bands) });
  });

  // ---- graph -------------------------------------------------------------------------

  const W = EQ_CANVAS.width;
  const H = EQ_CANVAS.height;
  const HIT_PX = 14;
  let canvas = $state<HTMLCanvasElement>();
  let dragging: { slot: number; scale: number } | null = null;

  function local(e: MouseEvent) {
    const el = canvas!;
    const r = el.getBoundingClientRect();
    const scale = el.offsetWidth > 0 && r.width > 0 ? r.width / el.offsetWidth : 1;
    return { x: (e.clientX - r.left) / scale - el.clientLeft, y: (e.clientY - r.top) / scale - el.clientTop, scale };
  }

  function handleAt(x: number, y: number): number | null {
    if (!eq) return null;
    let best: number | null = null;
    let bestD = HIT_PX;
    for (const s of slots) {
      const b = eq.bands[s]!;
      const d = Math.hypot(x - xForFreq(b.freqHz), y - yForGain(clamp(b.gainDb, -EQ_GRAPH_DB, EQ_GRAPH_DB)));
      if (d <= bestD) {
        bestD = d;
        best = s;
      }
    }
    return best;
  }

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0 || !canvas) return;
    const p = local(e);
    const slot = handleAt(p.x, p.y);
    if (slot === null) return;
    e.preventDefault();
    selected = slot;
    canvas.setPointerCapture?.(e.pointerId);
    dragging = { slot, scale: p.scale };
  }

  function onpointermove(e: PointerEvent) {
    if (!dragging || !eq) return;
    const p = local(e);
    const s = dragging.slot;
    let f = freqForX(clamp(p.x, 0, W));
    let g = gainForY(p.y);
    // Detents: gain to 0 dB, a fixed band's frequency to its factory one.
    if (snapPx(p.y * dragging.scale, yForGain(0) * dragging.scale)) g = 0;
    if (s < 4) {
      const home = EQ_PANEL_DEFAULTS[s]!.freqHz;
      if (snapPx(p.x * dragging.scale, xForFreq(home) * dragging.scale)) f = home;
    }
    setEq(dragBand(eq, s, f, g));
  }

  function onpointerup(e: PointerEvent) {
    if (canvas?.hasPointerCapture?.(e.pointerId)) canvas.releasePointerCapture(e.pointerId);
    dragging = null;
  }

  function ondblclick(e: MouseEvent) {
    if (!eq) return;
    const p = local(e);
    const slot = handleAt(p.x, p.y);
    if (slot !== null) setEq(zeroBandGain(eq, slot));
  }

  $effect(() => {
    const el = canvas;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      if (!eq || e.deltaY === 0) return;
      const p = local(e);
      const slot = handleAt(p.x, p.y) ?? selected;
      if (slot === null) return;
      selected = slot;
      setEq(wheelBand(eq, slot, e.deltaY < 0));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  });

  function bandMenu(e: MouseEvent, slot: number) {
    if (!eq) return;
    const b = eq.bands[slot]!;
    const items: MenuItem[] = [{ label: "Reset gain to 0.0 dB", action: () => eq && setEq(zeroBandGain(eq, slot)) }];
    if (slot < 4) {
      items.push({ label: `Reset frequency to ${freqText(EQ_PANEL_DEFAULTS[slot]!.freqHz)}Hz`, action: () => eq && setEq(resetBandFreq(eq, slot)) });
    }
    items.push(
      { label: `Reset Q to ${defaultQ(eq, slot).toFixed(1)}`, action: () => eq && setEq(resetBandQ(eq, slot)) },
      { label: "Reset band", action: () => eq && setEq(resetBand(eq, slot)) },
    );
    if (slot >= EQ_FIRST_EXTRA) items.push({ label: "Remove band", danger: true, action: () => remove(slot) });
    openMenu(e, items, `${kindText(b)} ${freqText(b.freqHz)}Hz`);
  }

  function oncontextmenu(e: MouseEvent) {
    if (!eq) return;
    const p = local(e);
    const slot = handleAt(p.x, p.y);
    if (slot !== null) {
      selected = slot;
      bandMenu(e, slot);
    } else openMenu(e, [{ label: "Reset all bands", action: () => eq && setEq(resetAllBands(eq)) }], "EQ");
  }

  function remove(slot: number) {
    if (!eq) return;
    const r = deleteSelected(eq, slot, false);
    if (selected === slot) selected = r.selected;
    else if (selected !== null && selected > slot) selected -= 1;
    setEq(removeBand(eq, slot));
  }

  function add() {
    if (!eq) return;
    const next = addBand(eq);
    if (!next) return;
    setEq(next);
    selected = next.bands.length - 1;
  }

  function draw() {
    const el = canvas;
    if (!el || !eq) return;
    let ctx: CanvasRenderingContext2D | null = null;
    try {
      ctx = el.getContext("2d");
    } catch {
      return;
    }
    if (!ctx) return;
    const ratio = window.devicePixelRatio || 1;
    el.width = Math.round(W * ratio);
    el.height = Math.round(H * ratio);
    ctx.setTransform(ratio, 0, 0, ratio, 0, 0);
    const css = getComputedStyle(document.documentElement);
    const tok = (n: string) => css.getPropertyValue(n).trim();
    const on = eq.enabled;

    ctx.fillStyle = tok("--bg-0");
    ctx.fillRect(0, 0, W, H);
    ctx.lineWidth = 1;
    ctx.strokeStyle = "rgba(255,255,255,0.05)";
    ctx.beginPath();
    for (const f of [50, 100, 200, 500, 1000, 2000, 5000, 10000]) {
      const x = Math.round(xForFreq(f)) + 0.5;
      ctx.moveTo(x, 0);
      ctx.lineTo(x, H);
    }
    for (const g of [-12, -6, 6, 12]) {
      const y = Math.round(yForGain(g)) + 0.5;
      ctx.moveTo(0, y);
      ctx.lineTo(W, y);
    }
    ctx.stroke();
    const zero = Math.round(yForGain(0)) + 0.5;
    ctx.strokeStyle = "rgba(255,255,255,0.14)";
    ctx.beginPath();
    ctx.moveTo(0, zero);
    ctx.lineTo(W, zero);
    ctx.stroke();

    ctx.font = `500 8px ${tok("--mono") || "monospace"}`;
    ctx.fillStyle = tok("--text-3");
    ctx.textBaseline = "alphabetic";
    for (const [f, text] of [
      [100, "100"],
      [1000, "1.0k"],
      [10000, "10k"],
    ] as const) {
      ctx.fillText(text, Math.round(xForFreq(f)) + 3, H - 4);
    }

    const pts = curveSamples(eq.bands, 160).map((s) => ({
      x: xForFreq(s.f),
      y: yForGain(clamp(s.db, -EQ_GRAPH_DB, EQ_GRAPH_DB)),
    }));
    ctx.beginPath();
    ctx.moveTo(pts[0]!.x, yForGain(0));
    for (const p of pts) ctx.lineTo(p.x, p.y);
    ctx.lineTo(pts[pts.length - 1]!.x, yForGain(0));
    ctx.closePath();
    ctx.fillStyle = on ? tok("--accent-glow") : "rgba(255,255,255,0.03)";
    ctx.fill();
    ctx.beginPath();
    pts.forEach((p, i) => (i === 0 ? ctx!.moveTo(p.x, p.y) : ctx!.lineTo(p.x, p.y)));
    ctx.lineWidth = 2;
    ctx.strokeStyle = on ? tok("--accent") : tok("--text-3");
    ctx.stroke();

    for (const s of slots) {
      const b = eq.bands[s]!;
      const x = xForFreq(b.freqHz);
      const y = yForGain(clamp(b.gainDb, -EQ_GRAPH_DB, EQ_GRAPH_DB));
      const sel = s === selected;
      if (sel) {
        ctx.beginPath();
        ctx.arc(x, y, 9, 0, Math.PI * 2);
        ctx.lineWidth = 3;
        ctx.strokeStyle = tok("--accent-glow");
        ctx.stroke();
      }
      ctx.beginPath();
      ctx.arc(x, y, sel ? 6 : 5, 0, Math.PI * 2);
      ctx.fillStyle = tok("--bg-2");
      ctx.fill();
      ctx.lineWidth = 2;
      ctx.strokeStyle = on ? tok("--accent") : tok("--text-2");
      ctx.stroke();
    }
  }

  $effect(() => {
    void JSON.stringify(eq);
    void selected;
    draw();
  });

  // ---- keys ------------------------------------------------------------------------

  function onWindowKeydown(e: KeyboardEvent) {
    if (e.key !== "Delete" || !eq) return;
    const r = deleteSelected(eq, selected, inTextField(e.target));
    if (r.eq !== eq) {
      setEq(r.eq);
      selected = r.selected;
    }
  }

  // ---- presets -------------------------------------------------------------------------

  let presetsOpen = $state(false);
  let typed = $state("");
  let renaming = $state<string | null>(null);
  let renameDraft = $state("");
  let renameField = $state<HTMLInputElement>();
  let armedDelete = $state<string | null>(null);

  const matched = $derived(eq ? matchingPreset(prefs.eqPresets, eq.bands) : undefined);
  const placeholder = $derived(suggestName(prefs.eqPresets));

  $effect(() => {
    if (!presetsOpen) {
      armedDelete = null;
      renaming = null;
    }
  });

  function apply(name: string) {
    const p = findPreset(prefs.eqPresets, name);
    if (!p || !eq) return;
    setEq({ enabled: true, bands: applyPanelBands(eq.bands, p.bands) });
    presetsOpen = false;
  }

  async function startRename(name: string) {
    renaming = name;
    renameDraft = name;
    await tick();
    renameField?.focus();
    renameField?.select();
  }
  function commitRename() {
    if (renaming === null) return;
    const from = renaming;
    renaming = null;
    const to = cleanName(renameDraft);
    if (to && to !== from) prefs.renameEqPreset(from, to);
  }

  function save() {
    if (!eq) return;
    prefs.saveEqPreset(cleanName(typed) || placeholder, eq.bands);
    typed = "";
  }

  /** Escape: a preset rename first, then the presets menu, then the panel. */
  function escape(): boolean {
    if (renaming !== null) {
      renaming = null;
      return true;
    }
    if (presetsOpen) {
      presetsOpen = false;
      return true;
    }
    return false;
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

{#snippet plates()}
  {#if eq}
    <button class="plate" disabled={!canAddBand(eq.bands)} onclick={add}>+ BAND</button>
    <PopMenu bind:open={presetsOpen} width={268} align="right">
      {#snippet trigger()}
        <button class="plate presets" class:on={!!matched} onclick={() => (presetsOpen = !presetsOpen)}>
          <span class="ptext">{matched ? matched.name : "PRESETS"}</span>
          <svg viewBox="0 0 10 10" width="9" height="9" aria-hidden="true"><path d="M2 3.5 5 6.5 8 3.5" fill="none" stroke="currentColor" stroke-width="1.25" /></svg>
        </button>
      {/snippet}
      <div class="mlabel">EQ presets</div>
      {#if prefs.eqPresets.length === 0}
        <div class="nopresets">None yet — save the current EQ below.</div>
      {/if}
      <div class="prows">
        {#each prefs.eqPresets as p (p.name)}
          <div class="prow">
            {#if renaming === p.name}
              <input
                bind:this={renameField}
                bind:value={renameDraft}
                class="field rename"
                maxlength={PRESET_NAME_MAX}
                spellcheck="false"
                aria-label="Preset name"
                onkeydown={(e) => {
                  if (e.key === "Enter") commitRename();
                }}
                onblur={commitRename}
              />
            {:else}
              <button class="mi pname" class:selected={matched?.name === p.name} onclick={() => apply(p.name)}>{p.name}</button>
              <button class="iconbtn picon" title="Update with this strip's EQ" aria-label="Update {p.name}" onclick={() => eq && prefs.saveEqPreset(p.name, eq.bands)}>
                <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true"
                  ><path d="M5 7V1.5M2.8 3.7 5 1.5l2.2 2.2M1.5 6v2.5h7V6" fill="none" stroke="currentColor" stroke-width="1.1" /></svg
                >
              </button>
              <button class="iconbtn picon" title="Rename" aria-label="Rename {p.name}" onclick={() => startRename(p.name)}>
                <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true"
                  ><path d="M1.5 8.5 2 6.5 6.8 1.7l1.5 1.5L3.5 8z" fill="none" stroke="currentColor" stroke-width="1.1" /></svg
                >
              </button>
              <button
                class="iconbtn picon del"
                class:armed={armedDelete === p.name}
                title={armedDelete === p.name ? "Click again to delete" : "Delete"}
                aria-label="Delete {p.name}"
                onclick={() => {
                  if (armedDelete !== p.name) armedDelete = p.name;
                  else {
                    armedDelete = null;
                    prefs.deleteEqPreset(p.name);
                  }
                }}>{armedDelete === p.name ? "?" : "×"}</button
              >
            {/if}
          </div>
        {/each}
      </div>
      <div class="msep"></div>
      <div class="saveform">
        <input
          class="field"
          bind:value={typed}
          maxlength={PRESET_NAME_MAX}
          {placeholder}
          spellcheck="false"
          aria-label="New preset name"
          onkeydown={(e) => e.key === "Enter" && save()}
        />
        <button class="outline-action" onclick={save}>{presetSaveLabel(typed, prefs.eqPresets)}</button>
      </div>
    </PopMenu>
    <button class="plate" onclick={() => eq && setEq(resetAllBands(eq))}>RESET</button>
    <button class="plate" class:on={eq.enabled} aria-pressed={eq.enabled} onclick={() => eq && setEq({ ...eq, enabled: !eq.enabled })}
      >{eq.enabled ? "ON" : "OFF"}</button
    >
  {/if}
{/snippet}

{#if strip && eq}
  <Panel title="EQ" name={strip.label} width={460} onclose={close} {plates} capture {escape}>
    <canvas
      bind:this={canvas}
      class="graph"
      style:width="{W}px"
      style:height="{H}px"
      title="Drag a handle for frequency and gain · wheel for Q · double-click a handle for 0 dB · right-click to reset"
      {onpointerdown}
      {onpointermove}
      {onpointerup}
      onpointercancel={onpointerup}
      {ondblclick}
      {oncontextmenu}
    ></canvas>
    <div class="chips">
      {#each slots as s (s)}
        {@const chip = bandChip(eq.bands[s]!)}
        <div class="chipwrap">
          <button
            class="chip"
            class:selected={selected === s}
            onclick={() => (selected = s)}
            oncontextmenu={(e) => {
              selected = s;
              bandMenu(e, s);
            }}
          >
            <span class="kind">{chip.kind}</span>
            <span class="detail">{chip.detail}</span>
          </button>
          {#if s >= EQ_FIRST_EXTRA}
            <button class="chipx" title="Remove band" aria-label="Remove band" onclick={() => remove(s)}>
              <svg viewBox="0 0 7 7" width="7" height="7" aria-hidden="true"><path d="M1 1l5 5M6 1 1 6" stroke="currentColor" stroke-width="1.1" /></svg>
            </button>
          {/if}
        </div>
      {/each}
    </div>
  </Panel>
{/if}

<style>
  .graph {
    display: block;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-sizing: content-box;
    cursor: crosshair;
    touch-action: none;
  }
  .presets {
    gap: 5px;
    max-width: 130px;
  }
  .ptext {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .chips {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
  }
  .chipwrap {
    position: relative;
    min-width: 0;
  }
  .chip {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    width: 100%;
    padding: 5px 2px;
    background: var(--bg-3);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    box-shadow: inset 0 1px 0 var(--hl-top);
  }
  .chip:hover {
    background: var(--bg-4);
  }
  .chip.selected {
    border-color: var(--accent);
  }
  .kind {
    font-size: 9px;
    letter-spacing: 0.08em;
    color: var(--text-2);
  }
  .selected .kind {
    color: var(--accent);
  }
  .detail {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    color: var(--text-1);
  }
  .chipx {
    position: absolute;
    top: 2px;
    right: 2px;
    width: 13px;
    height: 13px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 2px;
    color: var(--text-3);
  }
  .chipx:hover {
    background: var(--mute);
    color: #fff;
  }
  .prows {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .prow {
    display: flex;
    align-items: center;
  }
  .pname {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .picon {
    flex: none;
    width: 20px;
    height: 20px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 11px;
  }
  .del.armed {
    color: var(--mute);
  }
  .prow .field {
    flex: 1 1 auto;
    margin: 1px 0;
  }
  .nopresets {
    padding: 6px 8px;
    font-size: 10px;
    color: var(--text-3);
    white-space: normal;
  }
  .saveform {
    display: flex;
    gap: 4px;
    padding: 3px;
  }
  .saveform .field {
    flex: 1 1 auto;
    background: var(--bg-2);
  }
  .saveform .outline-action {
    padding: 0 8px;
  }
</style>
