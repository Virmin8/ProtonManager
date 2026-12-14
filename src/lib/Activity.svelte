<script lang="ts">
  import { app } from "./state.svelte";

  const time = (d: Date) => d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  let panel = $state<HTMLElement>();
  $effect(() => {
    if (app.activityOpen) panel?.focus();
  });
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" && app.activityOpen) app.activityOpen = false;
  }
</script>

<svelte:window onkeydown={onKey} />

{#if app.activityOpen}
  <button class="scrim" aria-label="Close activity" onclick={() => (app.activityOpen = false)}></button>
  <aside class="drawer" aria-labelledby="act-h" tabindex="-1" bind:this={panel}>
    <div class="dhead">
      <h2 id="act-h">Activity</h2>
      <span class="grow"></span>
      <button class="btn sm ghost" aria-label="Close" onclick={() => (app.activityOpen = false)}>×</button>
    </div>
    <div class="list">
      {#each app.log as l, i (i)}
        <div class="act">
          <span class="adot" class:okd={l.tone === "ok"} class:badd={l.tone === "bad"}></span>
          <div><div class="atext">{l.text}</div><div class="small muted">{time(l.at)}</div></div>
        </div>
      {:else}
        <div class="small muted">Changes and prefix updates show up here.</div>
      {/each}
    </div>
  </aside>
{/if}

<style>
  .scrim { position: fixed; inset: 0; background: rgba(20, 24, 40, 0.25); border: 0; z-index: 30; cursor: default; }
  .drawer { position: fixed; top: 0; right: 0; bottom: 0; width: min(400px, 92vw); background: var(--panel); border-left: 1px solid var(--line); box-shadow: -12px 0 40px rgba(20, 24, 40, 0.18); z-index: 31; display: flex; flex-direction: column; outline: 0; }
  .dhead { display: flex; align-items: center; padding: 16px 18px; border-bottom: 1px solid var(--line-soft); }
  .list { padding: 16px 18px; display: flex; flex-direction: column; gap: 12px; overflow-y: auto; }
  .act { display: flex; gap: 10px; }
  .adot { width: 8px; height: 8px; margin-top: 6px; flex: none; border-radius: 4px; background: var(--faint); }
  .adot.okd { background: var(--ok-dot); }
  .adot.badd { background: #d64545; }
  .atext { overflow-wrap: anywhere; }
</style>
