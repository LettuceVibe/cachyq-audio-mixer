<script lang="ts">
  /** The window frame (chapter 50 §2, §5.13; chapter 60 §6.3): a transparent
   *  window with the *mixer layer*, a full-window element clipped to the mixer
   *  area (inset by the outer margin M), holding the zoom root and the
   *  right-click menu; and, outside the layer, the margin dead zone and the
   *  resize grips. The margins follow the shell's maximise and tiled
   *  watchers: 2 px on each edge, 0 on a tiled edge, and 0 everywhere while
   *  maximised and outside the shell. When they change, the new margins are
   *  applied first and then a `resize` event is fired on the window, because
   *  the rack re-fits only on window resize and a watcher's report can arrive
   *  after the resize that caused it. */
  import { tick, type Snippet } from "svelte";
  import { IS_TAURI } from "../lib/ipc";
  import { NOT_TILED, marginsFor, sameTiled, type Margins, type Tiled } from "../lib/utils/grips";
  import { noteMaximized, noteTiled, watchMaximized, watchTiled } from "../lib/window";
  import ResizeHandles from "./ResizeHandles.svelte";

  /** What goes inside the zoom root (the app column and the floating panels). */
  let { zoom, layer }: { zoom: Snippet; layer?: Snippet } = $props();

  // Until the watchers first report: not maximised, no edge tiled.
  let maximized = $state(false);
  let tiled = $state<Tiled>({ ...NOT_TILED });
  const margins: Margins = $derived(marginsFor(maximized, IS_TAURI, tiled));
  const anyMargin = $derived(margins.top + margins.right + margins.bottom + margins.left > 0);

  let width = $state(typeof window === "undefined" ? 0 : window.innerWidth);
  let height = $state(typeof window === "undefined" ? 0 : window.innerHeight);
  function onresize() {
    width = window.innerWidth;
    height = window.innerHeight;
  }

  $effect(() => {
    const stops: Array<() => void> = [];
    let gone = false;
    const keep = (s: () => void) => (gone ? s() : stops.push(s));
    /** One `resize` event once the new margins are on the page, only when
     *  the margins actually changed. */
    const changed = (before: Margins) => {
      const now = marginsFor(maximized, IS_TAURI, tiled);
      if (now.top === before.top && now.right === before.right && now.bottom === before.bottom && now.left === before.left) return;
      void tick().then(() => {
        if (!gone) window.dispatchEvent(new Event("resize"));
      });
    };
    void watchMaximized((m) => {
      if (m === maximized) return;
      const before = marginsFor(maximized, IS_TAURI, tiled);
      noteMaximized(m);
      maximized = m;
      changed(before);
    }).then(keep);
    void watchTiled((t) => {
      if (sameTiled(t, tiled)) return;
      const before = marginsFor(maximized, IS_TAURI, tiled);
      noteTiled(t);
      tiled = { ...t };
      changed(before);
    }).then(keep);
    return () => {
      gone = true;
      for (const s of stops) s();
    };
  });
</script>

<svelte:window {onresize} />

<div
  class="mixerlayer"
  data-mixer-layer
  style:clip-path="inset({margins.top}px {margins.right}px {margins.bottom}px {margins.left}px)"
>
  <div
    class="zoomroot"
    style:left="{margins.left}px"
    style:top="{margins.top}px"
    style:width="calc((100vw - {margins.left + margins.right}px) / var(--ui-zoom, 1))"
    style:height="calc((100vh - {margins.top + margins.bottom}px) / var(--ui-zoom, 1))"
  >
    {@render zoom()}
  </div>
  {@render layer?.()}
</div>
{#if anyMargin}
  <ResizeHandles {width} {height} {tiled} {margins} />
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
