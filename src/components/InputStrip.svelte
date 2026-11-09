<script lang="ts">
  /** One input column (chapter 50 §3–§4). Stub: only the root the rack needs. */
  import type { StripState } from "../lib/types";
  let { strip }: { strip: StripState } = $props();
</script>

<div class="strip"><span class="name">{strip.label}</span><div data-faders></div></div>
