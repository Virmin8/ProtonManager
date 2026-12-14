<script lang="ts">
  import { onMount } from "svelte";
  import { api, newer, type AppUpdate } from "$lib/api";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { app } from "$lib/state.svelte";
  import Overview from "$lib/Overview.svelte";
  import LaunchSettings from "$lib/LaunchSettings.svelte";
  import BuildDefaults from "$lib/BuildDefaults.svelte";
  import Install from "$lib/Install.svelte";
  import Settings from "$lib/Settings.svelte";
  import RemoveBuild from "$lib/RemoveBuild.svelte";
  import SettingsGuide from "$lib/SettingsGuide.svelte";

  let dialog = $state<HTMLDialogElement>();

  onMount(() => {
    app.refresh().then(async () => {
      const start = await api.startView();
      if (!start) return;
      const [view, sel] = start.split(";");
      if (sel) app.setSelection(sel.split(","));
      if (view === "launch") app.view = { name: "launch" };
      else if (view?.startsWith("build:")) app.view = { name: "build", dir: view.slice(6) };
      else if (view?.startsWith("install")) app.view = { name: "install", source: view.split(":")[1] };
      else if (view === "settings") app.view = { name: "settings" };
      else if (view?.startsWith("guide")) app.view = { name: "guide", build: view.split(":")[1] };
      else if (view === "open") app.expandAll = true;
      else if (view?.startsWith("remove:")) { const b = app.builds.find((b) => b.dir === view.slice(7)); app.removing = b ? [b] : null; }
    });
    app.checkUpdates(false);
    checkApp();
    const offs = [
      api.onInstall((e) => app.onInstall(e)),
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
    return () => {
      window.removeEventListener("focus", onFocus);
      clearInterval(tick);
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
</script>

<header class="top">
  <div class="logo" aria-hidden="true">P</div>
  <h1 class="brand">Proton Manager</h1>
  {#if app.syncing}
    <span class="pill info"><span class="dot"></span>Updating prefixes…</span>
  {:else if app.ov}
    {#if needUpdate}
      <span class="pill warn"><span class="dot"></span>{needUpdate} prefix{needUpdate === 1 ? "" : "es"} need{needUpdate === 1 ? "s" : ""} updating</span>
    {:else}
      <span class="pill ok"><span class="dot"></span>All {app.games.length} games ready</span>
    {/if}
    {#if app.ov.steam_running}<span class="pill dim">Steam running</span>{/if}
    {#if app.ov.heroic_running}<span class="pill dim">Heroic running</span>{/if}
  {/if}
  <span class="grow"></span>
  {#if installedNewer}
    <button class="pill ok as-btn" title="Your system update installed it; restart to use it" onclick={() => api.restartApp().catch((e) => app.fail(e))}>Proton Manager {installedNewer} installed · Restart</button>
  {:else if releaseNewer && appUp}
    <button class="pill info as-btn" title={appUp.packaged ? "It comes with your next system update (sudo pacman -Syu). Click for what's new." : "Click for what's new and the download"} onclick={() => appUp && openUrl(appUp.url)}>Proton Manager {releaseNewer} is out</button>
  {/if}
  {#if app.updates.length}<button class="pill warn as-btn" onclick={() => (app.view = { name: "install", source: app.updates[0].source })}>{app.updates.length} build update{app.updates.length === 1 ? "" : "s"}</button>{/if}
  <button class="btn" onclick={() => (app.view = { name: "guide" })}>Settings guide</button>
  <button class="btn" onclick={() => (app.view = { name: "settings" })}>Settings</button>
  <button class="btn" onclick={() => app.refresh()} disabled={app.busy}>Refresh</button>
  <button class="btn primary" onclick={() => app.sync(null)} disabled={app.syncing}>{app.syncing ? "Syncing…" : "Sync prefixes"}</button>
</header>

<main>
  {#if app.view.name === "overview"}
    <Overview />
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

<dialog bind:this={dialog} oncancel={(e) => { e.preventDefault(); answer(false); }}>
  {#if app.ask}
    <h2>{app.ask.title}</h2>
    <p>{app.ask.body}</p>
    <div class="row" style="justify-content:flex-end">
      <button class="btn" onclick={() => answer(false)}>Cancel</button>
      <button class="btn primary" onclick={() => answer(true)}>{app.ask.confirm}</button>
    </div>
  {/if}
</dialog>

{#if app.removing}{#key app.removing.map((b) => b.dir).join("|")}<RemoveBuild builds={app.removing} />{/key}{/if}
{#if app.busy}<div class="busy" aria-live="polite">Working…</div>{/if}
{#if app.toast}
  <div class="toast" class:bad={app.toast.tone === "bad"} role="status">
    <span>{app.toast.text}</span>
    <button class="btn sm ghost" aria-label="Dismiss" onclick={() => (app.toast = null)}>×</button>
  </div>
{/if}

<style>
  .top { display: flex; flex-wrap: wrap; align-items: center; gap: 14px; padding: 14px 28px; background: var(--panel); border-bottom: 1px solid var(--line); position: sticky; top: 0; z-index: 10; }
  .logo { width: 32px; height: 32px; border-radius: 9px; background: var(--accent); color: #fff; display: flex; align-items: center; justify-content: center; font-family: var(--display); font-weight: 600; }
  .brand { font-family: var(--display); font-size: 19px; font-weight: 600; }
  dialog { border: 1px solid var(--line); border-radius: 14px; padding: 22px; max-width: 460px; box-shadow: 0 20px 60px rgba(20, 24, 40, 0.25); }
  dialog::backdrop { background: rgba(20, 24, 40, 0.35); }
  dialog p { color: var(--muted); line-height: 1.5; }
  .toast { position: fixed; bottom: 20px; left: 50%; transform: translateX(-50%); display: flex; align-items: center; gap: 8px; max-width: min(720px, 90vw); padding: 8px 8px 8px 16px; border-radius: 12px; background: var(--ink); color: #fff; box-shadow: 0 12px 32px rgba(0, 0, 0, 0.25); z-index: 20; }
  .toast.bad { background: #8f2424; }
  .toast .btn { color: #fff; }
  .as-btn { border: 0; cursor: pointer; }
  .busy { position: fixed; top: 70px; right: 24px; padding: 6px 12px; border-radius: 8px; background: var(--ink); color: #fff; font-size: 12px; z-index: 20; }
</style>
