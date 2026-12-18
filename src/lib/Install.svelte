<script lang="ts">
  import { onMount } from "svelte";
  import { api, mib, type CatalogSource, type ReleaseInfo } from "./api";
  import { app } from "./state.svelte";
  import Changelog from "./Changelog.svelte";

  let { source = undefined }: { source?: string } = $props();

  let catalog = $state<CatalogSource[]>([]);
  let current = $state<string>("");
  let releases = $state<ReleaseInfo[]>([]);
  let loading = $state(false);
  let error = $state("");
  let variant = $state("x86_64");
  let showPre = $state(false);
  let checking = $state(false);
  /** The release whose notes are open. */
  let notes = $state<ReleaseInfo | null>(null);

  const src = $derived(catalog.find((s) => s.id === current));
  /** Your default variant for this family (installs use it; Latest builds switch to it). */
  const defaultVariant = $derived<string | undefined>(app.ov?.settings.variants?.[current]);
  const vlabel = (id: string) => src?.variants.find((v) => v.id === id)?.label ?? id;
  const installedFrom = (id: string) => app.builds.filter((b) => b.location !== "system" && b.installed.source === id);
  /** Every launcher's copy of this source's Latest build. */
  const latestCopies = $derived(src ? installedFrom(src.id).filter((b) => b.installed.latest) : []);
  const latestBuild = $derived(latestCopies[0]);
  /** Launchers to install for (all found, unless unticked). */
  let skip = $state<Record<string, boolean>>({});
  const targets = $derived(app.launchers.filter((l) => !skip[l.id]).map((l) => l.id));
  const pinnedTags = $derived(new Set(src ? installedFrom(src.id).filter((b) => !b.installed.latest).map((b) => b.installed.tag) : []));
  const shown = $derived(releases.filter((r) => showPre || !r.prerelease));
  // the newest good release: one its maker marked broken is skipped, as the hourly updates do
  const newest = $derived(releases.find((r) => !r.prerelease && !r.bad && Object.keys(r.variants).length));
  /** Some Latest copy isn't on your default variant (or its variant is unknown). */
  const variantOff = $derived(!!defaultVariant && latestCopies.some((b) => b.installed.variant !== defaultVariant));
  const latestCurrent = $derived(latestCopies.length > 0 && !!newest && !variantOff && latestCopies.every((b) => b.installed.tag === newest!.tag || b.version === newest!.tag));
  const latestOnBad = $derived(latestCopies.some((b) => releases.find((r) => r.tag === b.installed.tag)?.bad));
  const busyTag = $derived(new Set(app.installs.filter((i) => !i.done && i.source === current).map((i) => i.tag)));

  const date = (s: string) => (s ? new Date(s).toLocaleDateString([], { year: "numeric", month: "short", day: "numeric" }) : "");

  onMount(async () => {
    try {
      catalog = await api.catalog();
      await pick(source ?? catalog[0]?.id ?? "");
      // testing: PM_START=install:<source>:notes opens the newest release's notes
      if ((await api.startView())?.endsWith(":notes")) notes = newest ?? null;
    } catch (e) {
      app.fail(e);
    }
  });

  async function pick(id: string, force = false) {
    if (!id) return;
    if (id !== current) {
      releases = [];
      variant = app.ov?.settings.variants?.[id] ?? "x86_64";
    }
    current = id;
    loading = true;
    error = "";
    try {
      const r = await api.releases(id, force);
      if (current === id) releases = r;
      const s = catalog.find((c) => c.id === id);
      if (s && !s.variants.some((v) => v.id === variant)) variant = s.variants[0]?.id ?? "x86_64";
    } catch (e) {
      if (current === id) error = String(e);
    } finally {
      if (current === id) loading = false;
    }
  }

  async function makeDefault() {
    if (!src) return;
    try {
      await api.setDefaultVariant(src.id, variant);
      await app.refresh();
      await app.checkUpdates(false);
      app.flash(`${vlabel(variant)} is now the default for ${src.title}. Latest builds will switch to it on their next update.`);
    } catch (e) {
      app.fail(e);
    }
  }

  async function install(r: ReleaseInfo, latest: boolean) {
    if (!src) return;
    if (r.bad) {
      const ok = await app.confirm(
        "Install a release marked as broken?",
        `The developer marked it “${r.name}”. Install it anyway? Latest builds never receive it.`,
        "Install anyway",
      );
      if (!ok) return;
    }
    if (latest && latestBuild && latestBuild.used_by > 0) {
      const ok = await app.confirm(
        `Replace ${latestBuild.display_name}?`,
        `${latestBuild.used_by} game${latestBuild.used_by === 1 ? " uses" : "s use"} it. They continue to use the same folder and receive ${r.tag}. Their prefixes are updated on the next sync.`,
        "Replace",
      );
      if (!ok) return;
    }
    // a Latest update goes to every launcher that has a copy, plus the ticked ones
    const launchers = latest ? [...new Set([...latestCopies.map((b) => b.location), ...targets])] : targets;
    if (!launchers.length) {
      app.flash("Select at least one launcher to install for.", "bad");
      return;
    }
    // Latest builds always get your default variant
    const v = latest && defaultVariant ? defaultVariant : variant;
    await app.install({ source: src.id, tag: r.tag, variant: v, latest, launchers, dest: null, folder: null });
  }

  async function checkAll() {
    checking = true;
    const r = await app.checkUpdates(true);
    checking = false;
    if (r) app.flash(r.updates.length ? `${r.updates.length} Latest build${r.updates.length === 1 ? " has" : "s have"} an update` : "All Latest builds are current");
  }

  function pct(p: { done: number; total: number } | null) {
    return p && p.total ? Math.min(100, Math.round((p.done / p.total) * 100)) : 0;
  }
