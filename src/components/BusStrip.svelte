<script lang="ts">
  /** One bus column (chapter 50 §3–§4). Stub: only the root the rack needs. */
  import type { BusState } from "../lib/types";
  let { bus }: { bus: BusState } = $props();
</script>

<div class="strip"><span class="name">{bus.id} {bus.label}</span><div data-faders></div></div>
