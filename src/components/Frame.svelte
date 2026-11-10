<script lang="ts">
  /** The window frame (chapter 50 §2, §5.13; chapter 60 §6.3): a transparent
   *  window with the *mixer layer*, a full-window element clipped to the mixer
   *  area (inset by the outer margin M), holding the zoom root and the
   *  right-click menu; and, outside the layer, the margin dead zone and the
   *  resize grips. M follows the shell's maximise watcher: 8 px, or 0 while
   *  maximised and outside the shell. When it changes, the new margin is
   *  applied first and then a `resize` event is fired on the window, because
   *  the rack re-fits only on window resize and the watcher's report can
   *  arrive after the resize that caused it. */
  import { tick, type Snippet } from "svelte";
  import { IS_TAURI } from "../lib/ipc";
  import { marginFor } from "../lib/utils/grips";
  import { noteMaximized, watchMaximized } from "../lib/window";
  import ResizeHandles from "./ResizeHandles.svelte";

  /** What goes inside the zoom root (the app column and the floating panels). */
  let { zoom, layer }: { zoom: Snippet; layer?: Snippet } = $props();

  // Until the watcher first reports, the window is assumed not maximised.
  let maximized = $state(false);
  const margin = $derived(marginFor(maximized, IS_TAURI));

  let width = $state(typeof window === "undefined" ? 0 : window.innerWidth);
  let height = $state(typeof window === "undefined" ? 0 : window.innerHeight);
  function onresize() {
    width = window.innerWidth;
    height = window.innerHeight;
  }

  $effect(() => {
    let stop: (() => void) | null = null;
    let gone = false;
    void watchMaximized((m) => {
      if (m === maximized) return;
      noteMaximized(m);
      maximized = m;
      // The margin is applied to the page first; then the window is told.
      void tick().then(() => {
        if (!gone) window.dispatchEvent(new Event("resize"));
      });
    }).then((s) => (gone ? s() : (stop = s)));
    return () => {
      gone = true;
      stop?.();
    };
  });
</script>

<svelte:window {onresize} />

<div class="mixerlayer" data-mixer-layer style:clip-path="inset({margin}px)">
  <div
    class="zoomroot"
    style:left="{margin}px"
    style:top="{margin}px"
    style:width="calc((100vw - {2 * margin}px) / var(--ui-zoom, 1))"
    style:height="calc((100vh - {2 * margin}px) / var(--ui-zoom, 1))"
  >
    {@render zoom()}
  </div>
  {@render layer?.()}
</div>
{#if margin > 0}
  <ResizeHandles {width} {height} />
{/if}

<style>
  /* The whole window, opaque, clipped to the mixer area. The identity
     transform makes it the containing block of its fixed-position
     descendants, so the clip applies to them too and their coordinates stay
     the page's (the right-click menu works in page coordinates). */
  .mixerlayer {
    position: fixed;
    inset: 0;
    background: var(--bg-0);
    transform: translate(0, 0);
  }
  .zoomroot {
    position: fixed;
    transform: scale(var(--ui-zoom, 1));
    transform-origin: 0 0;
  }
</style>
