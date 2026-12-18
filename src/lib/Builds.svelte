<script lang="ts">
  import { api, ownDefaults, type Build } from "./api";
  import { VARS } from "./vars";
  import { app } from "./state.svelte";

  /** Launch settings the build reads (not counting ones it only sets for itself). */
  const settingCount = (b: Build) => b.options.filter((o) => o.toggle || !o.assigned || VARS[o.key]).length;

  let showSystem = $state(false);

  // Default Proton for games a launcher hasn't been told about yet.
  const steamChoices = $derived(app.builds.filter((b) => b.steam_name));
  const steamDefault = $derived(app.builds.find((b) => b.steam_default)?.dir ?? "");
  const hasHeroic = $derived(app.launchers.some((l) => l.id === "heroic"));
  /** Who shares Steam's folder, in words: only launchers installed here. */
  const sharers = $derived.by(() => {
    const others = (app.launchers.find((l) => l.id === "steam")?.apps ?? []).filter((a) => a !== "Steam");
    const list = others.length > 1 ? `${others.slice(0, -1).join(", ")} and ${others[others.length - 1]}` : others[0];
    const folder = app.has("steam") ? "Steam's" : "Steam's compatibility tools folder";
    return (hasHeroic ? "Each launcher receives its own copy · " : "") + `${list} ${others.length > 1 ? "use" : "uses"} ${folder}`;
  });
  /** What Heroic can pick: its own copy of a build, else Steam's. */
  const heroicChoices = $derived(
    app.builds.filter((b) => b.location === "heroic" || (b.location === "steam" && !app.builds.some((x) => x.location === "heroic" && x.name === b.name))),
  );
  const heroicDefault = $derived(app.ov?.heroic_default ?? "");
  // Proton Manager's own games: how many use each build folder, and the build new ones get.
  const pmUses = (dir: string) => (app.lib?.games ?? []).filter((x) => x.proton === dir).length;
  const pmDefault = $derived(app.lib?.default_proton ?? "");
  async function stopSkipping(source: string, tags: string[]) {
    if (!(await app.confirm("Stop skipping?", `Automatic updates will install ${tags.join(", ")} again when it is the newest release. Do this once the game works with it, or to test it again.`, "Stop skipping"))) return;
    try {
      await api.stopSkipping(source);
      await app.refresh();
      void app.checkUpdates(false, true);
    } catch (e) {
      app.fail(e);
    }
  }

  async function setPmDefault(e: Event & { currentTarget: HTMLSelectElement }) {
    if (!app.lib) return;
    const g = app.groups.find((x) => x.name === e.currentTarget.value);
    const dir = g ? app.dirForLibrary(g) : undefined;
    if (!dir) return;
    try {
      await api.setLibraryPrefs({ ...app.lib.prefs, default_proton: dir });
      await app.loadLibrary();
      app.note(`New games in Proton Manager now use ${g!.label}`, "ok");
    } catch (err) {
      app.fail(err);
    }
  }
  const heroicCurrentMissing = $derived(!!heroicDefault && !heroicChoices.some((b) => b.dir === heroicDefault));

  async function setDefault(which: "steam" | "heroic", e: Event & { currentTarget: HTMLSelectElement }) {
    const el = e.currentTarget;
    const dir = el.value;
    const before = which === "steam" ? steamDefault : heroicDefault;
    const b = app.builds.find((x) => x.dir === dir);
    if (!b || dir === before) return;
    const who = which === "steam" ? "Steam" : "Heroic";
    if (!(await app.readyToWrite([which === "steam" ? { src: "steam", id: "0" } : { src: "heroic", id: "" }]))) {
      el.value = before;
      return;
    }
    app.busy = true;
    try {
      if (which === "steam") await api.setSteamDefault(dir);
      else await api.setHeroicDefault(dir);
      app.note(`New ${who} games now use ${b.display_name}`, "ok");
      app.flash(`New ${who} games use ${b.display_name}`);
    } catch (err) {
      app.fail(err);
      el.value = before;
    } finally {
      app.busy = false;
    }
    await app.reopenLaunchers();
    await app.refresh();
  }
</script>

