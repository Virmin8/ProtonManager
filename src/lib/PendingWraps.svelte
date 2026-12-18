<script lang="ts">
  // MangoHud/GameMode/OptiScaler changes waiting for Steam or Heroic to close: shown on every page
  // where those switches are, so a switch that moved is never taken for one already saved.
  import { app } from "./state.svelte";

  let { card = false }: { card?: boolean } = $props();
  const ps = $derived(Object.values(app.pendingWraps));
  const who = $derived([ps.some((p) => p.target.src === "steam") ? "Steam" : "", ps.some((p) => p.target.src === "heroic") ? "Heroic" : ""].filter(Boolean).join(" and "));
</script>

{#if app.pendingWrapCount}
  <div class="waitbar" class:card role="status">
    <span><strong>{app.pendingWrapCount} MangoHud/GameMode/OptiScaler change{app.pendingWrapCount === 1 ? "" : "s"} not yet saved</strong>: {who} {who.includes("and") ? "are" : "is"} running and must restart before the settings can be saved.</span>
    <span class="grow"></span>
    <button class="btn sm ghost" onclick={() => app.discardWraps()}>Discard</button>
    <button class="btn sm primary" disabled={app.busy} onclick={() => app.applyWraps()}>Restart {who} and apply</button>
  </div>
{/if}

<style>
  .waitbar { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 10px 16px; background: var(--warn-soft); border-bottom: 1px solid var(--warn-edge); color: var(--warn); font-size: 13px; }
  .waitbar.card { border: 1px solid var(--warn-edge); border-radius: 10px; margin-bottom: 12px; }
</style>
