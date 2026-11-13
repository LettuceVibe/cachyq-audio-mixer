<script lang="ts">
  /** The profile chip and its menu (chapter 50 §4.1; chapter 10 §11). The
   *  list shows what the engine reports: profile commands are not
   *  optimistic. A rename in progress outlives the menu closing, as long as
   *  the name typed so far could be used. */
  import { tick } from "svelte";
  import { mixer } from "../lib/state/mixer.svelte";
  import { openMenu } from "../lib/state/ui.svelte";
  import { saveBoxState } from "../lib/utils/profileForm";
  import { canRename } from "../lib/utils/profiles";
  import PopMenu from "./PopMenu.svelte";

  let open = $state(false);
  let typed = $state("");
  let renaming = $state<string | null>(null);
  let draft = $state("");
  let field = $state<HTMLInputElement>();
  let armed = $state<string | null>(null);

  const sorted = $derived([...mixer.profiles].sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase())));
  const acceptable = $derived(renaming !== null && canRename(mixer.profiles, renaming, draft.trim()));
  const box = $derived(saveBoxState(typed, mixer.profiles, mixer.profileName));
  const typedBad = $derived(typed !== "" && !box.save);

  // Closing the menu disarms deletes and drops a rename that could not be used.
  $effect(() => {
    if (open) return;
    armed = null;
    if (renaming !== null && !canRename(mixer.profiles, renaming, draft.trim())) renaming = null;
  });

  async function startRename(name: string) {
    open = true;
    renaming = name;
    draft = name;
    await tick();
    field?.focus();
    field?.select();
  }

  function commitRename() {
    if (renaming === null || !acceptable) return false;
    const from = renaming;
    const to = draft.trim();
    renaming = null;
    if (to !== from) void mixer.renameProfile(from, to);
    return true;
  }

  function onfieldkey(e: KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      commitRename();
    } else if (e.key === "Escape") {
      // Cancels the rename only; the menu stays open.
      e.preventDefault();
      e.stopPropagation();
      renaming = null;
    }
  }

  function onfieldblur() {
    // Leaving the field keeps a usable name for later and drops any other.
    if (renaming !== null && !acceptable) renaming = null;
  }

  function load(name: string) {
    open = false;
    if (name !== mixer.profileName) void mixer.loadProfile(name);
  }

  function del(name: string) {
    if (armed !== name) {
      armed = name;
      return;
    }
    armed = null;
    void mixer.deleteProfile(name);
  }

  function rowMenu(e: MouseEvent, name: string) {
    openMenu(
      e,
      [
        { label: "Rename…", action: () => void startRename(name) },
        {
          label: name === mixer.profileName ? "Delete profile (switches to another)" : "Delete profile",
          danger: true,
          confirm: "Click again to delete",
          action: () => void mixer.deleteProfile(name),
        },
      ],
      name,
    );
  }

  function submit(kind: "save" | "full" | "mini") {
    const name = typed.trim();
    if (kind === "save") {
      if (!box.save) return;
      void mixer.saveProfileAs(name);
    } else {
      if (!(kind === "full" ? box.newFull : box.newMini)) return;
      void mixer.newProfile(name, kind === "mini");
    }
    typed = "";
    open = false;
  }
</script>

