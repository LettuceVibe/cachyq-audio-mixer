<script lang="ts">
  /** A strip's or bus's device menu (chapter 50 §5.10). Stub until B4. */
  import type { Target } from "../lib/types";
  let { target }: { target: Target } = $props();
</script>

<div class="devicemenu" data-target={JSON.stringify(target)}></div>
