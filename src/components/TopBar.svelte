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
  import { IS_TAURI } from "../lib/ipc";
  import { ui } from "../lib/state/ui.svelte";
  import { placeWordmark } from "../lib/utils/banner";
  import { DragStarter } from "../lib/utils/dragStart";
  import { bringsOverlay, onBareBar, OVERLAY_SELECTOR } from "../lib/utils/moveHandle";
  import { tray } from "../lib/state/tray.svelte";
  import { closeWindow, minimizeWindow, setMoveHandle, startWindowDrag, toggleMaximize, watchMaximized } from "../lib/window";
  import { prefs } from "../lib/state/prefs.svelte";
  import { mainColorOf, mainDimOf } from "../lib/utils/mainColor";
  import Banner from "./Banner.svelte";
  import ProfileMenu from "./ProfileMenu.svelte";
  import SettingsMenu from "./SettingsMenu.svelte";

  // ---- the banner's artwork (chapter 50 §4.1) ---------------------------------
  /** The picture is 2560 × 50 (stored at twice that) and is shown 34 px tall. */
  const ART_SCALE = 34 / 50;
  /** In the picture: the logo and dials end at x 290; the wordmark's piece is
   *  x 1120 to 1440, the lettering itself x 1160 to 1400. */
  const ART_LEFT = 290 * ART_SCALE;
  const MARK_W = 320 * ART_SCALE;
  const MARK_PAD = 40 * ART_SCALE;
  let bannerW = $state(0);
  let clusterW = $state(0);
  let bannerEl = $state<HTMLElement>();
  let clusterEl = $state<HTMLElement>();
  function measure() {
    bannerW = bannerEl?.clientWidth ?? 0;
    clusterW = clusterEl ? clusterEl.getBoundingClientRect().width : 0;
  }
  $effect(() => {
    measure();
    // Where the engine can watch sizes (not in every test environment).
    if (typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(measure);
    for (const el of [bannerEl, clusterEl]) if (el) watch.observe(el);
    return () => watch.disconnect();
  });
  /** The wordmark's piece: centred, else between the artwork and the cluster,
   *  else hidden. The dials are part of the left piece and always stay. */
  const place = $derived.by(() => {
    const p = placeWordmark(bannerW, {
      left: ART_LEFT - MARK_PAD,
      leftNoDials: ART_LEFT - MARK_PAD,
      right: clusterW + 4 - MARK_PAD,
      mark: MARK_W,
      gap: 8,
    });
    return { x: p.x };
  });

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
    <!-- The owner's Night skyline banner, in pieces so that it fits any width:
         a repeated stretch of skyline underneath, the picture's left half
         (logo and dials) from the left, its right half from the right, and
         the wordmark centred over the join. Decorative, and bare surface: a
         press on any of it moves the window. -->
    <Banner color={mainColorOf(prefs.theme)} dim={mainDimOf(prefs.theme)} markX={place.x} />
    <div class="fade" aria-hidden="true"></div>
  </div>
  <!-- Outside the banner, which clips its artwork: the menus these open must
       be free to drop below the bar. -->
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
    <button class="win close" title={tray.present ? "Close to the tray (the mixer keeps running)" : "Minimise (no tray icon; the mixer keeps running)"} aria-label="Close" onclick={() => void closeWindow()}>
      <svg viewBox="0 0 12 12" width="12" height="12" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" stroke="currentColor" stroke-width="1.25" /></svg>
    </button>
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
  /* The banner picture brings its own neon outline and rounded ends. */
  .banner {
    position: absolute;
    left: 2px;
    right: 2px;
    top: 3px;
    height: 34px;
    overflow: hidden;
    border-radius: 6px;
  }
  /* The skyline dims under the controls at the right, inside the outline. */
  .fade {
    position: absolute;
    right: 3px;
    top: 3px;
    bottom: 3px;
    width: 300px;
    max-width: 60%;
    border-radius: 0 5px 5px 0;
    background: linear-gradient(to right, transparent, color-mix(in srgb, var(--bg-1) 90%, transparent) 28%);
    pointer-events: none;
  }
  .cluster {
    position: absolute;
    right: 6px;
    top: 3px;
    height: 34px;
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
    background: color-mix(in srgb, var(--chip-edge) 55%, transparent);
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
    color: var(--text-1);
  }
  .win:hover {
    background: var(--bg-4);
  }
  .win.close:hover {
    background: var(--mute);
    color: #fff;
  }
</style>
