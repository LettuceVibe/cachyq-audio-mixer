<script lang="ts">
  /** The frameless window's resize grips (chapter 50 §5.13): eight invisible
   *  grips in a 3 px band at the window's outer edge, L-shaped at the corners
   *  and over the middle third of each side. A left press on one asks the
   *  compositor to start a resize from that edge. Mounted outside the zoom
   *  root, so they are in real window px whatever the UI zoom. Not rendered
   *  while the window is maximised, nor outside the desktop shell. */
  import { IS_TAURI } from "../lib/ipc";
  import { gripRects } from "../lib/utils/grips";
  import { startResizeDragging, watchMaximized, type ResizeEdge } from "../lib/window";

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

  let width = $state(typeof window === "undefined" ? 0 : window.innerWidth);
  let height = $state(typeof window === "undefined" ? 0 : window.innerHeight);
  const grips = $derived(gripRects(width, height));

  function onresize() {
    width = window.innerWidth;
    height = window.innerHeight;
  }

  function onmousedown(e: MouseEvent, edge: ResizeEdge) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    void startResizeDragging(edge);
  }
</script>

<svelte:window {onresize} />

{#if IS_TAURI && !maximized}
  {#each grips as g (g.edge)}
    {#each g.rects as r, i (i)}
      <!-- svelte-ignore a11y_no_static_element_interactions -- pointer-only window chrome -->
      <div
        class="grip"
        data-edge={g.edge}
        data-no-drag
        style:left="{r.x}px"
        style:top="{r.y}px"
        style:width="{r.width}px"
        style:height="{r.height}px"
        style:cursor={g.cursor}
        onmousedown={(e) => onmousedown(e, g.edge)}
      ></div>
    {/each}
  {/each}
{/if}

<style>
  .grip {
    position: fixed;
    /* Above panels and menus: the window's edge always resizes. */
    z-index: 1000;
  }
</style>
