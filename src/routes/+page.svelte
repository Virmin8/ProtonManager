<script lang="ts">
  import { onMount } from "svelte";
  import { api, newer, type AppUpdate, onChanged } from "$lib/api";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { app } from "$lib/state.svelte";
  import Games from "$lib/Games.svelte";
  import Library from "$lib/Library.svelte";
  import Builds from "$lib/Builds.svelte";
  import Activity from "$lib/Activity.svelte";
  import LaunchSettings from "$lib/LaunchSettings.svelte";
  import BuildDefaults from "$lib/BuildDefaults.svelte";
  import Install from "$lib/Install.svelte";
  import Settings from "$lib/Settings.svelte";
  import RemoveBuild from "$lib/RemoveBuild.svelte";
  import SettingsGuide from "$lib/SettingsGuide.svelte";

  let dialog = $state<HTMLDialogElement>();

  onMount(() => {
    app.refresh().then(async () => {
      void app.loadUpscalers();
      const start = await api.startView();
      if (!start) return;
      const [view, sel] = start.split(";");
      if (sel) app.setSelection(sel.split(","));
      if (view === "launch") app.view = { name: "launch" };
      else if (view === "games") app.view = { name: "games" };
      else if (view?.startsWith("library:")) { app.view = { name: "library" }; const [mode, game, at] = view.slice(8).split(":"); app.libView = mode === "list" ? "list" : "grid"; if (game?.startsWith("@")) app.libDialog = game.slice(1); const g = game && !game.startsWith("@") && app.games.find((x) => x.name.toLowerCase().includes(game.toLowerCase())); if (g) app.libOpen = `${g.src}:${g.id}`; if (g && at === "end") setTimeout(() => document.querySelector(".panel .body")?.scrollTo(0, 1e6), 1500); if (g && at === "remove") setTimeout(() => document.querySelector<HTMLButtonElement>(".panel .warnbtn")?.click(), 1500); }
      else if (view?.startsWith("build:")) app.view = { name: "build", dir: view.slice(6) };
      else if (view?.startsWith("install")) app.view = { name: "install", source: view.split(":")[1] };
      else if (view?.startsWith("settings")) { app.view = { name: "settings" }; if (view === "settings:backups") setTimeout(() => document.getElementById("bk-h")?.scrollIntoView(), 2500); if (view === "settings:disk") { app.measureNow = true; setTimeout(() => document.getElementById("disk-h")?.scrollIntoView(), 4000); } }
      else if (view === "builds") app.view = { name: "builds" };
      else if (view === "activity") app.activityOpen = true;
      else if (view?.startsWith("guide")) { if (view === "guide:rec") localStorage.setItem("pm.guideShow", "rec"); app.view = { name: "guide", build: view === "guide:rec" ? undefined : view.split(":")[1] }; }
      else if (view === "open") { app.view = { name: "games" }; app.expandAll = true; }
      else if (view?.startsWith("remove:")) { const b = app.builds.find((b) => b.dir === view.slice(7)); app.removing = b ? [b] : null; }
    });
    app.checkUpdates(false);
    checkApp();
    const offs = [
      api.onInstall((e) => app.onInstall(e)),
      api.onGameStarted(() => void app.loadLibrary()),
      api.onGameExit((e) => app.onGameExit(e)),
      api.onProtonSuspect((e) => void app.onProtonSuspect(e)),
      api.onRolledBack((e) => app.onRolledBack(e)),
      api.onPrefixCreated((e) => app.onPrefixCreated(e)),
      api.onInstallerExit((e) => app.onInstallerExit(e)),
      api.onTrayError((m) => app.fail(m)),
      api.onBackupProgress((p) => app.onBackupProgress(p)),
      api.onSyncEvent((e) => app.onSyncEvent(e)),
      api.onSyncDone((r) => {
        app.syncing = false;
        if (r) {
          const parts = [];
          if (r.done.length) parts.push(`${r.done.length} updated`);
          if (r.failed.length) parts.push(`${r.failed.length} failed`);
          if (r.skipped.length) parts.push(`${r.skipped.length} skipped`);
          app.flash(parts.length ? `Prefix sync: ${parts.join(", ")}` : "All prefixes were already up to date", r.failed.length ? "bad" : "ok");
        }
        app.refresh().then(() => (app.live = {}));
      }),
    ];
    const onFocus = () => { if (!app.busy && !app.syncing) app.refresh(); };
    window.addEventListener("focus", onFocus);
    // pick up changes made in the background (hourly build updates, prefix syncs from the service)
    // the GitHub check is cached for 6 hours; this mostly notices pacman having installed a new version
    const tick = setInterval(() => { if (!document.hidden) { onFocus(); checkApp(); } }, 60_000);
    // Whatever changes something brings every screen up to date straight away; changes made outside
    // (in Steam or Heroic, by the background service, from the tray) are noticed within seconds.
    onChanged(() => app.refreshSoon());
    const watch = setInterval(() => { if (!document.hidden && !app.busy && !app.syncing) void app.checkChanged(); }, 3000);
    return () => {
      window.removeEventListener("focus", onFocus);
      clearInterval(tick);
      clearInterval(watch);
      offs.forEach((p) => p.then((off) => off()));
    };
  });

  $effect(() => {
    if (app.ask && dialog && !dialog.open) dialog.showModal();
    if (!app.ask && dialog?.open) dialog.close();
  });

  function answer(ok: boolean) {
    app.ask?.resolve(ok);
    app.ask = null;
  }

  let appUp = $state<AppUpdate | null>(null);
  function checkApp() {
    api.appUpdate().then((u) => (appUp = u)).catch(() => {});
  }
  // pacman installed a newer version under the running app: offer to restart into it
  const installedNewer = $derived(appUp?.installed && newer(appUp.installed, appUp.current) ? appUp.installed : null);
  const releaseNewer = $derived(!installedNewer && appUp?.latest && newer(appUp.latest, appUp.current) ? appUp.latest : null);

  const needUpdate = $derived(app.games.filter((g) => g.state === "update").length);

  /** Which sidebar section the current page belongs to. */
  const section = $derived(
    ({ library: "library", games: "games", launch: "games", builds: "builds", build: "builds", install: "builds", guide: "guide", settings: "settings" } as const)[app.view.name],
  );
  const nav = $derived([
    { id: "library", label: "Games", count: app.games.filter((g) => g.src !== "heroic").length, badge: "", go: () => (app.view = { name: "library" }) },
    { id: "games", label: "Game settings", count: app.games.length, badge: needUpdate ? `${needUpdate}` : "", go: () => (app.view = { name: "games" }) },
    { id: "builds", label: "Proton builds", count: app.groups.length, badge: app.updates.length ? `${app.updates.length}` : "", go: () => (app.view = { name: "builds" }) },
    { id: "guide", label: "Proton options", count: null, badge: "", go: () => (app.view = { name: "guide" }) },
    { id: "settings", label: "Settings", count: null, badge: "", go: () => (app.view = { name: "settings" }) },
  ]);
