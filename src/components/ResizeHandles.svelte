<script lang="ts">
  /** Invisible edge/corner grips for the frameless window. Each asks the
   *  compositor to start a resize (same mechanism the top bar uses to move),
   *  and shows the matching resize cursor so the edges are discoverable.
   *  Hidden while maximized, and outside Tauri (browser mock). */
  import { onMount } from "svelte";
  import { IS_TAURI } from "../lib/ipc";
  import { startResizeDragging, watchMaximized, type ResizeEdge } from "../lib/window";

  let maximized = $state(false);
  onMount(() => {
    let stop: (() => void) | undefined;
    void watchMaximized((m) => (maximized = m)).then((s) => (stop = s));
    return () => stop?.();
  });

  const GRIPS: { edge: ResizeEdge; cls: string }[] = [
    { edge: "North", cls: "n" },
    { edge: "South", cls: "s" },
    { edge: "East", cls: "e" },
    { edge: "West", cls: "w" },
    { edge: "NorthEast", cls: "ne" },
    { edge: "NorthWest", cls: "nw" },
    { edge: "SouthEast", cls: "se" },
    { edge: "SouthWest", cls: "sw" },
  ];

  function onmousedown(e: MouseEvent, edge: ResizeEdge) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    void startResizeDragging(edge);
  }
</script>

{#if IS_TAURI && !maximized}
  {#each GRIPS as g (g.edge)}
    <!-- svelte-ignore a11y_no_static_element_interactions -- pointer-only window chrome -->
    <div class="grip {g.cls}" data-no-drag onmousedown={(e) => onmousedown(e, g.edge)}></div>
  {/each}
{/if}

<style>
  .grip {
    position: fixed;
    z-index: 1000; /* above panels and menus: the window edge always resizes */
    /* Outside the scaled .zoomroot: real window px whatever the UI zoom. */
    --edge: 6px;
    --corner: 12px;
  }
  .n,
  .s {
    left: var(--corner);
    right: var(--corner);
    height: var(--edge);
    cursor: ns-resize;
  }
  .n {
    top: 0;
  }
  .s {
    bottom: 0;
  }
  .e,
  .w {
    top: var(--corner);
    bottom: var(--corner);
    width: var(--edge);
    cursor: ew-resize;
  }
  .e {
    right: 0;
  }
  .w {
    left: 0;
  }
  .ne,
  .nw,
  .se,
  .sw {
    width: var(--corner);
    height: var(--corner);
  }
  .nw {
    top: 0;
    left: 0;
    cursor: nwse-resize;
  }
  .se {
    bottom: 0;
    right: 0;
    cursor: nwse-resize;
  }
  .ne {
    top: 0;
    right: 0;
    cursor: nesw-resize;
  }
  .sw {
    bottom: 0;
    left: 0;
    cursor: nesw-resize;
  }
</style>
