<script lang="ts">
  import { onMount } from "svelte";
  import { api, type ServiceStatus } from "./api";
  import { app } from "./state.svelte";

  let st = $state<ServiceStatus | null>(null);
  let disablePP = $state(true);
  let log = $state<string[]>([]);

  const LABELS: Record<string, [string, string]> = {
    "proton-prefix-sync.path": ["Sync after changes", "Updates prefixes when a Proton build or a game's Proton setting changes"],
    "proton-prefix-sync.timer": ["Sync every 6 hours", "A safety net in case a change was missed"],
    "proton-manager-update.timer": ["Keep Latest builds updated", "Checks hourly and updates the Latest folders in place, then syncs prefixes"],
  };

  async function load() {
    try {
      st = await api.serviceStatus();
    } catch (e) {
      app.fail(e);
    }
  }
  onMount(load);

  const ready = $derived(st && st.installed && st.service_uses_app && st.menu_entry);

  async function setup() {
    try {
      app.busy = true;
      log = await api.setupServices(disablePP);
      log.forEach((l) => app.note(l, "ok"));
      app.flash("Background services set up");
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
      await load();
    }
  }

  const needUpdate = $derived(app.games.filter((g) => g.state === "update").length);
  const doneNow = $derived(Object.values(app.live).filter((s) => s === "updated" || s === "failed").length);
  const failedNow = $derived(Object.values(app.live).filter((s) => s === "failed").length);
  // the list may have been slightly out of date when the run started
  const total = $derived(Math.max(app.syncTotal, Object.keys(app.live).length));
  const position = $derived(Math.min(doneNow + 1, total));

  async function setOption(k: "hide_wineboot" | "notify" | "patch_wineland", v: boolean) {
    try {
      await api.saveSettings({ [k]: v });
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  async function toggle(unit: string, on: boolean) {
    try {
      app.busy = true;
      await api.setUnit(unit, on);
      app.note(`${unit} ${on ? "enabled" : "disabled"}`, "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
      await load();
    }
  }
</script>

<div class="page">
  <div class="row">
    <button class="btn" onclick={() => (app.view = { name: "overview" })}>← Games</button>
    <h1 class="title">Settings</h1>
  </div>

  <section class="card" aria-labelledby="pfx-h">
    <header class="sec-head">
      <div class="col" style="gap:4px">
        <h2 id="pfx-h">Prefix updates</h2>
        <p class="small muted">After a Proton build changes, each game's prefix is updated (wineboot) so the game starts straight away. This runs by itself in the background.</p>
      </div>
      {#if app.syncing}
        <span class="pill info"><span class="dot"></span>{total ? `Updating ${position} of ${total}` : "Updating…"}</span>
      {:else if needUpdate}
        <span class="pill warn"><span class="dot"></span>{needUpdate} need{needUpdate === 1 ? "s" : ""} updating</span>
      {:else}
        <span class="pill ok"><span class="dot"></span>All up to date</span>
      {/if}
    </header>
    <div class="sec-row">
      <div class="txt">
        <span class="lbl">Update now</span>
        <span class="small muted">
          {#if app.syncing}{app.syncCurrent ? `Now: ${app.syncCurrent}` : "Starting…"}{doneNow ? ` · ${doneNow - failedNow} done` : ""}{failedNow ? ` · ${failedNow} failed` : ""}
          {:else}Update every prefix that needs it, at once. Running games are skipped.{/if}
        </span>
      </div>
      <button class="btn primary" disabled={app.syncing} onclick={() => app.sync(null)}>{app.syncing ? "Updating…" : "Update prefixes now"}</button>
    </div>
    {#if app.ov}
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Hide the wineboot window</span>
          <span class="small muted">Runs it on an invisible screen</span>
          {#if app.ov.settings.hide_wineboot && !app.ov.xvfb}<span class="small warnt">Needs xvfb-run: sudo pacman -S xorg-server-xvfb</span>{/if}
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.hide_wineboot} onchange={(e) => setOption("hide_wineboot", e.currentTarget.checked)} />
      </label>
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Notify per game</span>
          <span class="small muted">A desktop notification for each prefix updated or failed</span>
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.notify} onchange={(e) => setOption("notify", e.currentTarget.checked)} />
      </label>
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Patch Wineland for SCSKiller</span>
          <span class="small muted">Rewrites one line of Proton-Wineland's script after each update so SCSKiller can read it</span>
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.patch_wineland} onchange={(e) => setOption("patch_wineland", e.currentTarget.checked)} />
      </label>
    {/if}
  </section>

  {#if st}
    <section class="card" aria-labelledby="units-h">
      <header class="sec-head">
        <div class="col" style="gap:4px">
          <h2 id="units-h">Timers and triggers</h2>
          <p class="small muted">What runs by itself while Proton Manager is closed (systemd user units).</p>
        </div>
      </header>
      {#each st.units as u (u.name)}
        <label class="sec-row">
          <span class="txt">
            <span class="lbl">{LABELS[u.name]?.[0] ?? u.name}</span>
            <span class="small muted">{LABELS[u.name]?.[1]}</span>
            <span class="small muted"><span class="mono">{u.name}</span> · {u.enabled || "not installed"}{u.active ? `, ${u.active}` : ""}</span>
          </span>
          <input class="switch" type="checkbox" checked={u.enabled === "enabled"} disabled={app.busy || u.enabled === "not-found" || !u.enabled} onchange={(e) => toggle(u.name, e.currentTarget.checked)} />
        </label>
      {/each}
      {#if st.protonplus_timer}
        <label class="sec-row">
          <span class="txt">
            <span class="lbl">ProtonPlus update timer</span>
            <span class="small muted">Proton Manager keeps builds updated itself; turn this off before uninstalling ProtonPlus</span>
            <span class="small muted"><span class="mono">protonplus.timer</span></span>
          </span>
          <input class="switch" type="checkbox" checked={st.protonplus_timer} disabled={app.busy} onchange={(e) => toggle("protonplus.timer", e.currentTarget.checked)} />
        </label>
      {/if}
    </section>
  {/if}

  <section class="card" aria-labelledby="svc-h">
    <header class="sec-head">
      <div class="col" style="gap:4px">
        <h2 id="svc-h">Background services</h2>
        <p class="small muted">{st?.packaged ? "Points the systemd user units at the installed app and turns them on." : "Installs Proton Manager to ~/.local/bin, adds it to the app menu and points the systemd user units at it."} Existing unit files are backed up first.</p>
      </div>
      {#if st}
        {#if ready}<span class="pill ok"><span class="dot"></span>Set up</span>{:else}<span class="pill warn"><span class="dot"></span>Not set up</span>{/if}
      {/if}
    </header>
    {#if st}
      {#each [[st.installed, st.packaged ? "Installed from the package" : "Installed in ~/.local/bin", st.packaged ? "/usr/bin/proton-manager, updated with your system" : "The copy the background services run"], [st.menu_entry, "In the app menu", "So you can open it like any other app"], [st.service_uses_app, "Prefix sync service runs Proton Manager", st.service_uses_app ? "Not the old Python script" : "It still runs the old script"]] as [ok, lbl, sub] (lbl)}
        <div class="sec-row">
          <span class="txt"><span class="lbl">{lbl}</span><span class="small muted">{sub}</span></span>
          {#if ok}<span class="pill ok"><span class="dot"></span>Done</span>{:else}<span class="pill warn"><span class="dot"></span>Missing</span>{/if}
        </div>
      {/each}
      {#if st.protonplus_timer}
        <label class="sec-row">
          <span class="txt"><span class="lbl">Also turn off ProtonPlus's update timer</span><span class="small muted">When setting up</span></span>
          <input class="switch" type="checkbox" bind:checked={disablePP} />
        </label>
      {/if}
      <div class="sec-row">
        <span class="txt">
          <span class="lbl">{ready ? "Set up again" : "Set up"}</span>
          <span class="small muted">{ready ? "After rebuilding Proton Manager, to copy the new version in" : "Install the background services now"}</span>
        </span>
        <button class="btn primary" disabled={app.busy} onclick={setup}>{ready ? "Set up again" : "Set up background services"}</button>
      </div>
      {#if log.length}<pre class="mono small out">{log.join("\n")}</pre>{/if}
    {/if}
  </section>
</div>

<style>
  .page { max-width: 860px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 20px; }
  .title { font-family: var(--display); font-size: 20px; font-weight: 600; }
  p { margin: 0; line-height: 1.5; }
  .sec-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 16px 20px; border-bottom: 1px solid var(--line-soft); }
  .sec-row { display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 64px; padding: 12px 20px; border-bottom: 1px solid var(--line-soft); }
  .sec-row:last-child { border-bottom: 0; }
  label.sec-row { cursor: pointer; }
  .txt { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .lbl { font-weight: 500; }
  .warnt { color: var(--warn); }
  .out { margin: 0 20px 16px; padding: 10px; background: #f6f7f9; border-radius: 8px; white-space: pre-wrap; }
  /* checkboxes drawn as switches */
</style>
