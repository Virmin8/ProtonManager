<script lang="ts">
  import { onMount } from "svelte";
  import { api, newer, type AppUpdate, onChanged } from "$lib/api";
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

  // Below this width the sidebar folds into an icon rail (the same breakpoint as in the styles below).
  const narrow = window.matchMedia("(max-width: 1100px)");
  let compact = $state(narrow.matches);
  narrow.addEventListener("change", (e) => (compact = e.matches));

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
      else if (view?.startsWith("settings")) { app.view = { name: "settings" }; if (view === "settings:backups") setTimeout(() => document.getElementById("bk-h")?.scrollIntoView(), 2500); if (view === "settings:disk") { setTimeout(() => document.getElementById("disk-h")?.scrollIntoView(), 4000); } }
      else if (view === "builds") app.view = { name: "builds" };
      else if (view === "activity") app.activityOpen = true;
      else if (view?.startsWith("guide")) { if (view === "guide:rec") localStorage.setItem("pm.guideShow", "rec"); app.view = { name: "guide", build: view === "guide:rec" ? undefined : view.split(":")[1] }; }
      else if (view === "open") { app.view = { name: "games" }; app.expandAll = true; }
      else if (view?.startsWith("remove:")) { const b = app.builds.find((b) => b.dir === view.slice(7)); app.removing = b ? [b] : null; }
    });
    app.checkUpdates(false);
    checkApp();
    const idle = () => !app.busy && !app.syncing;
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
      api.onDiskChanged(() => { if (idle()) void app.checkChanged(); }),
      api.onSyncDone((r) => {
        app.syncing = false;
        if (r) {
          const parts = [];
          if (r.done.length) parts.push(`${r.done.length} updated`);
          if (r.failed.length) parts.push(`${r.failed.length} failed`);
          if (r.skipped.length) parts.push(`${r.skipped.length} skipped`);
          app.flash(parts.length ? `Prefix updates: ${parts.join(", ")}` : "All prefixes are up to date", r.failed.length ? "bad" : "ok");
        }
        app.refresh().then(() => (app.live = {}));
      }),
    ];
    // back in the window: refresh if anything changed on disk meanwhile
    const onFocus = () => { if (idle()) void app.checkChanged(); };
    window.addEventListener("focus", onFocus);
    // what the change check can't see (Steam starting or closing, prefixes updated by the background
    // service) every minute; nothing redraws when nothing changed. The app's own update check is cached.
    const tick = setInterval(() => { if (!document.hidden) { if (idle()) void app.refresh(); checkApp(); } }, 60_000);
    // Whatever changes something brings every screen up to date straight away; changes made outside
    // (in Steam or Heroic, by the background service, from the tray) arrive as disk-changed. The
    // check every 30 seconds covers anything the file watcher could not see.
    onChanged(() => app.refreshSoon());
    const watch = setInterval(() => { if (!document.hidden && idle()) void app.checkChanged(); }, 30_000);
    // SCSKiller's verdicts (a compile starting or finishing, a driver update) every 10 seconds
    const scs = setInterval(() => { if (!document.hidden && app.scsOn) app.checkScs(); }, 10_000);
    return () => {
      window.removeEventListener("focus", onFocus);
      clearInterval(tick);
      clearInterval(watch);
      clearInterval(scs);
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
          <button class="navbtn" class:on={section === n.id} aria-current={section === n.id ? "page" : undefined} title={compact ? n.label + (n.badge ? ` (${n.badge} ${n.id === "games" ? "prefixes to update" : "build updates"})` : "") : undefined} onclick={n.go}>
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
        <button class="pill ok as-btn wide" title="Version {installedNewer} is installed. Restart to use it." onclick={() => api.restartApp().catch((e) => app.fail(e))}><span class="btxt">{installedNewer} installed · Restart</span><span class="cshort" aria-hidden="true">New</span></button>
      {:else if releaseNewer && appUp}
        <button class="pill info as-btn wide" title={`Proton Manager ${releaseNewer} is available. ${appUp.app_image ? "Select to download the new AppImage." : "It is installed with the next system update. Select for release notes."}`} onclick={() => appUp && app.openLink(appUp.url)}><span class="btxt">Proton Manager {releaseNewer} available</span><span class="cshort" aria-hidden="true">New</span></button>
      {/if}
      {#if app.syncing}
        {@const t = `Updating prefixes${app.syncOf ? ` ${Math.min(app.syncDone + 1, app.syncOf)} of ${app.syncOf}` : "…"}`}
        <span class="stline info" title={t}><span class="dot"></span><span class="btxt">{t}</span></span>
      {:else if app.ov}
        {@const t = needUpdate ? `${needUpdate} prefix${needUpdate === 1 ? "" : "es"} to update` : `All ${app.games.length} games are ready`}
        <span class="stline {needUpdate ? 'warn' : 'ok'}" title={t}><span class="dot"></span><span class="btxt">{t}</span></span>
      {/if}
      {#if app.ov}
        {@const st = [app.has("steam") ? `Steam ${app.ov.steam_running ? "running" : "closed"}` : "", app.has("heroic") ? `Heroic ${app.ov.heroic_running ? "running" : "closed"}` : "", app.scsOn && app.scsWin ? `SCSKiller ${app.scsWin.connected ? "running" : app.scsWin.running ? "running without add-on" : "closed"}` : ""].filter(Boolean)}
        {#if st.length}<span class="stline dim launchers">{st.join(" · ")}</span>{/if}
      {/if}
      <button class="btn primary wide" title={compact ? (app.syncing ? "Updating prefixes…" : "Update prefixes") : undefined} onclick={() => app.sync(null)} disabled={app.syncing}>
        <svg class="bico" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 11a8 8 0 0 0-14.3-4.9L4 8M4 4v4h4M4 13a8 8 0 0 0 14.3 4.9L20 16M20 20v-4h-4" /></svg>
        <span class="btxt">{app.syncing ? "Updating prefixes…" : "Update prefixes"}</span>
      </button>
      {#if app.scsOn && app.scsWin}
        {#if app.scsWin.connected && app.scsQueue}
          {@const q = app.scsQueue}
          {@const what = q.current ? `${q.current}: ${q.stage === "Warming" && q.percent !== null ? `${q.percent}%` : q.stage.toLowerCase()}` : q.running ? "starting" : "waiting (queue stopped)"}
          <button class="btn wide prog" style={`--p: ${q.total ? ((q.finished + (q.percent ?? 0) / 100) / q.total) * 100 : 0}%`} title={`Compiling game ${Math.min(q.finished + 1, q.total)} of ${q.total}: ${what}. Click to stop.`} onclick={() => app.stopScsQueue()}>
            <svg class="bico" viewBox="0 0 24 24" aria-hidden="true"><rect x="7" y="7" width="10" height="10" rx="1.5" /></svg>
            <span class="btxt">Compiling {Math.min(q.finished + 1, q.total)}/{q.total}{q.percent !== null ? ` · ${q.percent}%` : ""}</span>
          </button>
          {#if !compact}{@const name = q.current ?? (q.running ? "Starting" : "Queue stopped")}<span class="stline dim scsnow" title={name}>{name}</span>{/if}
        {:else if app.scsWin.connected}
          <button class="btn wide" title={compact ? "Compile all shaders in SCSKiller" : "Add all games to SCSKiller's compile queue"} onclick={() => app.compileAll()}>
            <svg class="bico" viewBox="0 0 24 24" aria-hidden="true"><path d="M13 2 4 14h7l-1 8 9-12h-7z" /></svg>
            <span class="btxt">Compile all shaders</span>
          </button>
        {:else}
          <button class="btn sm ghost wide" disabled={app.scsStarting || !app.scsWin.has_hook} title={!app.scsWin.has_hook ? "The SCSKiller add-on is missing. Reinstall Proton Manager." : app.scsWin.running ? "SCSKiller is running without the add-on required for compiling from Proton Manager." : "Start SCSKiller with the add-on"} onclick={() => app.startScskiller()}>
            <span class="btxt">{app.scsStarting ? "Starting SCSKiller…" : app.scsWin.running ? "Restart SCSKiller with add-on" : "Start SCSKiller"}</span>
          </button>
        {/if}
      {/if}
      <div class="row tools">
        <button class="btn sm ghost" title={compact ? `Activity${app.log.length ? ` · ${app.log.length}` : ""}` : undefined} onclick={() => (app.activityOpen = true)}>
          <svg class="bico" viewBox="0 0 24 24" aria-hidden="true"><path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01" /></svg>
          <span class="btxt">Activity{app.log.length ? ` · ${app.log.length}` : ""}</span>
        </button>
        <span class="grow"></span>
        <button class="btn sm ghost" title="Reload games, builds and upscalers" onclick={() => { void app.refresh(); void app.loadUpscalers(); }} disabled={app.busy}>
          <svg class="bico" viewBox="0 0 24 24" aria-hidden="true"><path d="M20 12a8 8 0 1 1-2.3-5.7L20 8.6M20 4v4.6h-4.6" /></svg>
          <span class="btxt">Refresh</span>
        </button>
      </div>
      {#if appUp}<span class="ver small">v{appUp.current}</span>{/if}
    </div>
  </nav>

  <main>
    {#each app.ov?.problems ?? [] as p (p)}<div class="waitbar card problem" role="alert">{p}</div>{/each}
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
    <p style="white-space: pre-line">{app.ask.body}</p>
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
  .side { position: sticky; top: 0; height: 100vh; width: var(--side-w); flex: none; display: flex; flex-direction: column; gap: 6px; padding: 18px 14px 14px; background: var(--side-bg); border-right: 1px solid var(--side-line); overflow-y: auto; }
  main { flex: 1; min-width: 0; }
  .brandrow { display: flex; align-items: center; gap: 10px; padding: 0 6px 16px; }
  .logo { width: 30px; height: 30px; border-radius: 8px; background: var(--accent); color: var(--on-accent); display: flex; align-items: center; justify-content: center; font-family: var(--display); font-weight: 600; flex: none; }
  .brand { font-family: var(--display); font-size: 17px; font-weight: 600; }
  .nav { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .navbtn { width: 100%; display: flex; align-items: center; gap: 10px; height: 38px; padding: 0 10px; border: 0; border-radius: var(--r-btn); background: transparent; color: var(--ink); font: inherit; font-size: 14px; cursor: pointer; text-align: left; }
  .navbtn:hover { background: var(--nav-hover); }
  .navbtn.on { background: var(--nav-on); color: var(--nav-on-ink); font-weight: 600; box-shadow: 0 0 0 1px var(--nav-on-ring); }
  .navbtn:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  .ico svg { width: 18px; height: 18px; fill: none; stroke: currentColor; stroke-width: 1.8; stroke-linecap: round; stroke-linejoin: round; display: block; }
  .ico { color: var(--muted); }
  .navbtn.on .ico { color: var(--nav-on-ico); }
  .nlabel { flex: 1; }
  .ncount { font-size: 12px; color: var(--faint); }
  .nbadge { font-size: 11px; font-weight: 600; min-width: 20px; height: 20px; padding: 0 6px; border-radius: 10px; background: var(--warn-soft); color: var(--warn); display: inline-flex; align-items: center; justify-content: center; }
  .status { display: flex; flex-direction: column; gap: 8px; padding: 12px 6px 0; border-top: 1px solid var(--line-soft); }
  .stline { display: flex; align-items: center; gap: 7px; font-size: 12px; }
  .stline.ok { color: var(--ok); }
  .stline.scsnow { display: block; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .btn.prog, .btn.prog:hover:not(:disabled) { background: linear-gradient(90deg, color-mix(in srgb, var(--accent) 30%, transparent) var(--p), transparent var(--p)), var(--panel); transition: background 0.4s; }
  .stline.warn { color: var(--warn); }
  .stline.info { color: var(--accent-ink); }
  .stline.dim { color: var(--muted); }
  .wide { width: 100%; justify-content: center; }
  .tools { gap: 4px; margin: 0 -6px; }
  .ver { color: var(--faint); }
  .navbtn { position: relative; }
  .bico { display: none; width: 16px; height: 16px; fill: none; stroke: currentColor; stroke-width: 2; stroke-linecap: round; stroke-linejoin: round; flex: none; }
  .cshort { display: none; }
  /* A narrow window: the sidebar folds into an icon rail (its width is --side-w in app.css). */
  @media (max-width: 1100px) {
    .side { padding: 14px 10px 12px; }
    .brandrow { justify-content: center; padding: 0 0 14px; }
    .brand, .ncount, .launchers, .ver { display: none; }
    .navbtn { justify-content: center; padding: 0; height: 42px; }
    .nlabel, .btxt { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); white-space: nowrap; }
    .nbadge { position: absolute; top: 2px; right: 2px; min-width: 16px; height: 16px; padding: 0 4px; font-size: 10px; }
    .status { padding: 10px 0 0; }
    .stline { justify-content: center; }
    .bico { display: block; }
    .btn.wide { padding: 0; }
    .tools { flex-direction: column; margin: 0; }
    .tools .btn { width: 100%; justify-content: center; padding: 0; }
    .tools .grow { display: none; }
    .pill.wide { padding: 2px 0; }
    .pill .cshort { display: inline; }
  }
  dialog { border: 1px solid var(--line); border-radius: var(--r-card); padding: 22px; max-width: 460px; box-shadow: var(--elev-3); }
  dialog p { color: var(--muted); line-height: 1.5; }
  .askopts { display: flex; flex-direction: column; gap: 10px; margin: 4px 0 18px; }
  .askopt { display: flex; align-items: flex-start; gap: 10px; cursor: pointer; }
  .askopt input { margin-top: 3px; }
  .askopt.dim { opacity: 0.6; cursor: default; }
  .askopt .small { overflow-wrap: anywhere; }
  .toast { position: fixed; bottom: 20px; left: calc(var(--side-w) + (100vw - var(--side-w)) / 2); transform: translateX(-50%); display: flex; align-items: center; gap: 8px; max-width: min(720px, calc(100vw - var(--side-w) - 40px)); padding: 8px 8px 8px 16px; border-radius: var(--r-card); background: var(--toast); color: #fff; box-shadow: 0 12px 32px rgba(0, 0, 0, 0.25); z-index: 20; }
  .toast.bad { background: var(--toast-bad); }
  .toast .btn { color: #fff; }
  .toast .btn:hover:not(:disabled) { background: rgba(255, 255, 255, 0.12); }
  .as-btn { border: 0; cursor: pointer; }
  .busy { position: fixed; top: 16px; right: 24px; padding: 6px 12px; border-radius: 8px; background: var(--toast); color: #fff; font-size: 12px; z-index: 20; }
  .problem { margin: 16px 28px 0; }
</style>
