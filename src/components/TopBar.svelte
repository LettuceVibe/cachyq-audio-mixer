<script lang="ts">
  /** The top bar (chapter 50 §4.1, §5.13): wordmark, profile chip, settings
   *  and the window buttons. Every left press on its bare surface moves the
   *  window, whatever its click count: the bar has no double-click action.
   *  The maximise button shows the window's state as the watcher reports it.
   *
   *  The move is started by the shell's own press handler (Linux), which the
   *  page prepares by keeping the "pointer is over the window-move handle"
   *  flag current (`setMoveHandle`, below). `startWindowDrag` and its retries
   *  below are the fallback for a press the shell did not take. */
  import { APP } from "../lib/product";
  import { IS_TAURI } from "../lib/ipc";
  import { ui } from "../lib/state/ui.svelte";
  import { DragStarter } from "../lib/utils/dragStart";
  import { bringsOverlay, onBareBar, OVERLAY_SELECTOR } from "../lib/utils/moveHandle";
  import { closeWindow, minimizeWindow, setMoveHandle, startWindowDrag, toggleMaximize, watchMaximized } from "../lib/window";
  import ProfileMenu from "./ProfileMenu.svelte";
  import SettingsMenu from "./SettingsMenu.svelte";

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
  <div class="wordmark"><i></i>{APP.toUpperCase()}</div>
  <div class="profile"><ProfileMenu /></div>
  <SettingsMenu />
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
</header>

<style>
  .topbar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
    height: var(--topbar-h);
    padding-left: 12px;
    background: var(--bg-1);
    border-bottom: 1px solid var(--border-0);
  }
  .wordmark {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.14em;
    color: var(--text-2);
    white-space: nowrap;
  }
  .wordmark i {
    width: 8px;
    height: 8px;
    border-radius: 1px;
    background: var(--accent);
  }
  .profile {
    margin: 0 auto;
    min-width: 0;
  }
  .winbtns {
    display: flex;
    align-self: stretch;
  }
  .win {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 46px;
    height: 40px;
    color: var(--text-2);
  }
  .win:hover {
    background: var(--bg-4);
    color: var(--text-1);
  }
  .win.close:hover {
    background: var(--mute);
    color: #fff;
  }
</style>
