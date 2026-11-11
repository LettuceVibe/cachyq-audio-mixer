<script lang="ts">
  /** The top bar (chapter 50 §4.1, §5.13): the banner of the Night skyline
   *  look, a neon-outlined strip holding the skyline, the palm logo and dial
   *  ornaments, the centred wordmark and, at the right, the profile chip,
   *  settings and the window buttons. Every left press on its bare surface,
   *  the decorative parts included, moves the window, whatever its click
   *  count: the bar has no double-click action. The maximise button shows the
   *  window's state as the watcher reports it.
   *
   *  The move is started by the shell's own press handler (Linux), which the
   *  page prepares by keeping the "pointer is over the window-move handle"
   *  flag current (`setMoveHandle`, below). `startWindowDrag` and its retries
   *  below are the fallback for a press the shell did not take. */
  import { DEVICE_PREFIX } from "../lib/product";
  import { IS_TAURI } from "../lib/ipc";
  import { ui } from "../lib/state/ui.svelte";
  import { placeWordmark, skyline } from "../lib/utils/banner";
  import { DragStarter } from "../lib/utils/dragStart";
  import { bringsOverlay, onBareBar, OVERLAY_SELECTOR } from "../lib/utils/moveHandle";
  import { closeWindow, minimizeWindow, setMoveHandle, startWindowDrag, toggleMaximize, watchMaximized } from "../lib/window";
  import ProfileMenu from "./ProfileMenu.svelte";
  import SettingsMenu from "./SettingsMenu.svelte";

  // ---- the banner's artwork (chapter 50 §4.1) ---------------------------------
  /** The product's short name, as the wordmark shows it. */
  const APP_NAME_SHORT = DEVICE_PREFIX.trim();
  const sky = skyline();
  /** Measured widths, in the banner's own px: the banner, the left artwork with
   *  and without the dials, the wordmark and the right cluster. */
  let bannerW = $state(0);
  let logoW = $state(0);
  let dialsW = $state(0);
  let markW = $state(0);
  let clusterW = $state(0);
  let bannerEl = $state<HTMLElement>();
  let logoEl = $state<SVGSVGElement>();
  let dialsEl = $state<SVGSVGElement>();
  let markEl = $state<HTMLElement>();
  let clusterEl = $state<HTMLElement>();
  const widthOf = (el: Element | undefined) => (el ? el.getBoundingClientRect().width : 0);
  /** Reads the widths again. The dials keep their last width while hidden,
   *  so that hiding them cannot bring them straight back. */
  function measure() {
    bannerW = bannerEl?.clientWidth ?? 0;
    logoW = widthOf(logoEl);
    if (dialsEl) dialsW = widthOf(dialsEl);
    markW = widthOf(markEl);
    clusterW = widthOf(clusterEl);
  }
  $effect(() => {
    measure();
    // Where the engine can watch sizes (not in every test environment).
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    for (const el of [bannerEl, markEl, clusterEl]) if (el) watch.observe(el);
    return () => watch.disconnect();
  });
  /** The artwork starts 6 px in; the dials follow the logo after 6 px; the
   *  cluster ends 4 px in. */
  const ART_IN = 6;
  const CLUSTER_IN = 4;
  const place = $derived(
    placeWordmark(bannerW, {
      left: ART_IN + logoW + 6 + dialsW,
      leftNoDials: ART_IN + logoW,
      right: clusterW + CLUSTER_IN,
      mark: markW,
      gap: 8,
    }),
  );

  let maximized = $state(false);
  $effect(() => {
    let stop: (() => void) | null = null;
    let gone = false;
    void watchMaximized((m) => (maximized = m)).then((s) => (gone ? s() : (stop = s)));
    return () => {
      gone = true;
      stop?.();
    };
  });

  // The move request has no answer, so a press that keeps getting pointer
  // events is asked again (utils/dragStart.ts).
  const drag = new DragStarter(() => void startWindowDrag());

  function onpointerdown(e: PointerEvent) {
    if (e.button !== 0) return;
    const t = e.target as Element | null;
    if (t?.closest("button, input, textarea, select, a, [data-no-drag]")) return;
    drag.press();
  }

  // ---- the move-handle flag (chapter 50 §5.13) ------------------------------
  let bar = $state<HTMLElement>();

  const panelOpen = () => ui.menu !== null || ui.eqStrip !== null || ui.dynStrip !== null || ui.colorStrip !== null || ui.colorsOpen;
  const overlayOpen = () => panelOpen() || document.querySelector(OVERLAY_SELECTOR) !== null;

  /** The value last handed to `setMoveHandle`: only changes are passed on. */
  let flag = false;
  function put(over: boolean) {
    if (!IS_TAURI || over === flag) return;
    flag = over;
    setMoveHandle(over);
  }
  /** Worked out on every pointer movement, from the element under the pointer,
   *  so the shell knows before the press. */
  function track(e: Event) {
    put(onBareBar(e.target, bar) && !overlayOpen() && document.hasFocus() && !document.hidden);
  }
  /** Cleared at once, without waiting for a movement. */
  const clear = () => put(false);

  const onpointermove = (e: PointerEvent) => {
    track(e);
    drag.move(e.buttons);
  };
  const onrelease = () => drag.end();
  const onblur = () => {
    clear();
    onrelease();
  };
  // Leaving the window: the document's pointer-leave, or a pointer-out with no
  // element it went to.
  const onpointerout = (e: PointerEvent) => {
    if (e.relatedTarget === null) clear();
  };

  // A menu or panel opening over the bar clears the flag; closing one leaves
  // it cleared until the next movement works it out again.
  $effect(() => {
    if (panelOpen()) clear();
  });
  $effect(() => {
    if (!IS_TAURI) return;
    const watch = new MutationObserver((records) => {
      for (const r of records) {
        for (const n of r.addedNodes) if (bringsOverlay(n)) return clear();
      }
    });
    watch.observe(document.body, { childList: true, subtree: true });
    const onleave = () => clear();
    const onvisibility = () => document.hidden && clear();
    document.documentElement.addEventListener("pointerleave", onleave);
    document.addEventListener("visibilitychange", onvisibility);
    return () => {
      watch.disconnect();
      document.documentElement.removeEventListener("pointerleave", onleave);
      document.removeEventListener("visibilitychange", onvisibility);
      clear();
    };
  });
