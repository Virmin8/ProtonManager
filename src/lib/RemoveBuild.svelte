<script lang="ts">
  import { api, key, type Build, type Target } from "./api";
  import { app } from "./state.svelte";

  /** One launcher's copy, or every copy of a build. */
  let { builds }: { builds: Build[] } = $props();

  let dialog = $state<HTMLDialogElement>();
  let choice = $state("");

  const dirs = $derived(new Set(builds.map((b) => b.dir)));
  const label = $derived(builds[0]?.display_name ?? "");
  const steamDefault = $derived(builds.some((b) => b.steam_default));
  const users = $derived(app.games.filter((g) => dirs.has(g.proton_dir)));
  /** Games set to it themselves (Steam games following Steam's default move with the default). */
  const own = $derived(users.filter((g) => g.src === "heroic" || g.own_setting));
  const needSteam = $derived(steamDefault || own.some((g) => g.src === "steam"));
  const needHeroic = $derived(own.some((g) => g.src === "heroic"));
  const forWhom = $derived(builds.length === 1 ? ` for ${app.launcherApps(builds[0].location)}` : "");

  /** Replacements: another build with a copy for every launcher that needs one (system builds for Steam only). */
  type Choice = { key: string; label: string; steam?: string; heroic?: string };
  const choices = $derived.by<Choice[]>(() => {
    const out: Choice[] = [];
    for (const g of app.groups) {
      const steam = app.copyFor(g, "steam");
      const heroic = app.copyFor(g, "heroic");
      const s = steam && !dirs.has(steam.dir) ? steam : undefined;
      const h = heroic && !dirs.has(heroic.dir) ? heroic : undefined;
      if ((needSteam && !s) || (needHeroic && !h)) continue;
      if (!needSteam && !needHeroic) continue;
      out.push({ key: `g:${g.name}`, label: `${g.label} · ${(s ?? h)!.version}`, steam: s?.dir, heroic: h?.dir });
    }
    if (needSteam && !needHeroic) {
      for (const b of app.systemBuilds) out.push({ key: `s:${b.dir}`, label: `${b.display_name} (system) · ${b.version}`, steam: b.dir });
    }
    return out;
  });
  const mustMove = $derived(own.length > 0 || steamDefault);
  const picked = $derived(choices.find((c) => c.key === choice));

  $effect(() => {
    if (!choice || !choices.some((c) => c.key === choice)) {
      // prefer a build from the same family (e.g. another Wineland), else the first
      const fam = builds[0]?.installed.source;
      const same = choices.find((c) => fam && app.groups.find((g) => `g:${g.name}` === c.key)?.copies[0].installed.source === fam);
      choice = (same ?? choices[0])?.key ?? "";
    }
  });

  $effect(() => {
    if (dialog && !dialog.open) dialog.showModal();
  });

  function close() {
    app.removing = null;
  }

  async function remove() {
    if (mustMove && !picked) return;
    const steamT: Target[] = own.filter((g) => g.src === "steam").map((g) => ({ src: g.src, id: g.id }));
    const heroicT: Target[] = own.filter((g) => g.src === "heroic").map((g) => ({ src: g.src, id: g.id }));
    const write: Target[] = [...steamT, ...heroicT, ...(steamDefault ? [{ src: "steam" as const, id: "0" }] : [])];
    // Heroic has to be fully quit while one of its builds goes, so it rescans afterwards.
    if (builds.some((b) => b.location === "heroic") && !heroicT.length) write.push({ src: "heroic", id: "" });
    if (write.length && !(await app.readyToWrite(write))) return;
    try {
      app.busy = true;
      if (steamT.length) await api.setProton(steamT, picked!.steam!);
      if (heroicT.length) await api.setProton(heroicT, picked!.heroic!);
      if (own.length) app.note(`${own.length} game${own.length === 1 ? "" : "s"} moved from ${label} to ${picked?.label.split(" · ")[0]}`, "ok");
      if (steamDefault) {
        await api.setSteamDefault(picked!.steam!);
        app.note(`Steam's default is now ${picked?.label.split(" · ")[0]}`, "ok");
      }
      for (const b of builds) {
        await api.uninstallBuild(b.dir);
        app.note(`Removed ${label} for ${app.launcherApps(b.location)} (${b.dir})`, "ok");
      }
      app.flash(`Removed ${label}${forWhom}`);
      close();
      await app.reopenLaunchers();
      await app.refresh();
      if (users.length) await app.sync(users.map((g) => ({ src: g.src, id: g.id })));
    } catch (e) {
      app.fail(e);
      await app.reopenLaunchers();
      await app.refresh();
    } finally {
      app.busy = false;
    }
  }
</script>

<dialog bind:this={dialog} oncancel={(e) => { e.preventDefault(); close(); }} aria-labelledby="rm-h">
  <h2 id="rm-h">Uninstall {label}{forWhom}?</h2>
  <ul class="paths">
    {#each builds as b (b.dir)}<li class="mono small">{b.dir}</li>{/each}
  </ul>
  {#if builds.some((b) => b.installed.latest)}
    <p>This is an auto-updated Latest build. Removing it stops its updates too.</p>
  {/if}

  {#if mustMove}
    <p>
      {#if own.length}{own.length} game{own.length === 1 ? " uses" : "s use"} it{/if}{#if own.length && steamDefault} and {/if}{#if steamDefault}it's Steam's default for {users.length - own.length} game{users.length - own.length === 1 ? "" : "s"} without their own setting{/if}.
      Move them to:
    </p>
    {#if own.length}
      <div class="tags">{#each own as g (key(g))}<span class="tag wrap">{g.name}</span>{/each}</div>
    {/if}
    {#if choices.length}
      <label class="col" style="gap:4px"><span class="small muted">Replacement build{needSteam && needHeroic ? " (installed for both Steam and Heroic)" : ""}</span>
        <select class="field" bind:value={choice}>
          {#each choices as c (c.key)}<option value={c.key}>{c.label}</option>{/each}
        </select>
      </label>
      <p class="small muted">Their prefixes are updated for the new build afterwards.</p>
    {:else}
      <p class="err">No other build is installed for {needSteam && needHeroic ? "both Steam and Heroic" : needHeroic ? "Heroic" : "Steam"}. Add one first.</p>
    {/if}
  {:else}
    <p>No games use it.</p>
  {/if}

  <div class="row" style="justify-content:flex-end">
    <button class="btn" onclick={close}>Cancel</button>
    <button class="btn danger" disabled={app.busy || (mustMove && !picked)} onclick={remove}>
      {mustMove ? "Move games and uninstall" : "Uninstall"}
    </button>
  </div>
</dialog>

<style>
  dialog { border: 1px solid var(--line); border-radius: 14px; padding: 22px; width: min(540px, 92vw); box-shadow: 0 20px 60px rgba(20, 24, 40, 0.25); display: flex; flex-direction: column; gap: 12px; }
  dialog:not([open]) { display: none; }
  dialog::backdrop { background: rgba(20, 24, 40, 0.35); }
  p { margin: 0; color: var(--muted); line-height: 1.5; }
  .paths { margin: 0; padding: 0; list-style: none; overflow-wrap: anywhere; color: var(--muted); }
  .tags { display: flex; flex-wrap: wrap; gap: 4px; max-height: 120px; overflow: auto; }
  .err { color: var(--bad); }
</style>
