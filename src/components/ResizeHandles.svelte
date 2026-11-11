<script lang="ts">
  /** The window's resize grips (chapter 50 §2, §5.13): they cover the whole
   *  outer margin and nothing else, so the window resizes from anywhere along
   *  an edge and from every corner, and never from the mixer. The frame mounts
   *  this only while the margin exists (not maximised, inside the shell),
   *  outside the mixer layer, so the layer's clip does not hide it.
   *  Fixed-position, in real window px whatever the UI zoom.
   *
   *  On Linux the shell starts the resize itself, inside the press event, and
   *  the page never receives that press (chapter 30 §7.20); the request below
   *  is the fallback for every other case. */
  import { gripRects, type Tiled } from "../lib/utils/grips";
  import { startResizeDragging, type ResizeEdge } from "../lib/window";

  /** The page's inner size in CSS px and the tiled edges (a tiled edge has no
   *  margin and no grip). */
  let { width, height, tiled }: { width: number; height: number; tiled: Tiled } = $props();
  const grips = $derived(gripRects(width, height, tiled));

  function onmousedown(e: MouseEvent, edge: ResizeEdge) {
    // Any press on a grip stays in the margin: it never reaches the mixer and
    // never starts a window move; only the left button resizes.
    e.preventDefault();
    e.stopPropagation();
    if (e.button !== 0) return;
    void startResizeDragging(edge);
  }

  /** The web engine's own right-click menu does not open over the margin. */
  const swallow = (e: Event) => e.preventDefault();
</script>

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
      oncontextmenu={swallow}
    ></div>
  {/each}
{/each}

<style>
  .grip {
    position: fixed;
    /* Above everything else. */
    z-index: 1000;
  }
</style>
