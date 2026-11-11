<script lang="ts">
  /** The window's outer margin (chapter 50 §2, §5.13): the resize grips, at
   *  the corners and the middle of each side, and the dead zone that is the
   *  rest of the margin. The frame mounts this only while the margin exists
   *  (not maximised, inside the shell), outside the mixer layer, so the
   *  layer's clip does not hide it. Fixed-position, in real window px whatever
   *  the UI zoom.
   *
   *  On Linux the shell starts the resize itself, inside the press event, and
   *  the page never receives that press (chapter 30 §7.20); the request below
   *  is the fallback for every other case. */
  import { gripRects, type Margins, type Tiled } from "../lib/utils/grips";
  import { startResizeDragging, type ResizeEdge } from "../lib/window";

  /** The page's inner size in CSS px, the tiled edges and the margins in
   *  force (0 on a tiled edge: no margin, no dead zone, no grip there). */
  let { width, height, tiled, margins }: { width: number; height: number; tiled: Tiled; margins: Margins } = $props();
  const grips = $derived(gripRects(width, height, tiled));

  function onmousedown(e: MouseEvent, edge: ResizeEdge) {
    // Any press on a grip stays in the margin: it never reaches the mixer and
    // never starts a window move; only the left button resizes.
    e.preventDefault();
    e.stopPropagation();
    if (e.button !== 0) return;
    void startResizeDragging(edge);
  }

  /** A press in the dead zone does nothing: it does not resize, move the
   *  window or reach the mixer, and its default (focus, the web engine's own
   *  menu) is cancelled. It is not stopped, so open menus, which listen on the
   *  window, still close (chapter 50 §5.8). The grips use it for the web
   *  engine's own right-click menu. */
  const swallow = (e: Event) => e.preventDefault();

  // The whole window with the mixer area cut out (even-odd), as one element:
  // only the margin that remains on the untiled edges.
  const ring = $derived.by(() => {
    const { top: t, right: r, bottom: b, left: l } = margins;
    return `polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ${l}px ${t}px, ${l}px calc(100% - ${b}px), calc(100% - ${r}px) calc(100% - ${b}px), calc(100% - ${r}px) ${t}px, ${l}px ${t}px)`;
  });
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
      oncontextmenu={swallow}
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
