<script lang="ts">
  /** The root (chapter 60 §6.3). Start-up and the panels arrive in B4; this
   *  only mounts the kept components in their places. */
  import { mixer } from "./lib/state/mixer.svelte";
  import { ui } from "./lib/state/ui.svelte";
  import TopBar from "./components/TopBar.svelte";
  import StripRack from "./components/StripRack.svelte";
  import ColorsPanel from "./components/ColorsPanel.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";
  import ResizeHandles from "./components/ResizeHandles.svelte";
</script>

<div class="zoomroot">
  <TopBar />
  {#if mixer.connected}
    <StripRack />
  {:else}
    <div class="connecting">connecting…</div>
  {/if}
  {#if ui.colorsOpen}
    <ColorsPanel />
  {/if}
</div>
<ContextMenu />
<ResizeHandles />

<style>
  .zoomroot {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  .connecting {
    margin: auto;
    color: var(--text-2);
  }
</style>
