<script lang="ts">
  /** The window's outer margin (chapter 50 §2, §5.13): the margin dead zone
   *  and the eight resize grips, which lie in the margin and nowhere else.
   *  The frame mounts this only while the margin exists (not maximised,
   *  inside the shell), outside the mixer layer, so the layer's clip does not
   *  hide it. Fixed-position, in real window px whatever the UI zoom. */
  import { OUTER_MARGIN, gripRects } from "../lib/utils/grips";
  import { startResizeDragging, type ResizeEdge } from "../lib/window";

  /** The page's inner size in CSS px. */
  let { width, height }: { width: number; height: number } = $props();
  const grips = $derived(gripRects(width, height));

  function onmousedown(e: MouseEvent, edge: ResizeEdge) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    void startResizeDragging(edge);
  }

  /** A press in the dead zone does nothing: it does not resize, move the
   *  window or reach the mixer, and its default (focus, the web engine's own
   *  menu) is cancelled. It is not stopped, so open menus, which listen on the
   *  window, still close (chapter 50 §5.8). */
  const swallow = (e: Event) => e.preventDefault();

  // The whole window with the mixer area cut out (even-odd), as one element.
  const m = OUTER_MARGIN;
  const ring = `polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ${m}px ${m}px, ${m}px calc(100% - ${m}px), calc(100% - ${m}px) calc(100% - ${m}px), calc(100% - ${m}px) ${m}px, ${m}px ${m}px)`;
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -- pointer-only window chrome -->
<div
  class="deadzone"
  data-deadzone
  data-no-drag
  style:clip-path={ring}
  onpointerdown={swallow}
  onmousedown={swallow}
  onmouseup={swallow}
  oncontextmenu={swallow}
></div>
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

<style>
  .deadzone {
    position: fixed;
    inset: 0;
    z-index: 999;
    cursor: default;
  }
  .grip {
    position: fixed;
    /* Above everything else, the dead zone included. */
    z-index: 1000;
  }
</style>
