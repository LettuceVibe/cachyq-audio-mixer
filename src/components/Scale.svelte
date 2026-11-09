<script lang="ts">
  /** The dB scale beside a vertical fader (chapter 50 §4.6): ticks centred
   *  on the heights the fader's handle centre takes for those gains. */
  import { posFromDb } from "../lib/utils/fader";

  const TICKS = [12, 6, 0, -6, -12, -20, -30, -40, -60].map((db) => ({
    db,
    top: (1 - posFromDb(db)) * 100,
    label: String(Math.abs(db)),
  }));
</script>

<div class="scale" aria-hidden="true">
  {#each TICKS as t (t.db)}
    <div class="tick" class:unity={t.db === 0} style:top="{t.top}%">
      <span>{t.label}</span><i></i>
    </div>
  {/each}
</div>

<style>
  .scale {
    position: relative;
    flex: none;
    width: 23px;
    height: 100%;
    min-height: var(--fader-h);
    pointer-events: none;
  }
  .tick {
    position: absolute;
    right: 0;
    display: flex;
    align-items: center;
    gap: 3px;
    transform: translateY(-50%);
    font-family: var(--mono);
    font-weight: 500;
    font-size: 9px;
    line-height: 1;
    color: var(--text-3);
  }
  i {
    display: block;
    width: 4px;
    height: 1px;
    background: var(--border-1);
  }
  .unity {
    color: var(--text-2);
  }
  .unity i {
    width: 7px;
    background: var(--text-3);
  }
</style>
