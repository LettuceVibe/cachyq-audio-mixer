<script lang="ts">
  /** The MAIN APP tab's preview (chapter 50 §6.5; chapter 60 §7.10): a strip
   *  of the banner and a card corner with a group label, in the colours the
   *  MAIN APP rule gives for `color`. It takes no input. */
  import { mainTokens } from "../lib/utils/mainColor";
  import { cssVars } from "../lib/utils/cssVars";
  import Banner from "./Banner.svelte";

  let { color, dim = 0 }: { color: string; dim?: number } = $props();
  const vars = $derived(mainTokens(color, dim));
</script>

<div class="preview" use:cssVars={vars}>
  <div class="strip"><Banner {color} {dim} /></div>
  <div class="row">
    <span class="label">VIRTUAL</span>
    <div class="card"></div>
  </div>
</div>

<style>
  .preview {
    display: flex;
    flex-direction: column;
    gap: 8px;
    width: 100%;
    padding: 8px;
    background: var(--bg-0);
    border-radius: 2px;
  }
  .strip {
    position: relative;
    height: 34px;
  }
  .row {
    display: flex;
    align-items: flex-start;
    gap: 8px;
  }
  .label {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: 1 1 0;
    font-family: var(--mono);
    font-size: 10px;
    font-weight: 600;
    letter-spacing: 0.2em;
    color: var(--accent);
    text-shadow: 0 0 5px color-mix(in srgb, var(--neon-glow) 75%, transparent);
  }
  .label::after {
    content: "";
    flex: 1 1 0;
    height: 1px;
    background: var(--border-1);
  }
  .card {
    flex: none;
    width: 90px;
    height: 34px;
    background: linear-gradient(to top, color-mix(in srgb, var(--haze) 60%, transparent), transparent 70%), var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 5px;
    box-shadow: 0 0 6px color-mix(in srgb, var(--panel-glow) 35%, transparent);
  }
</style>
