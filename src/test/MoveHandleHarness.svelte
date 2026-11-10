<script lang="ts">
  /** The top bar and the rack inside the frame's mixer layer, as the root
   *  mounts them (chapter 90 P-22). */
  import Frame from "../components/Frame.svelte";
  import StripRack from "../components/StripRack.svelte";
  import TopBar from "../components/TopBar.svelte";
</script>

<Frame>
  {#snippet zoom()}
    <div class="appcol">
      <TopBar />
      <StripRack />
    </div>
  {/snippet}
</Frame>
