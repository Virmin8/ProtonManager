<script lang="ts">
  import { onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api, type LibPrefs, type ServiceStatus } from "./api";
  import { app } from "./state.svelte";
  import BackupSettings from "./BackupSettings.svelte";
  import Storage from "./Storage.svelte";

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

  // --- startup and library ---
  let rootDraft = $state<string | null>(null);
  async function setPrefs(ch: Partial<LibPrefs>) {
    if (!app.lib) return;
    try {
      await api.setLibraryPrefs({ ...app.lib.prefs, ...ch });
      await app.loadLibrary();
    } catch (e) {
      app.fail(e);
    }
  }
  let keyDraft = $state("");
  let keyBusy = $state(false);
  async function saveKey(k: string) {
    keyBusy = true;
    try {
      await api.setSteamgriddbKey(k);
      keyDraft = "";
      await app.loadLibrary();
      app.note(k ? "SteamGridDB key saved. Find cover art now shows covers from SteamGridDB." : "SteamGridDB key removed", "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      keyBusy = false;
    }
  }
  async function setStartup(on: boolean) {
    try {
      await api.setAutostart(on);
      await app.loadLibrary();
      app.note(on ? "Proton Manager starts when you log in" : "Proton Manager no longer starts when you log in", "ok");
    } catch (e) {
      app.fail(e);
    }
  }
  /** How it opens at login: the window, minimized, or only its tray icon (which turns the tray on). */
  const startMode = $derived(app.lib?.prefs.start_in_tray && app.lib.prefs.tray ? "tray" : app.lib?.prefs.start_minimized ? "min" : "window");
  function setStartMode(m: string) {
    void setPrefs(m === "tray" ? { start_in_tray: true, start_minimized: false, tray: true } : { start_in_tray: false, start_minimized: m === "min" });
  }
  const defaultGroup = $derived(app.groups.find((g) => g.copies.some((c) => c.dir === app.lib?.default_proton))?.name ?? "");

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

  async function setOption(k: "hide_wineboot" | "notify" | "patch_wineland" | "own_shader_cache", v: boolean) {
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
    <h1 class="title">Settings</h1>
  </div>

  {#if app.lib}
    {@const lib = app.lib}
    <section class="card" aria-labelledby="start-h">
      <header class="sec-head"><div class="col" style="gap:4px"><h2 id="start-h">Startup and games</h2><p class="small muted">How Proton Manager starts, and where the games it runs keep their prefixes.</p></div></header>
      <label class="sec-row">
        <span class="txt"><span class="lbl">Start when I log in</span><span class="small muted">Adds Proton Manager to your desktop's autostart</span></span>
        <input class="switch" type="checkbox" checked={lib.autostart} onchange={(e) => setStartup(e.currentTarget.checked)} />
      </label>
      <label class="sec-row" class:dim={!lib.autostart}>
        <span class="txt"><span class="lbl">When it starts at login</span><span class="small muted">Opening it yourself always shows the window</span></span>
        <select class="field" value={startMode} onchange={(e) => setStartMode(e.currentTarget.value)}>
          <option value="window">Open the window</option>
          <option value="min">Open minimized</option>
          <option value="tray" disabled={!lib.tray_supported}>Only in the system tray</option>
        </select>
      </label>
      <label class="sec-row" class:dim={!lib.tray_supported}>
        <span class="txt"><span class="lbl">Show in the system tray</span><span class="small muted">{lib.tray_supported ? "An icon to open Proton Manager, play your recent games, stop a running one, or quit. On GNOME it needs the AppIndicator extension. Opening Proton Manager again always brings its window back." : "Needs libayatana-appindicator (sudo pacman -S libayatana-appindicator)"}</span></span>
        <input class="switch" type="checkbox" checked={lib.prefs.tray && lib.tray_supported} disabled={!lib.tray_supported} onchange={(e) => setPrefs(e.currentTarget.checked ? { tray: true } : { tray: false, start_in_tray: false })} />
      </label>
      <label class="sec-row" class:dim={!lib.prefs.tray || !lib.tray_supported}>
        <span class="txt"><span class="lbl">Closing the window keeps it in the tray</span><span class="small muted">Games keep running either way. Quit from the tray icon.</span></span>
        <input class="switch" type="checkbox" checked={lib.prefs.close_to_tray} disabled={!lib.prefs.tray || !lib.tray_supported} onchange={(e) => setPrefs({ close_to_tray: e.currentTarget.checked })} />
      </label>
      <div class="sec-row">
        <span class="txt"><span class="lbl">Prefix folder</span><span class="small muted">Each game's own prefix goes in a folder named after it here. Existing prefixes don't move.</span></span>
        <input class="field mono rootin" value={rootDraft ?? lib.prefs.prefix_root} placeholder={lib.prefix_root} oninput={(e) => (rootDraft = e.currentTarget.value)} onchange={() => { void setPrefs({ prefix_root: (rootDraft ?? "").trim() }); rootDraft = null; }} />
      </div>
      <label class="sec-row">
        <span class="txt"><span class="lbl">When importing games</span><span class="small muted">What happens to a game's existing prefix by default</span></span>
        <select class="field" value={lib.prefs.import_default} onchange={(e) => setPrefs({ import_default: e.currentTarget.value })}>
          <option value="keep">Keep in place (recommended)</option>
          <option value="move">Move into the prefix folder</option>
          <option value="copy">Copy into the prefix folder</option>
          <option value="fresh">Start with a new prefix</option>
        </select>
      </label>
      <label class="sec-row">
        <span class="txt"><span class="lbl">Proton for new games</span><span class="small muted">Games added without a Proton build use this</span></span>
        <select class="field" value={defaultGroup} onchange={(e) => { const g = app.groups.find((x) => x.name === e.currentTarget.value); const d = g ? app.dirForLibrary(g) : ""; void setPrefs({ default_proton: d ?? "" }); }}>
          {#if !defaultGroup}<option value="">{app.has("heroic") ? "Heroic's default" : "Not set"}</option>{/if}
          {#each app.groups as g (g.name)}<option value={g.name}>{g.label}</option>{/each}
        </select>
      </label>
      <div class="sec-row">
        <span class="txt"><span class="lbl">SteamGridDB key</span><span class="small muted">{lib.steamgriddb_key ? "Saved. Find cover art shows covers from SteamGridDB." : "Optional, free. With it, Find cover art shows many more covers. Sign in at steamgriddb.com and copy the key from Preferences, API."}</span></span>
        {#if lib.steamgriddb_key}
          <button class="btn sm" disabled={keyBusy} onclick={() => saveKey("")}>Remove key</button>
        {:else}
          <span class="keyrow">
            <button class="btn sm ghost" onclick={() => openUrl("https://www.steamgriddb.com/profile/preferences/api")}>Get a key</button>
            <input class="field mono keyin" type="password" autocomplete="off" placeholder="API key" bind:value={keyDraft} onkeydown={(e) => e.key === "Enter" && keyDraft.trim() && saveKey(keyDraft)} aria-label="SteamGridDB API key" />
            <button class="btn sm primary" disabled={keyBusy || !keyDraft.trim()} onclick={() => saveKey(keyDraft)}>{keyBusy ? "Checking…" : "Save"}</button>
          </span>
        {/if}
      </div>
    </section>
  {/if}

  {#if app.lib?.games.length}<BackupSettings />{/if}

  <Storage />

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
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Own shader cache for each game</span>
          <span class="small muted">Each of your games keeps its shaders in a folder of its own, with no size limit, so a big game can't push out another's. SCSKiller compiles into the same folder. A game that sets MESA_SHADER_CACHE_DIR itself keeps it. Games compile their shaders again once after turning this on or off.</span>
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.own_shader_cache} onchange={(e) => setOption("own_shader_cache", e.currentTarget.checked)} />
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
  .sec-row.dim .txt { opacity: 0.6; }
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
  .rootin { width: 320px; }
  .keyrow { display: flex; gap: 6px; align-items: center; }
  .keyin { width: 230px; }
</style>
