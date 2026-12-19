<script lang="ts">
  /** The gear and its menu (chapter 50 §4.1; chapter 10 §10). The
   *  switches keep the menu open; every other item closes it. */
  import { ipc } from "../lib/ipc";
  import { addStripItems } from "../lib/state/actions";
  import { mixer } from "../lib/state/mixer.svelte";
  import { prefs } from "../lib/state/prefs.svelte";
  import { ui } from "../lib/state/ui.svelte";
  import { quitApp, tray } from "../lib/state/tray.svelte";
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
        <!-- A gear outline: eight flat-topped teeth around a small round hole. -->
        <path
          d="M6.05 2.6L6.19 0.95L7.81 0.95L7.95 2.6A4.5 4.5 0 0 1 9.44 3.22L10.7 2.15L11.85 3.3L10.78 4.56A4.5 4.5 0 0 1 11.4 6.05L13.05 6.19L13.05 7.81L11.4 7.95A4.5 4.5 0 0 1 10.78 9.44L11.85 10.7L10.7 11.85L9.44 10.78A4.5 4.5 0 0 1 7.95 11.4L7.81 13.05L6.19 13.05L6.05 11.4A4.5 4.5 0 0 1 4.56 10.78L3.3 11.85L2.15 10.7L3.22 9.44A4.5 4.5 0 0 1 2.6 7.95L0.95 7.81L0.95 6.19L2.6 6.05A4.5 4.5 0 0 1 3.22 4.56L2.15 3.3L3.3 2.15L4.56 3.22A4.5 4.5 0 0 1 6.05 2.6Z"
          fill="none"
          stroke="currentColor"
          stroke-width="1.25"
          stroke-linejoin="round"
        />
        <circle cx="7" cy="7" r="1.9" fill="none" stroke="currentColor" stroke-width="1.25" />
      </svg>
    </button>
  {/snippet}
  <div class="mlabel">General</div>
  {@render toggle("Default output", mixer.takeDefaultOutput, () => mixer.setDefaultOutput(!mixer.takeDefaultOutput))}
  {@render toggle("Autostart", autostart, toggleAutostart)}
  <div class="mi switchrow easyrow">
    <span class="grow">Easy route</span>
    <button class="configure" onclick={() => run(() => (ui.easyRouteOpen = true))}>Configure</button>
    <button
      class="switchbtn"
      role="menuitemcheckbox"
      aria-checked={prefs.easyRoute.on}
      aria-label="Easy route"
      onclick={() => prefs.setEasyRoute(!prefs.easyRoute.on)}><span class="switch" class:on={prefs.easyRoute.on}></span></button
    >
  </div>
  <button class="mi" onclick={() => run(() => (ui.keyBindsOpen = true))}>Binds</button>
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
  {#if !tray.present}
    <!-- No tray icon, so no tray Quit (chapter 10 §10). -->
    <button class="mi" onclick={() => run(() => void quitApp())}>Quit</button>
  {/if}
</PopMenu>

<style>
  .gear {
    width: 28px;
    height: 24px;
    border-radius: 2px;
    color: var(--text-1);
  }
  .grow {
    flex: 1 1 auto;
    text-align: left;
  }
  .easyrow {
    gap: 6px;
  }
  .configure {
    flex: none;
    height: 18px;
    padding: 0 7px;
    border: 1px solid var(--border-1);
    border-radius: 2px;
    background: var(--bg-3);
    font-family: var(--mono);
    font-size: 9px;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--text-2);
  }
  .configure:hover {
    border-color: var(--accent);
    color: var(--text-1);
  }
  .switchbtn {
    flex: none;
    display: flex;
    padding: 2px 0;
    background: none;
    border: 0;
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