<div class="page">
  <header class="phead">
    <div><h1 class="title">Proton builds</h1><div class="small muted">{sharers}</div></div>
    <span class="grow"></span>
    <button class="btn primary" onclick={() => (app.view = { name: "install" })}>+ Install Proton…</button>
  </header>
    <section class="card pad newgames" aria-labelledby="ng-h">
      <div>
        <h2 id="ng-h" class="h2">New games use</h2>
        <div class="small muted">The Proton build a launcher assigns to newly installed games. Changing it restarts the launcher.</div>
      </div>
      {#if app.has("steam")}
      <label class="pick">
        <span class="lname">Steam</span>
        <select class="field" value={steamDefault} disabled={app.busy} onchange={(e) => setDefault("steam", e)} title="Also used by Steam games without their own Proton setting">
          {#if !steamDefault}<option value="">Steam’s default</option>{/if}
          {#each steamChoices as b (b.dir)}<option value={b.dir}>{b.display_name}{b.location === "system" ? " (system)" : ""}</option>{/each}
        </select>
      </label>
      {/if}
      {#if hasHeroic}
        <label class="pick">
          <span class="lname">Heroic</span>
          <select class="field" value={heroicDefault} disabled={app.busy} onchange={(e) => setDefault("heroic", e)}>
            {#if !heroicDefault}<option value="">Wine or not set</option>{/if}
            {#if heroicCurrentMissing}<option value={heroicDefault}>{heroicDefault.split("/").pop()} (Steam’s)</option>{/if}
            {#each heroicChoices as b (b.dir)}<option value={b.dir}>{b.name}</option>{/each}
          </select>
        </label>
      {/if}
      {#if app.lib}
        <label class="pick">
          <span class="lname">Proton Manager</span>
          <select class="field" value={app.groups.find((g) => g.copies.some((c) => c.dir === pmDefault))?.name ?? ""} disabled={app.busy} onchange={setPmDefault} title="Games added to the Games tab">
            {#if !app.groups.some((g) => g.copies.some((c) => c.dir === pmDefault))}<option value="">Not set</option>{/if}
            {#each app.groups as g (g.name)}<option value={g.name}>{g.label}</option>{/each}
          </select>
        </label>
      {/if}
    </section>

    <div class="builds">
      {#each app.groups as g (g.name)}
        {@const first = g.copies[0]}
        {@const builtin = first.builtin.filter((d) => !d.debug).length}
        {@const yours = Object.keys(ownDefaults(first)).length}
        {@const allGames = Object.keys(first.global).length}
        {@const upd = app.updates.find((u) => g.copies.some((c) => c.dir === u.dir))}
        {@const used = g.copies.reduce((n, c) => n + c.used_by, 0)}
        {@const fam = g.copies.find((c) => c.installed.latest && c.installed.source)?.installed.source ?? ""}
        {@const held = fam ? (app.ov?.settings.skipped ?? []).filter((k) => k.startsWith(fam + ":")).map((k) => k.slice(fam.length + 1)) : []}
        <div class="card pad build">
          <strong class="bname">{g.label}</strong>
          <div class="row" style="gap:6px">
            {#if g.copies.some((c) => c.installed.latest)}<span class="pill info" title="Kept on the newest working release automatically">Auto-updates</span>{/if}
            {#if upd}<button class="pill warn as-btn" title={upd.rollback ? (held.includes(upd.current) ? `${upd.current} is on hold because a game stopped working with it` : `${upd.current} has been marked as broken by its developer`) : `Install ${upd.newest}`} onclick={() => (app.view = { name: "install", source: upd.source })}>{upd.rollback ? `Roll back: ${upd.newest}` : upd.variant_change ? "Switch to default variant" : `Update: ${upd.newest}`}</button>{/if}
            {#if held.length}<button class="pill dim as-btn" title={`Automatic updates skip ${held.join(", ")} because a game stopped working with it. Click to stop skipping.`} disabled={app.busy} onclick={() => stopSkipping(fam, held)}>Skipping {held.join(", ")} ✕</button>{/if}
            {#if g.copies.some((c) => c.steam_default)}<span class="pill dim" title="Steam games without their own Proton setting use this">Steam default</span>{/if}
            {#if g.copies.some((c) => pmUses(c.dir) > 0)}{@const n = g.copies.reduce((s, c) => s + pmUses(c.dir), 0)}<span class="pill pm" title={`${n} game${n === 1 ? "" : "s"} in Proton Manager's Games tab use ${g.copies.find((c) => pmUses(c.dir) > 0)?.location === "steam" ? "Steam's copy of " : ""}this build`}>Proton Manager · {n}</span>{/if}
          </div>
          <ul class="copies" aria-label={`${g.label}: installed for`}>
            {#each app.launchers as l (l.id)}
              {@const c = app.copyFor(g, l.id)}
              <li class:missing={!c}>
                <div class="lcol">
                  <span class="lname">{l.apps.join(" · ")}</span>
                  {#if c}<span class="small muted" title={c.dir}><span class="mono">{c.version || "?"}</span>{#if c.installed.variant_label}{" · "}<span class:unk={!c.installed.variant}>{c.installed.variant_label}</span>{/if} · {c.used_by - pmUses(c.dir)} game{c.used_by - pmUses(c.dir) === 1 ? "" : "s"}{pmUses(c.dir) ? `, ${pmUses(c.dir)} in Proton Manager` : ""}</span>{:else}<span class="small muted">not installed</span>{/if}
                </div>
                {#if c}
                  <button class="btn sm ghost xbtn" aria-label={`Uninstall ${g.label} for ${l.apps.join(", ")}`} title={`Uninstall for ${l.apps.join(", ")}`} disabled={app.busy} onclick={() => (app.removing = [c])}>×</button>
                {:else}
                  <button class="btn sm soft" disabled={app.busy} onclick={() => app.addCopy(g, l.id)}>+ Add</button>
                {/if}
              </li>
            {/each}
          </ul>
          <div class="links">
            <button class="link" title="Every option this build supports, with descriptions" onclick={() => (app.view = { name: "guide", build: g.name })}>{settingCount(first)} options</button>
            <span class="muted small">·</span>
            <button class="link" onclick={() => (app.view = { name: "build", dir: first.dir })}>
              {builtin} defaults · {yours ? `${yours} set by you` : "none set by you"}{allGames ? ` · ${allGames} for all games` : ""}
            </button>
          </div>
          <div class="row foot">
            <span class="small muted">Used by {used} game{used === 1 ? "" : "s"}</span>
            <span class="grow"></span>
            <button class="btn sm ghost warnbtn" disabled={app.busy} onclick={() => (app.removing = g.copies)}>Uninstall…</button>
          </div>
        </div>
      {/each}
    </div>
    {#if app.systemBuilds.length}
      <button class="link small" onclick={() => (showSystem = !showSystem)}>
        {showSystem ? "Hide" : "Show"} {app.systemBuilds.length} system-wide build{app.systemBuilds.length === 1 ? "" : "s"} (from packages, {app.launcherApps("steam")})
      </button>
      {#if showSystem}
        <div class="row">
          {#each app.systemBuilds as b (b.dir)}
            <button class="btn sm" onclick={() => (app.view = { name: "build", dir: b.dir })}>{b.display_name} <span class="muted mono">{b.version}</span></button>
          {/each}
        </div>
      {/if}
    {/if}
</div>

<style>
  .pill.pm { background: var(--pm-soft); color: var(--pm-ink); }
  .newgames > div:first-child { flex: 1 1 100%; }
  .newgames { display: flex; flex-wrap: wrap; row-gap: 14px; align-items: center; gap: 24px; margin-bottom: 16px; }
  .newgames .h2 { font-size: 15px; font-weight: 600; margin: 0 0 2px; }
  .pick { display: flex; align-items: center; gap: 8px; }
  .pick .field { width: min(250px, 100%); }
  .page { max-width: 1480px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 18px; }
  .phead { display: flex; align-items: flex-end; gap: 12px; flex-wrap: wrap; }
  .title { font-family: var(--display); font-size: 22px; font-weight: 600; }
  .builds { display: grid; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); gap: 14px; }
  .build { display: flex; flex-direction: column; gap: 8px; }
  .bname { font-size: 15px; font-weight: 600; min-width: 0; overflow-wrap: anywhere; }
  .copies { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .copies li { display: flex; align-items: center; gap: 8px; min-height: 30px; padding: 0 4px 0 10px; border-radius: 8px; background: var(--tint); }
  .copies li.missing { background: transparent; border: 1px dashed var(--field); }
  .lcol { display: flex; flex-direction: column; flex: 1 1 auto; min-width: 0; padding: 5px 0; }
  .unk { color: var(--warn); }
  .lname { font-weight: 500; font-size: 13px; }
  .xbtn { width: 26px; height: 26px; padding: 0; justify-content: center; color: var(--bad); }
  .foot { margin-top: auto; padding-top: 4px; gap: 6px; }
  .as-btn { border: 0; cursor: pointer; }
  .link { background: none; border: 0; padding: 0; color: var(--accent); cursor: pointer; text-align: left; font-size: 12px; font-weight: 500; }
  .link:hover { text-decoration: underline; }
  .links { display: flex; gap: 6px; align-items: baseline; flex-wrap: wrap; }
</style>