</script>

<svelte:window {onpointermove} {onpointerout} onpointerup={onrelease} onpointercancel={onrelease} {onblur} />

<!-- The bar's bare surface is the window's move handle; its controls are
     ordinary buttons. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<header class="topbar" bind:this={bar} {onpointerdown}>
  <div class="banner" bind:this={bannerEl}>
    <!-- Decorative, and bare surface: a press on any of it moves the window. -->
    <svg class="skyline" viewBox="0 0 {sky.width} {sky.height}" width={sky.width} height={sky.height} aria-hidden="true">
      <path class="buildings" d={sky.path} />
      {#each sky.windows as w, i (i)}
        <rect class="lit" x={w.x} y={w.y} width="1" height="1" opacity={w.o} />
      {/each}
    </svg>
    <div class="haze" aria-hidden="true"></div>
    <div class="art" aria-hidden="true">
      <svg class="logo" viewBox="0 0 26 26" width="26" height="26" bind:this={logoEl} fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
        <!-- A palm: the trunk, then the fronds from its crown. -->
        <path d="M11 25c1-6 1.5-10 2.5-15" />
        <path d="M13.5 10C11 6.5 7 5.5 3 7.5" />
        <path d="M13.5 10C11.5 8 7.5 9 5.5 13" />
        <path d="M13.5 10c0-4 2-7 5-8.5" />
        <path d="M13.5 10c3-3 7-3.5 10.5-1.500" />
        <path d="M13.5 10c3.500-.500 6.500 1.500 8 5" />
        <path d="M9 25h5.500" />
      </svg>
      {#if place.dials}
        <svg class="dials" viewBox="0 0 46 24" width="46" height="24" bind:this={dialsEl} fill="none">
          {#each [12, 34] as cx, i (cx)}
            <circle {cx} cy="12" r="11" stroke="currentColor" stroke-width="1" opacity="0.4" />
            <circle {cx} cy="12" r="8.500" stroke="currentColor" stroke-width="1" />
            <circle class="disc" {cx} cy="12" r="6" />
            <circle class="hub" {cx} cy="12" r="2.500" />
            <path class="hand" d={i === 0 ? `M${cx} 12l4.500 2` : `M${cx} 12l4.500-2.500`} stroke-width="1.250" stroke-linecap="round" />
          {/each}
        </svg>
      {/if}
    </div>
    <div class="wordmark" class:hidden={place.x === null} style:left="{place.x ?? 0}px" bind:this={markEl} aria-hidden="true">
      <span class="name">{APP_NAME_SHORT}</span>
      <span class="sub">Virtual Audio Mixer</span>
    </div>
    <div class="cluster" bind:this={clusterEl}>
      <div class="profile"><ProfileMenu /></div>
      <SettingsMenu />
      <span class="sep" aria-hidden="true"></span>
      <div class="winbtns">
    <button class="win" title="Minimize" aria-label="Minimize" onclick={() => void minimizeWindow()}>
      <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M2 6h8" stroke="currentColor" stroke-width="1.25" /></svg>
    </button>
    <!-- The icon follows the watcher, not the press (chapter 50 §4.1). -->
    <button class="win" title={maximized ? "Restore" : "Maximize"} aria-label={maximized ? "Restore" : "Maximize"} onclick={() => void toggleMaximize()}>
      {#if maximized}
        <svg class="restore" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="1.25"
          ><rect x="2" y="4" width="6" height="6" /><path d="M4 4V2h6v6H8" /></svg
        >
      {:else}
        <svg class="maximize" viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"
          ><rect x="2.5" y="2.5" width="7" height="7" fill="none" stroke="currentColor" stroke-width="1.25" /></svg
        >
      {/if}
    </button>
    <button class="win close" title="Close to the tray (the mixer keeps running)" aria-label="Close" onclick={() => void closeWindow()}>
      <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.25" /></svg>
    </button>
      </div>
    </div>
  </div>
</header>

<style>
  .topbar {
    flex: none;
    position: relative;
    height: var(--topbar-h);
    background: var(--bg-0);
  }
  /* A neon line round the banner: the core and its glow either side. */
  .banner {
    position: absolute;
    left: 2px;
    right: 2px;
    top: 4px;
    height: 30px;
    box-sizing: border-box;
    border: 1px solid var(--neon);
    border-radius: 6px;
    box-shadow:
      0 0 2px var(--neon-glow),
      0 0 6px color-mix(in srgb, var(--neon-glow) 50%, transparent);
    overflow: hidden;
  }
  .skyline {
    position: absolute;
    left: 0;
    bottom: 0;
    max-width: none;
    pointer-events: none;
  }
  .skyline .buildings {
    fill: color-mix(in srgb, var(--neon-glow) 6%, var(--bg-0));
  }
  .skyline .lit {
    fill: var(--neon-glow);
  }
  .haze {
    position: absolute;
    inset: 0;
    background: linear-gradient(to top, color-mix(in srgb, var(--neon-glow) 25%, transparent), transparent 60%);
    pointer-events: none;
  }
  .art {
    position: absolute;
    left: 6px;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--neon);
  }
  .logo {
    filter: drop-shadow(0 0 2px var(--neon-glow));
  }
  .dials .disc {
    fill: var(--neon-glow);
  }
  .dials .hub {
    fill: var(--bg-0);
  }
  .dials .hand {
    stroke: var(--icon);
  }
  .wordmark {
    position: absolute;
    top: 0;
    bottom: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 1px;
    white-space: nowrap;
    color: var(--icon);
    line-height: 1;
  }
  .wordmark.hidden {
    visibility: hidden;
  }
  /* Hollow, outlined letters until the wordmark's own face is settled. */
  .wordmark .name {
    font-size: 15px;
    font-weight: 700;
    letter-spacing: 0.04em;
    color: transparent;
    -webkit-text-stroke: 1px var(--icon);
    text-shadow: 0 0 6px var(--neon-glow);
  }
  .wordmark .sub {
    font-size: 7px;
    font-weight: 600;
    opacity: 0.85;
  }
  .cluster {
    position: absolute;
    right: 4px;
    top: 0;
    bottom: 0;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .profile {
    min-width: 0;
  }
  .sep {
    width: 1px;
    height: 16px;
    background: var(--border-1);
  }
  .winbtns {
    display: flex;
  }
  .win {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 28px;
    border-radius: 2px;
    color: var(--icon);
  }
  .win:hover {
    background: var(--bg-4);
  }
  .win.close:hover {
    background: var(--mute);
    color: #fff;
  }
</style>
