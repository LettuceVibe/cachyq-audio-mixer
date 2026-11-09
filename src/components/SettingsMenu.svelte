<script lang="ts">
  /** The gear and its menu (chapter 50 §4.1; chapter 10 §10). The two
   *  switches keep the menu open; every other item closes it. */
  import { ipc } from "../lib/ipc";
  import { addStripItems } from "../lib/state/actions";
  import { mixer } from "../lib/state/mixer.svelte";
  import { ui } from "../lib/state/ui.svelte";
  import PopMenu from "./PopMenu.svelte";

  let open = $state(false);
  let autostart = $state(false);
  let resetArmed = $state(false);

  $effect(() => {
    if (!open) {
      resetArmed = false;
      return;
    }
    ipc.getAutostart().then(
      (on) => (autostart = on),
      () => undefined,
    );
  });

  function toggleAutostart() {
    const next = !autostart;
    autostart = next;
    ipc.setAutostart(next).catch(() => {
      // The entry could not be written: show what is really there.
      ipc.getAutostart().then((on) => (autostart = on), () => undefined);
    });
  }

  function run(action: () => void) {
    open = false;
    action();
  }

  function resetMixer() {
    if (!resetArmed) {
      resetArmed = true;
      return;
    }
    run(() => void mixer.resetMixer());
  }
</script>

{#snippet toggle(label: string, on: boolean, flip: () => void)}
  <button class="mi switchrow" role="menuitemcheckbox" aria-checked={on} onclick={flip}>
    <span class="grow">{label}</span>
    <span class="switch" class:on></span>
  </button>
{/snippet}

<PopMenu bind:open width={210} align="right">
  {#snippet trigger()}
    <button class="gear iconbtn" title="Settings" aria-label="Settings" aria-haspopup="menu" aria-expanded={open} onclick={() => (open = !open)}>
      <svg viewBox="0 0 14 14" width="14" height="14" aria-hidden="true">
        <circle cx="7" cy="7" r="2.6" fill="none" stroke="currentColor" stroke-width="1.25" />
        <path
          d="M7 1.2v2M7 10.8v2M1.2 7h2M10.8 7h2M2.9 2.9l1.4 1.4M9.7 9.7l1.4 1.4M2.9 11.1l1.4-1.4M9.7 4.3l1.4-1.4"
          stroke="currentColor"
          stroke-width="1.25"
          stroke-linecap="round"
        />
      </svg>
    </button>
  {/snippet}
  <div class="mlabel">General</div>
  {@render toggle("Default output", mixer.takeDefaultOutput, () => mixer.setDefaultOutput(!mixer.takeDefaultOutput))}
  {@render toggle("Autostart", autostart, toggleAutostart)}
  <div class="msep"></div>
  <div class="mlabel">Inputs</div>
  {#each addStripItems() as item (item.label)}
    <button class="mi" onclick={() => run(item.action)}>{item.label}</button>
  {/each}
  <div class="msep"></div>
  <div class="mlabel">Appearance</div>
  <button class="mi" onclick={() => run(() => (ui.colorsOpen = true))}>Colors…</button>
  <div class="msep"></div>
  <div class="mlabel">Engine</div>
  <button class="mi" onclick={() => run(() => void mixer.restartEngine())}>Restart audio engine</button>
  <button class="mi danger" onclick={resetMixer}>{resetArmed ? "Click again to reset" : "Reset mixer to defaults"}</button>
</PopMenu>

<style>
  .gear {
    width: 28px;
    height: 24px;
    color: var(--text-2);
  }
  .grow {
    flex: 1 1 auto;
    text-align: left;
  }
  .switch {
    position: relative;
    flex: none;
    width: 24px;
    height: 13px;
    border-radius: 7px;
    background: var(--bg-1);
    border: 1px solid var(--border-1);
    transition:
      background 120ms,
      border-color 120ms;
  }
  .switch::after {
    content: "";
    position: absolute;
    top: 1px;
    left: 1px;
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--text-3);
    transition:
      transform 120ms,
      background 120ms;
  }
  .switch.on {
    background: var(--accent-glow);
    border-color: var(--accent);
  }
  .switch.on::after {
    transform: translateX(11px);
    background: var(--accent);
  }
</style>