<PopMenu bind:open width={220}>
  {#snippet trigger()}
    <button class="chip" aria-haspopup="menu" aria-expanded={open} title="Profiles" onclick={() => (open = !open)}>
      <span class="pname">{mixer.profileName}</span>
      <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true"><path d="M2 3.5 5 6.5 8 3.5" fill="none" stroke="currentColor" stroke-width="1.25" /></svg>
    </button>
  {/snippet}
  <div class="phead">
    <div class="mlabel">Profiles</div>
    <!-- MINI / FULL for the open profile, made like Easy route's TOGGLE/HOLD
         (owner request, 2026-11-12). -->
    <button
      class="mode"
      class:mini={mixer.miniMode}
      role="switch"
      aria-checked={mixer.miniMode}
      aria-label="Layout: {mixer.miniMode ? 'Mini' : 'Full'}"
      title={mixer.miniMode ? "MINI: strips as rows. Click for FULL" : "FULL: strips as columns. Click for MINI"}
      onclick={() => void mixer.setMiniMode(!mixer.miniMode)}
    >
      <span class="word">{mixer.miniMode ? "MINI" : "FULL"}</span>
      <span class="knob"></span>
    </button>
  </div>
  {#each sorted as name (name)}
    <div class="prow" role="presentation" oncontextmenu={(e) => rowMenu(e, name)}>
      {#if renaming === name}
        <input
          bind:this={field}
          bind:value={draft}
          class="field rename"
          maxlength="64"
          spellcheck="false"
          aria-label="Profile name"
          aria-invalid={!acceptable}
          onkeydown={onfieldkey}
          onblur={onfieldblur}
        />
      {:else}
        <button class="mi pname" class:selected={name === mixer.profileName} onclick={() => load(name)}>{name}</button>
        <button class="iconbtn pencil" title="Rename" aria-label="Rename {name}" onclick={() => startRename(name)}>
          <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true"
            ><path d="M1.5 8.5 2 6.5 6.8 1.7l1.5 1.5L3.5 8z" fill="none" stroke="currentColor" stroke-width="1.1" /></svg
          >
        </button>
        <button
          class="iconbtn del"
          class:armed={armed === name}
          title={armed === name ? "Click again to delete" : "Delete"}
          aria-label="Delete {name}"
          onclick={() => del(name)}>{armed === name ? "DELETE?" : "×"}</button
        >
      {/if}
    </div>
  {/each}
  <div class="msep"></div>
  <div class="saveform">
    <input
      class="field"
      bind:value={typed}
      maxlength="64"
      placeholder="New profile name…"
      spellcheck="false"
      aria-label="New profile name"
      aria-invalid={typedBad}
      onkeydown={(e) => e.key === "Enter" && submit("save")}
    />
    <div class="buttons">
      <button class="outline-action" disabled={!box.save} onclick={() => submit("save")}>SAVE</button>
      <button class="outline-action" disabled={!box.newFull} onclick={() => submit("full")}>NEW FULL</button>
      <button class="outline-action" disabled={!box.newMini} onclick={() => submit("mini")}>NEW MINI</button>
    </div>
  </div>
</PopMenu>

<style>
  .chip {
    display: flex;
    align-items: center;
    gap: 6px;
    height: 22px;
    padding: 0 8px;
    background: color-mix(in srgb, var(--chip-fill) 90%, transparent);
    border: 1px solid var(--chip-edge);
    border-radius: 4px;
    font-size: 12px;
    color: var(--text-1);
    box-shadow: 0 0 5px color-mix(in srgb, var(--panel-glow) 45%, transparent);
  }
  .chip:hover {
    background: var(--bg-4);
  }
  .chip svg {
    flex: none;
    color: var(--neon);
  }
  .chip .pname {
    max-width: 140px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .phead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding-right: 6px;
  }
  /* MINI / FULL: the word sits on the side the knob is not on (as Easy
     route's TOGGLE / HOLD). */
  .mode {
    position: relative;
    flex: none;
    width: 46px;
    height: 15px;
    padding: 0;
    border: 1px solid var(--accent);
    border-radius: 8px;
    background: var(--bg-1);
    box-shadow: 0 0 4px var(--neon-glow);
    cursor: pointer;
  }
  .mode .word {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 6px;
    right: 15px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-family: var(--mono);
    font-size: 7.5px;
    font-weight: 600;
    letter-spacing: 0.06em;
    color: var(--text-1);
  }
  .mode .knob {
    position: absolute;
    top: 1.5px;
    right: 2px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--text-1);
    box-shadow: 0 0 4px var(--accent);
    transition: right 120ms, left 120ms;
  }
  .mode.mini .word {
    left: 15px;
    right: 6px;
  }
  .mode.mini .knob {
    right: auto;
    left: 2px;
  }
  .prow {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .prow .pname {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .prow .field {
    flex: 1 1 auto;
    margin: 1px 0;
  }
  .pencil {
    flex: none;
    width: 20px;
    height: 20px;
  }
  .del {
    flex: none;
    height: 20px;
    min-width: 20px;
    padding: 0 4px;
    font-family: var(--mono);
    font-weight: 500;
    font-size: 10px;
  }
  .del.armed {
    color: var(--mute);
  }
  .saveform {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 3px;
  }
  .saveform .field {
    background: var(--bg-2);
  }
  .buttons {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
  }
</style>