</script>

<div class="page">
  <div class="row">
    <button class="btn" onclick={() => (app.view = { name: "builds" })}>← Proton builds</button>
    <h1 class="title">Install Proton</h1>
    <span class="small muted">Each selected launcher receives its own copy</span>
    <span class="grow"></span>
    <button class="btn" onclick={checkAll} disabled={checking}>{checking ? "Checking…" : "Check Latest builds for updates"}</button>
  </div>

  {#if app.installs.length}
    <section class="card pad col" aria-label="Downloads">
      {#each app.installs as i (i.job)}
        <div class="dl">
          <strong>{catalog.find((c) => c.id === i.source)?.title ?? i.source} {i.tag}</strong>
          {#if i.done}
            {#if i.error}<span class="pill bad"><span class="dot"></span>Failed</span><span class="small err">{i.error}</span>
            {:else}<span class="pill ok"><span class="dot"></span>Installed</span><span class="small muted mono">{i.dir}</span>{/if}
          {:else}
            <span class="pill info"><span class="dot"></span>{i.progress?.phase === "download" ? "Downloading" : i.progress?.phase === "verify" ? "Checking checksum" : i.progress?.phase === "extract" ? "Unpacking" : i.progress?.phase === "finish" ? "Finishing" : "Starting"}</span>
            <div class="bar" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow={pct(i.progress)}><div style={`width:${pct(i.progress)}%`}></div></div>
            <span class="small muted mono">{i.progress?.phase === "download" && i.progress.total ? `${mib(i.progress.done)} / ${mib(i.progress.total)}` : `${pct(i.progress)}%`}</span>
          {/if}
        </div>
      {/each}
    </section>
  {/if}

  <div class="split">
    <nav class="card list" aria-label="Proton sources">
      {#each catalog as s (s.id)}
        {@const mine = installedFrom(s.id)}
        {@const upd = app.updates.some((u) => u.source === s.id)}
        <button class="src" class:on={s.id === current} onclick={() => pick(s.id)}>
          <span class="row" style="gap:6px"><strong>{s.title}</strong>{#if upd}<span class="pill warn">update</span>{/if}</span>
          <span class="small muted">{mine.length ? `${mine.length} installed` : "not installed"}</span>
        </button>
      {/each}
    </nav>

    <section class="card main" aria-labelledby="rel-h">
      {#if src}
        <div class="card-head">
          <div class="col" style="gap:4px; flex:1 1 300px">
            <h2 id="rel-h">{src.title}</h2>
            <span class="small muted">{src.description} · <a href={`https://github.com/${src.repo}`} target="_blank" rel="noreferrer">{src.repo}</a></span>
          </div>
          {#if src.variants.length > 1}
            <label class="row small" style="gap:6px">Variant
              <select class="field" bind:value={variant}>
                {#each src.variants as v (v.id)}<option value={v.id}>{v.label}{v.id === defaultVariant ? " (default)" : ""}</option>{/each}
              </select>
            </label>
            {#if variant !== defaultVariant}
              <button class="btn sm soft" onclick={makeDefault} title="Used for new installs. Latest builds switch to it on their next update.">Make default</button>
            {/if}
          {/if}
          <fieldset class="row small for">
            <legend class="sr">Install for</legend>
            <span class="muted">Install for</span>
            {#each app.launchers as l (l.id)}
              <label class="row" style="gap:4px"><input type="checkbox" checked={!skip[l.id]} onchange={(e) => (skip = { ...skip, [l.id]: !e.currentTarget.checked })} /> {l.apps.join(" · ")}</label>
            {/each}
          </fieldset>
          <label class="row small" style="gap:6px"><input type="checkbox" bind:checked={showPre} /> Pre-releases</label>
          <button class="btn sm" onclick={() => pick(current, true)} disabled={loading}>Reload</button>
        </div>

        <div class="latest">
          <div class="col" style="gap:2px; flex:1">
            <strong>{src.latest_name}</strong>
            <span class="small muted">
              {#if latestBuild}
                Has {latestCopies.map((b) => `${b.installed.tag || b.version}${b.installed.variant_label ? ` (${b.installed.variant_label})` : ""} for ${app.launcherApps(b.location)}`).join("; ")}.{#if variantOff}{" "}The default is {vlabel(defaultVariant!)}, so it will be switched to that.{/if}{#if latestOnBad}{" "}The developer marked that release as broken, so it will revert to the newest working release.{/if} It is kept on the newest working release automatically, in the same folder, so games using it never need to be switched.
              {:else}
                A folder that is kept on the newest release automatically, so games using it never need to be switched.
              {/if}
            </span>
          </div>
          {#if newest}
            <button class="btn" onclick={() => (notes = newest!)} title={`What's new in ${newest.tag}`}>Changelog</button>
            {#if latestCurrent}
              <span class="pill ok"><span class="dot"></span>Up to date</span>
            {:else}
              <button class="btn primary" disabled={busyTag.has(newest.tag) || !((defaultVariant ?? variant) in newest.variants)} onclick={() => install(newest!, true)}>
                {latestOnBad ? `Roll back to ${newest.tag}` : variantOff && latestCopies.every((b) => b.installed.tag === newest!.tag) ? `Switch to ${vlabel(defaultVariant!)}` : latestBuild ? `Update to ${newest.tag}` : `Install ${src.latest_name}`}
              </button>
            {/if}
          {/if}
        </div>

        {#if error}
          <div class="pad err">Could not load releases: {error}</div>
        {:else if loading && !releases.length}
          <div class="pad muted">Reading releases from GitHub…</div>
        {:else}
          <div class="scroll-x">
            <table class="t">
              <thead>
                <tr>
                  <th scope="col">Release</th>
                  <th scope="col" style="width:130px">Published</th>
                  <th scope="col" style="width:90px">Size</th>
                  <th scope="col" style="width:270px"><span class="sr">Actions</span></th>
                </tr>
              </thead>
              <tbody>
                {#each shown as r (r.tag)}
                  {@const size = r.variants[variant]}
                  <tr>
                    <th scope="row" class="name">
                      <span class="mono">{r.tag}</span>
                      {#if r.prerelease}<span class="pill dim">pre-release</span>{/if}
                      {#if r.bad}<span class="pill bad" title={`${r.name}: skipped by Latest builds`}>marked broken</span>{/if}
                      {#if r.name && r.name !== r.tag}<div class="small muted rname">{r.name}</div>{/if}
                    </th>
                    <td class="muted">{date(r.published)}</td>
                    <td class="muted">{size ? mib(size) : "—"}</td>
                    <td>
                      <span class="acts">
                      <button class="btn sm ghost" onclick={() => (notes = r)} title={`What's new in ${r.tag}`}>Changelog</button>
                      {#if pinnedTags.has(r.tag)}
                        <span class="pill ok"><span class="dot"></span>Installed</span>
                      {:else if busyTag.has(r.tag)}
                        <span class="pill info"><span class="dot"></span>Installing…</span>
                      {:else}
                        <button class="btn sm" disabled={!size} title={size ? `Install in a separate folder (${r.tag})` : "No download available for this variant"} onclick={() => install(r, false)}>Install this version</button>
                      {/if}
                      </span>
                    </td>
                  </tr>
                {:else}
                  <tr><td colspan="4" class="muted" style="text-align:center;height:80px">No releases found.</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      {/if}
    </section>
  </div>
</div>

<Changelog release={notes} title={src?.title ?? ""} onclose={() => (notes = null)} />

<style>
  .acts { display: inline-flex; align-items: center; gap: 6px; justify-content: flex-end; }
  .page { max-width: 1440px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 20px; }
  .title { font-family: var(--display); font-size: 20px; font-weight: 600; }
  .split { display: flex; gap: 20px; align-items: flex-start; flex-wrap: wrap; }
  .list { flex: 0 0 240px; display: flex; flex-direction: column; padding: 6px; gap: 2px; }
  .src { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; padding: 10px 12px; border: 0; border-radius: var(--r-btn); background: transparent; cursor: pointer; text-align: left; }
  .src:hover { background: var(--hover); }
  .src.on { background: var(--accent-soft); color: var(--accent-ink); }
  .main { flex: 1 1 460px; min-width: 0; overflow: hidden; }
  .latest { display: flex; align-items: center; gap: 14px; flex-wrap: wrap; padding: 14px 16px; background: var(--head); border-bottom: 1px solid var(--line-soft); }
  .rname { font-weight: 400; overflow-wrap: anywhere; }
  .pad { padding: 18px; }
  .for { border: 0; margin: 0; padding: 0; gap: 10px; }
  .err { color: var(--bad); overflow-wrap: anywhere; }
  .dl { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; }
  .bar { flex: 1 1 200px; height: 8px; border-radius: 4px; background: var(--line-soft); overflow: hidden; }
  .bar div { height: 100%; background: var(--accent); transition: width 0.3s; }
</style>