</script>

<div class="shell">
  <nav class="side" aria-label="Sections">
    <div class="brandrow">
      <div class="logo" aria-hidden="true">P</div>
      <span class="brand">Proton Manager</span>
    </div>

    <ul class="nav">
      {#each nav as n (n.id)}
        <li>
          <button class="navbtn" class:on={section === n.id} aria-current={section === n.id ? "page" : undefined} onclick={n.go}>
            <span class="ico" aria-hidden="true">
              {#if n.id === "library"}<svg viewBox="0 0 24 24"><rect x="3" y="7" width="18" height="11" rx="4" /><path d="M8 11v3M6.5 12.5h3M15.5 12h.01M17.5 14h.01" /></svg>
              {:else if n.id === "games"}<svg viewBox="0 0 24 24"><path d="M14.7 6.3a4 4 0 0 0-5.4 5.4L3.5 17.5l3 3 5.8-5.8a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.3-.6-.6-2.3z" /></svg>
              {:else if n.id === "builds"}<svg viewBox="0 0 24 24"><path d="M12 3 3 7.5l9 4.5 9-4.5z" /><path d="m3 12 9 4.5 9-4.5M3 16.5 12 21l9-4.5" /></svg>
              {:else if n.id === "guide"}<svg viewBox="0 0 24 24"><path d="M4 6h10M4 12h16M4 18h7" /><circle cx="17" cy="6" r="2" /><circle cx="14" cy="18" r="2" /></svg>
              {:else}<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3" /><path d="M12 3v3M12 18v3M3 12h3M18 12h3M5.6 5.6l2.1 2.1M16.3 16.3l2.1 2.1M5.6 18.4l2.1-2.1M16.3 7.7l2.1-2.1" /></svg>{/if}
            </span>
            <span class="nlabel">{n.label}</span>
            {#if n.badge}<span class="nbadge" title={n.id === "games" ? "Prefixes to update" : "Build updates"}>{n.badge}</span>
            {:else if n.count !== null}<span class="ncount">{n.count}</span>{/if}
          </button>
        </li>
      {/each}
    </ul>

    <span class="grow"></span>

    <div class="status">
      {#if installedNewer}
        <button class="pill ok as-btn wide" title="Your system update installed it; restart to use it" onclick={() => api.restartApp().catch((e) => app.fail(e))}>{installedNewer} installed · Restart</button>
      {:else if releaseNewer && appUp}
        <button class="pill info as-btn wide" title={appUp.packaged ? "It comes with your next system update (sudo pacman -Syu). Click for what's new." : "Click for what's new and the download"} onclick={() => appUp && openUrl(appUp.url)}>Proton Manager {releaseNewer} is out</button>
      {/if}
      {#if app.syncing}
        <span class="stline info"><span class="dot"></span>Updating prefixes{app.syncOf ? ` ${Math.min(app.syncDone + 1, app.syncOf)} of ${app.syncOf}` : "…"}</span>
      {:else if app.ov}
        {#if needUpdate}
          <span class="stline warn"><span class="dot"></span>{needUpdate} prefix{needUpdate === 1 ? "" : "es"} to update</span>
        {:else}
          <span class="stline ok"><span class="dot"></span>All {app.games.length} games ready</span>
        {/if}
      {/if}
      {#if app.ov}
        {@const st = [app.has("steam") ? `Steam ${app.ov.steam_running ? "running" : "closed"}` : "", app.has("heroic") ? `Heroic ${app.ov.heroic_running ? "running" : "closed"}` : ""].filter(Boolean)}
        {#if st.length}<span class="stline dim">{st.join(" · ")}</span>{/if}
      {/if}
      <button class="btn primary wide" onclick={() => app.sync(null)} disabled={app.syncing}>{app.syncing ? "Updating prefixes…" : "Update prefixes"}</button>
      <div class="row tools">
        <button class="btn sm ghost" onclick={() => (app.activityOpen = true)}>Activity{app.log.length ? ` · ${app.log.length}` : ""}</button>
        <span class="grow"></span>
        <button class="btn sm ghost" title="Read games, builds and their upscalers again" onclick={() => { void app.refresh(); void app.loadUpscalers(); }} disabled={app.busy}>Refresh</button>
      </div>
      {#if appUp}<span class="ver small">v{appUp.current}</span>{/if}
    </div>
  </nav>

  <main>
    {#if app.view.name === "library"}
      <Library />
    {:else if app.view.name === "games"}
      <Games />
    {:else if app.view.name === "builds"}
      <Builds />
    {:else if app.view.name === "launch"}
      <LaunchSettings />
    {:else if app.view.name === "build"}
      <BuildDefaults dir={app.view.dir} />
    {:else if app.view.name === "install"}
      {#key app.view.source}<Install source={app.view.source} />{/key}
    {:else if app.view.name === "settings"}
      <Settings />
    {:else if app.view.name === "guide"}
      {#key app.view.build}<SettingsGuide build={app.view.build} />{/key}
    {/if}
  </main>
</div>

<Activity />

<dialog bind:this={dialog} oncancel={(e) => { e.preventDefault(); answer(false); }}>
  {#if app.ask}
    <h2>{app.ask.title}</h2>
    <p>{app.ask.body}</p>
    {#if app.ask.options?.length}
      <div class="askopts">
        {#each app.ask.options as o (o.id)}
          <label class="askopt" class:dim={o.disabled}>
            <input type="checkbox" bind:checked={o.checked} disabled={o.disabled} />
            <span class="col" style="gap:1px"><span>{o.label}</span>{#if o.hint}<span class="small muted">{o.hint}</span>{/if}</span>
          </label>
        {/each}
      </div>
    {/if}
    <div class="row" style="justify-content:flex-end">
      <button class="btn" onclick={() => answer(false)}>Cancel</button>
      <button class="btn primary" onclick={() => answer(true)}>{app.ask.confirm}</button>
    </div>
  {/if}
</dialog>

{#if app.removing}{#key app.removing.map((b) => b.dir).join("|")}<RemoveBuild builds={app.removing} />{/key}{/if}
{#if app.busy}<div class="busy" aria-live="polite">{app.busyText || "Working…"}</div>{/if}
{#if app.toast}
  <div class="toast" class:bad={app.toast.tone === "bad"} role="status">
    <span>{app.toast.text}</span>
    <button class="btn sm ghost" aria-label="Dismiss" onclick={() => (app.toast = null)}>×</button>
  </div>
{/if}

<style>
  .shell { display: flex; min-height: 100vh; }
  .side { position: sticky; top: 0; height: 100vh; width: 232px; flex: none; display: flex; flex-direction: column; gap: 6px; padding: 18px 14px 14px; background: var(--panel); border-right: 1px solid var(--line); overflow-y: auto; }
  main { flex: 1; min-width: 0; }
  .brandrow { display: flex; align-items: center; gap: 10px; padding: 0 6px 16px; }
  .logo { width: 30px; height: 30px; border-radius: 8px; background: var(--accent); color: #fff; display: flex; align-items: center; justify-content: center; font-family: var(--display); font-weight: 600; flex: none; }
  .brand { font-family: var(--display); font-size: 17px; font-weight: 600; }
  .nav { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .navbtn { width: 100%; display: flex; align-items: center; gap: 10px; height: 38px; padding: 0 10px; border: 0; border-radius: 9px; background: transparent; color: var(--ink); font: inherit; font-size: 14px; cursor: pointer; text-align: left; }
  .navbtn:hover { background: #f3f4f7; }
  .navbtn.on { background: var(--accent-soft); color: var(--accent-ink); font-weight: 600; }
  .navbtn:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  .ico svg { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; display: block; }
  .ico { color: var(--muted); }
  .navbtn.on .ico { color: var(--accent); }
  .nlabel { flex: 1; }
  .ncount { font-size: 12px; color: var(--faint); }
  .nbadge { font-size: 11px; font-weight: 600; min-width: 20px; height: 20px; padding: 0 6px; border-radius: 10px; background: var(--warn-soft); color: var(--warn); display: inline-flex; align-items: center; justify-content: center; }
  .status { display: flex; flex-direction: column; gap: 8px; padding: 12px 6px 0; border-top: 1px solid var(--line-soft); }
  .stline { display: flex; align-items: center; gap: 7px; font-size: 12px; }
  .stline.ok { color: var(--ok); }
  .stline.warn { color: var(--warn); }
  .stline.info { color: var(--accent-ink); }
  .stline.dim { color: var(--muted); }
  .wide { width: 100%; justify-content: center; }
  .tools { gap: 4px; margin: 0 -6px; }
  .ver { color: var(--faint); }
  dialog { border: 1px solid var(--line); border-radius: 14px; padding: 22px; max-width: 460px; box-shadow: 0 20px 60px rgba(20, 24, 40, 0.25); }
  dialog::backdrop { background: rgba(20, 24, 40, 0.35); }
  dialog p { color: var(--muted); line-height: 1.5; }
  .askopts { display: flex; flex-direction: column; gap: 10px; margin: 4px 0 18px; }
  .askopt { display: flex; align-items: flex-start; gap: 10px; cursor: pointer; }
  .askopt input { margin-top: 3px; }
  .askopt.dim { opacity: 0.6; cursor: default; }
  .askopt .small { overflow-wrap: anywhere; }
  .toast { position: fixed; bottom: 20px; left: calc(50% + 116px); transform: translateX(-50%); display: flex; align-items: center; gap: 8px; max-width: min(720px, 80vw); padding: 8px 8px 8px 16px; border-radius: 12px; background: var(--ink); color: #fff; box-shadow: 0 12px 32px rgba(0, 0, 0, 0.25); z-index: 20; }
  .toast.bad { background: #8f2424; }
  .toast .btn { color: #fff; }
  .as-btn { border: 0; cursor: pointer; }
  .busy { position: fixed; top: 16px; right: 24px; padding: 6px 12px; border-radius: 8px; background: var(--ink); color: #fff; font-size: 12px; z-index: 20; }
</style>
