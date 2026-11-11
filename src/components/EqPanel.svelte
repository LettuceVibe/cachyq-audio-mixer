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
  import { LIBRARY_CATEGORIES, favouriteEntries, libraryKey, libraryPresets, searchLibrary, type LibraryCategory, type LibraryEntry, type LibraryPreset } from "../lib/utils/eqLibrary";
  import { eqLibrary } from "../lib/state/eqLibrary.svelte";
  import { PRESET_NAME_MAX, applyPanelBands, cleanName, findPreset, matchingPreset, panelBands, sameBands, suggestName } from "../lib/utils/eqPresets";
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
  /** The SAVE plate's small menu: a name and the save button. */
  let saveOpen = $state(false);
  /** Counts presses of the reset button: each one turns its arrow once. */
  let resetSpins = $state(0);
  let typed = $state("");
  let renaming = $state<string | null>(null);
  let renameDraft = $state("");
  let renameField = $state<HTMLInputElement>();
  let armedDelete = $state<string | null>(null);

  const matched = $derived(eq ? matchingPreset(prefs.eqPresets, eq.bands) : undefined);
  const placeholder = $derived(suggestName(prefs.eqPresets));

  /** Which list is open in the menu (FAVORITES, CHAT, GAMES, MIC or MUSIC),
   *  or none: the person's own presets. */
  let library = $state<LibraryCategory | "favorites" | null>(null);
  /** What is typed in the search box under the list buttons. */
  let librarySearch = $state("");
  const everyEntry: LibraryEntry[] = LIBRARY_CATEGORIES.flatMap((c) => libraryPresets(c.key).map((p) => ({ ...p, category: c.key })));
  /** The open list; with no list open, typing searches every list. */
  const libraryList = $derived.by((): LibraryEntry[] => {
    const lib = library;
    const all = lib === "favorites" ? favouriteEntries(eqLibrary.favourites) : lib ? everyEntry.filter((e) => e.category === lib) : librarySearch.trim() ? everyEntry : [];
    return searchLibrary(all, librarySearch);
  });
  const libraryShown = $derived(library !== null || librarySearch.trim() !== "");
  /** The built-in preset this strip's EQ matches, in the list shown. */
  const libraryMatch = $derived(eq && libraryShown ? libraryList.find((p) => sameBands(p.bands, panelBands(eq.bands))) : undefined);
  const categoryLabel = (c: LibraryCategory) => LIBRARY_CATEGORIES.find((x) => x.key === c)!.label;

  /** The list shown: it is as tall as the window leaves room for under the
   *  menu (240 px at most, 72 px at least), so the rows after it stay on
   *  screen; and the wheel scrolls it directly, since the web view does not
   *  always scroll a list inside the scaled mixer layer on its own. */
  function libraryRows(node: HTMLElement, _shown: unknown) {
    const fit = () => {
      const menu = node.closest<HTMLElement>(".menu");
      if (!menu || menu.offsetHeight === 0) return;
      const m = menu.getBoundingClientRect();
      const scale = m.height / menu.offsetHeight;
      const rest = menu.offsetHeight - node.offsetHeight;
      const room = (window.innerHeight - 8 - m.top) / scale - rest;
      node.style.maxHeight = `${Math.round(Math.min(240, Math.max(72, room)))}px`;
    };
    const wheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.deltaY === 0) return;
      e.preventDefault();
      e.stopPropagation();
      const step = e.deltaMode === 1 ? 24 : e.deltaMode === 2 ? node.clientHeight : 1;
      node.scrollTop += e.deltaY * step;
    };
    fit();
    node.addEventListener("wheel", wheel, { passive: false });
    window.addEventListener("resize", fit);
    return {
      update: () => {
        node.scrollTop = 0;
        requestAnimationFrame(fit);
      },
      destroy: () => {
        node.removeEventListener("wheel", wheel);
        window.removeEventListener("resize", fit);
      },
    };
  }

  /** The library preset last applied from the menu: when several presets
   *  have the same bands, the box names this one. */
  let lastLibrary = $state<string | null>(null);
  /** The preset this strip's EQ is set to, for the box left of SAVE: the
   *  person's own preset that matches, else a built-in one; none when the EQ
   *  matches no preset. */
  const current = $derived.by((): string | null => {
    if (matched) return matched.name;
    if (!eq) return null;
    const now = panelBands(eq.bands);
    const hits = everyEntry.filter((e) => sameBands(e.bands, now));
    return (hits.find((e) => libraryKey(e.category, e.name) === lastLibrary) ?? hits[0])?.name ?? null;
  });

  function applyLibrary(p: LibraryPreset) {
    if (!eq) return;
    const entry = everyEntry.find((e) => e.name === p.name && sameBands(e.bands, p.bands));
    lastLibrary = entry ? libraryKey(entry.category, entry.name) : null;
    setEq({ enabled: true, bands: applyPanelBands(eq.bands, p.bands.map((b) => ({ ...b }))) });
    presetsOpen = false;
  }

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
    saveOpen = false;
  }

  /** Escape: a preset rename first, then the presets menu, then the panel. */
  function escape(): boolean {
    if (renaming !== null) {
      renaming = null;
      return true;
    }
    if (saveOpen) {
      saveOpen = false;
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
    <div class="current" class:none={!current} title={current ? `Preset: ${current}` : "The EQ matches no preset"} aria-label="Current preset">
      <span class="ptext">{current ?? "NO PRESET"}</span>
    </div>
    <PopMenu bind:open={saveOpen} width={230} align="left">
      {#snippet trigger()}
        <button class="plate" class:on={saveOpen} title="Save this EQ as a preset" onclick={() => ((saveOpen = !saveOpen), (presetsOpen = false))}>SAVE</button>
      {/snippet}
      <div class="saveform">
        <!-- svelte-ignore a11y_autofocus -- the field is the menu's only purpose -->
        <input
          class="field"
          bind:value={typed}
          maxlength={PRESET_NAME_MAX}
          {placeholder}
          spellcheck="false"
          autofocus
          aria-label="New preset name"
          onkeydown={(e) => {
            if (e.key === "Enter") save();
            if (e.key !== "Escape") e.stopPropagation();
          }}
        />
        <button class="outline-action" onclick={save}>{presetSaveLabel(typed, prefs.eqPresets)}</button>
      </div>
    </PopMenu>
    <button class="plate" disabled={!canAddBand(eq.bands)} onclick={add}>+ BAND</button>
    <PopMenu bind:open={presetsOpen} width={330} align="right">
      {#snippet trigger()}
        <button class="plate presets" class:on={!!matched} onclick={() => ((presetsOpen = !presetsOpen), (saveOpen = false))}>
          <span class="ptext">PRESETS</span>
          <svg viewBox="0 0 10 10" width="9" height="9" aria-hidden="true"><path d="M2 3.5 5 6.5 8 3.5" fill="none" stroke="currentColor" stroke-width="1.25" /></svg>
        </button>
      {/snippet}
      <div class="libtabs" role="tablist" aria-label="Built-in presets">
        <button class="plate" class:on={library === "favorites"} role="tab" aria-selected={library === "favorites"} onclick={() => (library = library === "favorites" ? null : "favorites")}>FAVORITES</button>
        {#each LIBRARY_CATEGORIES as c (c.key)}
          <button class="plate" class:on={library === c.key} role="tab" aria-selected={library === c.key} onclick={() => (library = library === c.key ? null : c.key)}>
            {c.label}
          </button>
        {/each}
      </div>
      <div class="libsearch">
        <svg viewBox="0 0 12 12" width="11" height="11" aria-hidden="true"><circle cx="5" cy="5" r="3.4" fill="none" stroke="currentColor" stroke-width="1.25" /><path d="M7.6 7.6 11 11" stroke="currentColor" stroke-width="1.25" /></svg>
        <input type="search" placeholder="Search presets" aria-label="Search presets" spellcheck="false" autocomplete="off" bind:value={librarySearch} onkeydown={(e) => {
            // Escape clears typed text first; with none, it closes the menu.
            if (e.key !== "Escape") e.stopPropagation();
            else if (librarySearch) {
              e.stopPropagation();
              librarySearch = "";
            }
          }} />
        {#if librarySearch}
          <button class="clear" aria-label="Clear search" onclick={() => (librarySearch = "")}>×</button>
        {/if}
      </div>
      {#if library === "games"}
        <button class="mi auto" role="switch" aria-checked={eqLibrary.autoGames} onclick={() => eqLibrary.setAutoGames(!eqLibrary.autoGames)}>
          <span class="box" class:on={eqLibrary.autoGames} aria-hidden="true"></span>
          <span>Apply automatically when a game starts</span>
        </button>
        {#if eqLibrary.autoGames && eqLibrary.lastAuto}
          <div class="autonote">Last: {eqLibrary.lastAuto.preset} → {eqLibrary.lastAuto.strip}</div>
        {/if}
      {/if}
      {#if libraryShown}
        <div class="librows" role="listbox" aria-label="Built-in presets" use:libraryRows={library}>
          {#each libraryList as p (libraryKey(p.category, p.name))}
            {@const fav = eqLibrary.favourites.includes(libraryKey(p.category, p.name))}
            <div class="librow">
              <button class="mi pname" class:selected={libraryMatch === p} role="option" aria-selected={libraryMatch === p} onclick={() => applyLibrary(p)}>
                <span class="nm">{p.name}</span>
                {#if library === "favorites" || library === null}<span class="cat">{categoryLabel(p.category)}</span>{/if}
              </button>
              <button class="star" class:on={fav} aria-pressed={fav} aria-label="{fav ? "Remove from" : "Add to"} favorites: {p.name}" onclick={() => eqLibrary.toggleFavourite(p.category, p.name)}>
                <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M6 1.2 7.5 4.4l3.5.4-2.6 2.4.7 3.5L6 9 2.9 10.7l.7-3.5L1 4.8l3.5-.4z" fill={fav ? "currentColor" : "none"} stroke="currentColor" stroke-width="1" stroke-linejoin="round" /></svg>
              </button>
            </div>
          {:else}
            <div class="nopresets">{library === "favorites" && !librarySearch.trim() ? "No favorites yet — press a preset's star." : "No presets match."}</div>
          {/each}
        </div>
        <div class="msep"></div>
      {/if}
      <div class="mlabel">EQ presets</div>
      {#if prefs.eqPresets.length === 0}
        <div class="nopresets">None yet — press SAVE to keep the current EQ.</div>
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
    </PopMenu>
    <button class="plate" class:on={eq.enabled} aria-pressed={eq.enabled} onclick={() => eq && setEq({ ...eq, enabled: !eq.enabled })}
      >{eq.enabled ? "ON" : "OFF"}</button
    >
    <button
      class="iconbtn resetbtn"
      title="Reset all bands"
      aria-label="Reset all bands"
      onclick={() => {
        if (eq) setEq(resetAllBands(eq));
        resetSpins += 1;
      }}
    >
      {#key resetSpins}
        <svg class:spin={resetSpins > 0} viewBox="0 0 14 14" width="13" height="13" aria-hidden="true">
          <path d="M11.6 7a4.6 4.6 0 1 1-1.5-3.4" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" />
          <path d="M10.6 1.2v2.7H7.9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" />
        </svg>
      {/key}
    </button>
  {/if}
{/snippet}

{#if strip && eq}
  <Panel title="EQ" name={strip.label} width={540} onclose={close} {plates} capture {escape}>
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
  /* The built-in library: five list buttons, the search box, then the
     list shown, which scrolls when it is longer than the space it is given. */
  .libtabs {
    display: grid;
    grid-template-columns: 1.7fr repeat(4, 1fr);
    gap: 4px;
    padding: 4px 6px 6px;
  }
  .libtabs .plate {
    min-width: 0;
    padding: 0;
    justify-content: center;
  }
  .libsearch {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 0 6px 6px;
    padding: 0 6px;
    height: 22px;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    background: rgba(0, 0, 0, 0.35);
    color: var(--text-2, inherit);
  }
  .libsearch:focus-within {
    border-color: var(--accent, currentColor);
  }
  .libsearch input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: 0;
    background: none;
    color: inherit;
    font: inherit;
  }
  .libsearch input::-webkit-search-cancel-button {
    display: none;
  }
  .libsearch .clear,
  .star {
    flex: none;
    display: grid;
    place-items: center;
    border: 0;
    background: none;
    color: inherit;
    opacity: 0.55;
    cursor: pointer;
    padding: 0;
  }
  .libsearch .clear:hover,
  .star:hover {
    opacity: 1;
  }
  .auto {
    display: flex;
    align-items: center;
    gap: 7px;
    text-align: left;
  }
  .auto .box {
    flex: none;
    width: 9px;
    height: 9px;
    border: 1px solid currentColor;
    border-radius: 2px;
  }
  .auto .box.on {
    background: var(--accent, currentColor);
    border-color: var(--accent, currentColor);
  }
  .autonote {
    padding: 0 10px 5px 26px;
    opacity: 0.6;
    font-size: 0.9em;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .librows {
    display: flex;
    flex-direction: column;
    max-height: 240px;
    overflow-y: scroll;
    min-height: 0;
    flex: none;
  }
  /* The thumb must show on the menu's own shade. */
  .librows::-webkit-scrollbar {
    width: 8px;
  }
  .librows::-webkit-scrollbar-thumb {
    background: var(--text-3);
    border-radius: 4px;
  }
  .librows::-webkit-scrollbar-track {
    background: rgba(0, 0, 0, 0.3);
  }
  .librow {
    flex: none;
    display: flex;
    align-items: stretch;
  }
  .librow .pname {
    flex: 1;
    min-width: 0;
    display: flex;
    gap: 8px;
    text-align: left;
  }
  .librow .nm {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .librow .cat {
    flex: none;
    opacity: 0.5;
    font-size: 0.85em;
  }
  .star {
    width: 20px;
    height: 20px;
    align-self: center;
    border-radius: 2px;
  }
  .star:hover {
    background: var(--bg-4);
  }
  .star.on {
    opacity: 1;
    color: var(--solo, #ffb224);
  }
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
  /* The box that names the preset in force: sunk, not a button. */
  .current {
    display: flex;
    align-items: center;
    width: 128px;
    height: 22px;
    padding: 0 8px;
    box-sizing: border-box;
    border: 1px solid var(--border-0);
    border-radius: 2px;
    background: rgba(0, 0, 0, 0.35);
    box-shadow: inset 0 1px 2px rgba(0, 0, 0, 0.5);
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 500;
    letter-spacing: 0.04em;
    color: var(--accent, var(--text-1));
    white-space: nowrap;
  }
  .current.none {
    color: var(--text-3);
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
  .resetbtn {
    width: 20px;
    height: 20px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    color: var(--text-2);
  }
  .resetbtn:hover {
    color: var(--text-1, var(--text-2));
    background: var(--bg-4);
  }
  .resetbtn svg.spin {
    animation: resetspin 0.45s ease-out;
  }
  @keyframes resetspin {
    from {
      transform: rotate(-360deg);
    }
    to {
      transform: rotate(0);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .resetbtn svg.spin {
      animation: none;
    }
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
