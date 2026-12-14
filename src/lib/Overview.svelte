<script lang="ts">
  import { api, key, type Build, type Game } from "./api";
  import { VARS } from "./vars";
  import { app, WRAP_NAMES, type Group } from "./state.svelte";

  /** Launch settings the build reads (not counting ones it only sets for itself). */
  const settingCount = (b: Build) => b.options.filter((o) => o.toggle || !o.assigned || VARS[o.key]).length;

  let search = $state("");
  let launcher = $state<"all" | "steam" | "heroic">("all");
  let onlyAttention = $state(false);
  let protonChoice = $state("__none");
  let updateAfter = $state(true);
  let showSystem = $state(false);
  /** How the games list is grouped (remembered). */
  let groupBy = $state<"proton" | "launcher" | "none">((localStorage.getItem("pm.groupBy") as "proton" | "launcher" | "none") ?? "proton");
  /** Groups opened or closed by hand (remembered); others open only when something needs attention. */
  let opened = $state<Record<string, boolean>>(JSON.parse(localStorage.getItem("pm.opened") ?? "{}"));
  $effect(() => localStorage.setItem("pm.groupBy", groupBy));
  $effect(() => localStorage.setItem("pm.opened", JSON.stringify(opened)));

  const stateOf = (g: Game) => app.live[key(g)] ?? g.state;
  const attention = (g: Game) => !["ok", "not-custom", "no-prefix", "updated"].includes(stateOf(g));

  const filtered = $derived(
    app.games.filter((g) => {
      if (launcher !== "all" && g.src !== launcher) return false;
      if (onlyAttention && !attention(g)) return false;
      const q = search.trim().toLowerCase();
      return !q || g.name.toLowerCase().includes(q) || g.tool_label.toLowerCase().includes(q) || g.env.some(([k]) => k.toLowerCase().includes(q));
    }),
  );
  const allShownSelected = $derived(filtered.length > 0 && filtered.every((g) => app.selected.has(key(g))));
  const counts = $derived({
    all: app.games.length,
    steam: app.games.filter((g) => g.src === "steam").length,
    heroic: app.games.filter((g) => g.src === "heroic").length,
    attention: app.games.filter(attention).length,
  });

  type GameGroup = { id: string; title: string; sub: string; games: Game[] };
  const gameGroups = $derived.by<GameGroup[]>(() => {
    if (groupBy === "none") return [{ id: "all", title: "", sub: "", games: filtered }];
    const m = new Map<string, Game[]>();
    for (const g of filtered) {
      const k = groupBy === "proton" ? g.tool_label || "Not custom Proton" : g.src;
      m.set(k, [...(m.get(k) ?? []), g]);
    }
    return [...m.entries()]
      .map(([k, games]) => {
        const steam = games.filter((g) => g.src === "steam").length;
        const sub = groupBy === "proton" ? [steam && `Steam ${steam}`, games.length - steam && `Heroic ${games.length - steam}`].filter(Boolean).join(" · ") : "";
        return { id: `${groupBy}:${k}`, title: groupBy === "launcher" ? (k === "steam" ? "Steam" : "Heroic") : k, sub, games };
      })
      .sort((a, b) => b.games.length - a.games.length);
  });

  const isOpen = (gg: GameGroup) => groupBy === "none" || app.expandAll || (opened[gg.id] ?? (!!search.trim() || onlyAttention || gg.games.some(attention)));
  const toggleOpen = (gg: GameGroup) => (opened = { ...opened, [gg.id]: !isOpen(gg) });
  function selectGroup(gg: GameGroup, on: boolean) {
    const s = new Set(app.selected);
    for (const g of gg.games) on ? s.add(key(g)) : s.delete(key(g));
    app.selected = s;
  }
  function summary(gg: GameGroup) {
    const by = new Map<string, number>();
    for (const g of gg.games) {
      const [lbl, tone] = stateLabel(stateOf(g));
      if (tone === "ok" || tone === "dim") continue;
      by.set(lbl, (by.get(lbl) ?? 0) + 1);
    }
    return [...by.entries()];
  }
  async function disableGlobalHud() {
    try {
      await api.disableGlobalMangohud();
      app.note("MangoHud is no longer on for every game: each game's toggle decides", "ok");
      app.flash("Done. Log out and back in (or restart) so Steam and Heroic start without it.");
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  /** Launch settings as short chips: the first two, then "+N". MangoHud and GameMode have their own toggles. */
  function chips(g: Game) {
    const all = [
      ...g.env.filter(([k]) => k !== "MANGOHUD").map(([k, v]) => ({ text: v !== "1" ? `${k}=${v}` : k, wrap: false })),
      ...(g.gamescope ? [{ text: "gamescope", wrap: true }] : []),
      ...(g.extra ? [{ text: g.extra, wrap: false }] : []),
    ];
    return { shown: all.slice(0, 2), more: all.length - 2, title: all.map((c) => c.text).join("\n") };
  }

  const selSteam = $derived(app.selectedGames.some((g) => g.src === "steam"));
  const selHeroic = $derived(app.selectedGames.some((g) => g.src === "heroic"));

  /** Bulk choice: "g:<name>" (a build; each launcher's games get that launcher's copy), "s:<dir>" (system build, Steam only) or "__default". */
  function groupBadge(g: Group) {
    return app.launchers.filter((l) => app.copyFor(g, l.id)).map((l) => l.apps[0]).join(" + ");
  }

  function stateLabel(s: string): [string, string] {
    switch (s) {
      case "ok": return ["Ready", "ok"];
      case "update": return ["Needs update", "warn"];
      case "updating": return ["Updating…", "info"];
      case "updated": return ["Updated", "ok"];
      case "failed": return ["Failed", "bad"];
      case "running": return ["Game running", "info"];
      case "unpacking": return ["Proton unpacking", "dim"];
      case "no-prefix": return ["Not started yet", "dim"];
      default: return ["Not custom Proton", "dim"];
    }
  }

  function toggleAll() {
    const on = !allShownSelected;
    const s = new Set(app.selected);
    for (const g of filtered) on ? s.add(key(g)) : s.delete(key(g));
    app.selected = s;
  }

  async function applyProton() {
    const targets = app.selectedTargets;
    if (protonChoice === "__none" || !targets.length) return;
    const steamT = targets.filter((t) => t.src === "steam");
    const heroicT = targets.filter((t) => t.src === "heroic");
    // Which folder each launcher's games go to.
    let steamDir: string | null = null;
    let heroicDir: string | null = null;
    let label = "Steam's default";
    if (protonChoice.startsWith("s:")) {
      steamDir = protonChoice.slice(2);
      label = app.builds.find((b) => b.dir === steamDir)?.display_name ?? steamDir;
    } else if (protonChoice.startsWith("g:")) {
      let g = app.groups.find((x) => x.name === protonChoice.slice(2));
      if (!g) return;
      label = g.label;
      for (const [ts, id] of [[steamT, "steam"], [heroicT, "heroic"]] as const) {
        if (!ts.length) continue;
        const c = await app.ensureCopy(g, id);
        if (!c) return;
        g = app.groups.find((x) => x.name === g!.name) ?? g;
        if (id === "steam") steamDir = c.dir;
        else heroicDir = c.dir;
      }
    }
    const skipHeroic = protonChoice === "__default" || protonChoice.startsWith("s:");
    if (!(await app.readyToWrite(targets))) return;
    try {
      app.busy = true;
      let n = 0;
      if (steamT.length) n += await api.setProton(steamT, steamDir);
      if (heroicT.length && !skipHeroic) n += await api.setProton(heroicT, heroicDir);
      app.note(`${n} game${n === 1 ? "" : "s"} switched to ${label}`, "ok");
      app.flash(`${n} game${n === 1 ? "" : "s"} switched to ${label}` + (skipHeroic && heroicT.length ? ` (${heroicT.length} Heroic skipped)` : ""));
      protonChoice = "__none";
      await app.refresh();
      if (updateAfter) await app.sync(targets);
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
    }
  }

  const time = (d: Date) => d.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
</script>

<div class="page">
  <section class="col" aria-labelledby="builds-h">
    <div class="row">
      <h2 id="builds-h" class="eyebrow">Proton builds</h2>
      <span class="small muted">Each launcher gets its own copy · Lutris and Faugus use Steam's</span>
      <span class="grow"></span>
      <button class="btn" onclick={() => (app.view = { name: "install" })}>+ Install Proton…</button>
    </div>
    <div class="builds">
      {#each app.groups as g (g.name)}
        {@const first = g.copies[0]}
        {@const builtin = first.builtin.filter((d) => !d.debug).length}
        {@const yours = Object.keys(first.saved ?? first.user ?? {}).length}
        {@const upd = app.updates.find((u) => g.copies.some((c) => c.dir === u.dir))}
        {@const used = g.copies.reduce((n, c) => n + c.used_by, 0)}
        <div class="card pad build">
          <strong class="bname">{g.label}</strong>
          <div class="row" style="gap:6px">
            {#if g.copies.some((c) => c.installed.latest)}<span class="pill info" title="Kept on the newest good release automatically">Auto-updates</span>{/if}
            {#if upd}<button class="pill warn as-btn" title={upd.rollback ? `${upd.current} is marked broken by its maker` : `Install ${upd.newest}`} onclick={() => (app.view = { name: "install", source: upd.source })}>{upd.rollback ? `Roll back: ${upd.newest}` : upd.variant_change ? "Switch to default variant" : `Update: ${upd.newest}`}</button>{/if}
            {#if g.copies.some((c) => c.steam_default)}<span class="pill dim" title="Steam games without their own Proton setting use this">Steam default</span>{/if}
          </div>
          <ul class="copies" aria-label={`${g.label}: installed for`}>
            {#each app.launchers as l (l.id)}
              {@const c = app.copyFor(g, l.id)}
              <li class:missing={!c}>
                <div class="lcol">
                  <span class="lname">{l.apps.join(" · ")}</span>
                  {#if c}<span class="small muted" title={c.dir}><span class="mono">{c.version || "?"}</span>{#if c.installed.variant_label}{" · "}<span class:unk={!c.installed.variant}>{c.installed.variant_label}</span>{/if} · {c.used_by} game{c.used_by === 1 ? "" : "s"}</span>{:else}<span class="small muted">not installed</span>{/if}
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
            <button class="link" title="Every launch setting this build reads, and what it does" onclick={() => (app.view = { name: "guide", build: g.name })}>{settingCount(first)} settings</button>
            <span class="muted small">·</span>
            <button class="link" onclick={() => (app.view = { name: "build", dir: first.dir })}>
              {builtin} defaults · {yours ? `${yours} of yours` : "none of yours"}
            </button>
          </div>
          <div class="row foot">
            <span class="small muted">Used by {used} game{used === 1 ? "" : "s"}</span>
            <span class="grow"></span>
            <button class="btn sm ghost warnbtn" disabled={app.busy} onclick={() => (app.removing = g.copies)}>Uninstall{g.copies.length > 1 ? " all" : ""}</button>
          </div>
        </div>
      {/each}
    </div>
    {#if app.systemBuilds.length}
      <button class="link small" onclick={() => (showSystem = !showSystem)}>
        {showSystem ? "Hide" : "Show"} {app.systemBuilds.length} system-wide build{app.systemBuilds.length === 1 ? "" : "s"} (from packages, Steam · Lutris · Faugus)
      </button>
      {#if showSystem}
        <div class="row">
          {#each app.systemBuilds as b (b.dir)}
            <button class="btn sm" onclick={() => (app.view = { name: "build", dir: b.dir })}>{b.display_name} <span class="muted mono">{b.version}</span></button>
          {/each}
        </div>
      {/if}
    {/if}
  </section>

  <div class="split">
    <section class="card games" aria-labelledby="games-h">
      <div class="card-head">
        <h2 id="games-h">Games</h2>
        <div class="seg" role="group" aria-label="Show">
          <button class:on={launcher === "all" && !onlyAttention} onclick={() => { launcher = "all"; onlyAttention = false; }}>All <span>{counts.all}</span></button>
          <button class:on={launcher === "steam" && !onlyAttention} onclick={() => { launcher = "steam"; onlyAttention = false; }}>Steam <span>{counts.steam}</span></button>
          <button class:on={launcher === "heroic" && !onlyAttention} onclick={() => { launcher = "heroic"; onlyAttention = false; }}>Heroic <span>{counts.heroic}</span></button>
          {#if counts.attention}
            <button class="att" class:on={onlyAttention} onclick={() => { onlyAttention = !onlyAttention; launcher = "all"; }}>Needs attention <span>{counts.attention}</span></button>
          {/if}
        </div>
        <span class="grow"></span>
        <label class="search"><span class="sr">Search games</span>
          <svg aria-hidden="true" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="11" cy="11" r="7" /><path d="M20 20l-3.5-3.5" /></svg>
          <input bind:value={search} placeholder="Search games, Proton, variables" />
        </label>
        <label class="row small" style="gap:6px"><span class="muted">Group by</span>
          <select class="field sm" bind:value={groupBy}>
            <option value="proton">Proton</option>
            <option value="launcher">Launcher</option>
            <option value="none">Nothing</option>
          </select>
        </label>
      </div>

      {#if app.ov?.mangohud_global}
        <div class="waitbar" role="status">
          <span><strong>MangoHud is on for every game</strong> (Goverlay's Global Enable), so turning it off for a game here does nothing.</span>
          <span class="grow"></span>
          <button class="btn sm primary" disabled={app.busy} onclick={disableGlobalHud}>Turn off for every game</button>
        </div>
      {/if}

      {#if app.pendingWrapCount}
        {@const ps = Object.values(app.pendingWraps)}
        {@const who = [ps.some((p) => p.target.src === "steam") ? "Steam" : "", ps.some((p) => p.target.src === "heroic") ? "Heroic" : ""].filter(Boolean).join(" and ")}
        <div class="waitbar" role="status">
          <span><strong>{app.pendingWrapCount} MangoHud/GameMode change{app.pendingWrapCount === 1 ? "" : "s"}</strong> waiting: {who} {who.includes("and") ? "are" : "is"} running, and has to close before its settings change.</span>
          <span class="grow"></span>
          <button class="btn sm ghost" onclick={() => app.discardWraps()}>Discard</button>
          <button class="btn sm primary" disabled={app.busy} onclick={() => app.applyWraps()}>Close {who} and apply</button>
        </div>
      {/if}

      {#if app.selected.size}
        <div class="bulk">
          <strong>{app.selected.size} selected</strong>
          <button class="btn sm ghost clr" onclick={() => app.setSelection([])} title="Clear the selection">Clear</button>
          <label class="row" style="gap:6px"><span class="sr">Proton</span>
            <select class="field" bind:value={protonChoice}>
              <option value="__none">Switch Proton to…</option>
              {#each app.groups as g (g.name)}
                <option value={`g:${g.name}`}>{g.label} ({groupBadge(g) || "add per launcher"})</option>
              {/each}
              {#if selSteam && !selHeroic}
                {#each app.systemBuilds as b (b.dir)}<option value={`s:${b.dir}`}>{b.display_name} (system)</option>{/each}
              {/if}
              {#if selSteam}<option value="__default">Steam's default</option>{/if}
            </select>
          </label>
          <label class="row small" style="gap:6px"><input type="checkbox" bind:checked={updateAfter} /> + update prefixes</label>
          <button class="btn sm primary" disabled={protonChoice === "__none" || app.busy} onclick={applyProton}>Apply Proton</button>
          <span class="sep"></span>
          <button class="btn sm soft" onclick={() => (app.view = { name: "launch" })}>Launch settings…</button>
          <button class="btn sm soft" disabled={app.syncing} onclick={() => app.sync(app.selectedTargets)}>Update prefixes</button>
        </div>
      {/if}

      <div class="scroll-x">
        <table class="t gt">
          <thead>
            <tr>
              <th scope="col" class="ck"><input type="checkbox" aria-label="Select all shown" checked={allShownSelected} onchange={toggleAll} /></th>
              <th scope="col">Title</th>
              {#if groupBy !== "proton"}<th scope="col" style="width:20%">Proton</th>{/if}
              <th scope="col" style="width:22%">Launch settings</th>
              <th scope="col" class="c" style="width:84px" title="MangoHud overlay (set it up in Goverlay)">MangoHud</th>
              <th scope="col" class="c" style="width:84px" title="Feral GameMode">GameMode</th>
              <th scope="col" style="width:120px">Prefix</th>
            </tr>
          </thead>
          {#each gameGroups as gg (gg.id)}
            {@const open = isOpen(gg)}
            {@const nsel = gg.games.filter((g) => app.selected.has(key(g))).length}
            <tbody>
              {#if groupBy !== "none"}
                <tr class="grp" onclick={(e) => { if (!(e.target as HTMLElement).closest("input")) toggleOpen(gg); }}>
                  <td class="ck"><input type="checkbox" aria-label={`Select all in ${gg.title}`} checked={nsel === gg.games.length} indeterminate={nsel > 0 && nsel < gg.games.length} onchange={(e) => selectGroup(gg, e.currentTarget.checked)} /></td>
                  <th scope="rowgroup" colspan={groupBy !== "proton" ? 6 : 5}>
                    <span class="row" style="gap:10px">
                      <button class="chev" aria-expanded={open} aria-label={`${open ? "Collapse" : "Expand"} ${gg.title}`} onclick={(e) => { e.stopPropagation(); toggleOpen(gg); }}>{open ? "▾" : "▸"}</button>
                      <strong>{gg.title}</strong>
                      <span class="small muted">{gg.games.length} game{gg.games.length === 1 ? "" : "s"}{gg.sub ? ` · ${gg.sub}` : ""}{nsel ? ` · ${nsel} selected` : ""}</span>
                      <span class="grow"></span>
                      {#each summary(gg) as [lbl, n] (lbl)}<span class="pill warn">{n} {lbl.toLowerCase()}</span>{:else}<span class="pill ok"><span class="dot"></span>All ready</span>{/each}
                    </span>
                  </th>
                </tr>
              {/if}
              {#if open}
                {#each gg.games as g (key(g))}
                  {@const [lbl, tone] = stateLabel(stateOf(g))}
                  {@const c = chips(g)}
                  <tr class:sel={app.selected.has(key(g))} onclick={(e) => { if (!(e.target as HTMLElement).closest("input")) app.toggle(key(g)); }}>
                    <td class="ck"><input type="checkbox" aria-label={`Select ${g.name}`} checked={app.selected.has(key(g))} onchange={() => app.toggle(key(g))} /></td>
                    <th scope="row" class="name">
                      <span class="ncell"><span class="gname" title={g.name}>{g.name}</span>
                      {#if groupBy !== "launcher"}<span class="src" class:heroic={g.src === "heroic"}>{g.src === "steam" ? "Steam" : "Heroic"}</span>{/if}
                      {#if groupBy === "proton" && g.src === "steam" && !g.own_setting}<span class="small muted" title="Follows Steam's default Proton">default</span>{/if}</span>
                    </th>
                    {#if groupBy !== "proton"}
                      <td class="nowrap">{g.tool_label || "—"}{#if g.src === "steam" && !g.own_setting}<span class="small muted"> · default</span>{/if}</td>
                    {/if}
                    <td>
                      <div class="tags" title={c.title}>
                        {#each c.shown as t, i (i)}<span class="tag" class:wrap={t.wrap}>{t.text}</span>{/each}
                        {#if c.more > 0}<span class="small muted">+{c.more}</span>{/if}
                        {#if !c.shown.length}<span class="small muted">—</span>{/if}
                      </div>
                    </td>
                    {#each ["mangohud", "gamemode"] as const as w (w)}
                      {@const waiting = app.pendingWraps[key(g)]?.[w] !== undefined}
                      <td class="c">
                        <input type="checkbox" class="switch sm" class:waiting
                          aria-label={`${WRAP_NAMES[w]} for ${g.name}`}
                          title={waiting ? `Waiting for ${g.src === "steam" ? "Steam" : "Heroic"} to close` : `${WRAP_NAMES[w]} ${g[w] ? "on" : "off"}`}
                          checked={app.wrapOn(g, w)} disabled={app.busy}
                          onchange={() => app.toggleWrap(g, w)} />
                      </td>
                    {/each}
                    <td>{#if tone === "ok"}<span class="okst"><span class="dot"></span>{lbl}</span>{:else}<span class={`pill ${tone}`}><span class="dot"></span>{lbl}</span>{/if}</td>
                  </tr>
                {/each}
              {/if}
            </tbody>
          {:else}
            <tbody><tr><td colspan="7" class="muted" style="text-align:center;height:80px">{app.loading ? "Reading your games…" : "No games match."}</td></tr></tbody>
          {/each}
        </table>
      </div>
    </section>

    <aside class="col side">
      <section class="card pad col" aria-labelledby="act-h">
        <h2 id="act-h">Activity</h2>
        {#each app.log.slice(0, 12) as l, i (i)}
          <div class="act">
            <span class="adot" class:okd={l.tone === "ok"} class:badd={l.tone === "bad"}></span>
            <div><div class="atext">{l.text}</div><div class="small muted">{time(l.at)}</div></div>
          </div>
        {:else}
          <div class="small muted">Changes and prefix updates show up here.</div>
        {/each}
      </section>
    </aside>
  </div>
</div>

<style>
  .page { max-width: 1440px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 24px; }
  .builds { display: grid; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); gap: 14px; }
  .build { display: flex; flex-direction: column; gap: 8px; }
  .bname { font-size: 15px; font-weight: 600; flex: 1 1 auto; min-width: 0; overflow-wrap: anywhere; }
  .nowrap { white-space: nowrap; }
  .copies { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .copies li { display: flex; align-items: center; gap: 8px; min-height: 30px; padding: 0 4px 0 10px; border-radius: 8px; background: #f6f7f9; }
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
  .split { display: flex; flex-wrap: wrap; gap: 24px; align-items: flex-start; }
  .games { flex: 999 1 640px; min-width: 0; overflow: hidden; }
  .side { flex: 1 1 280px; max-width: 360px; }
  .search { display: flex; align-items: center; gap: 8px; height: 34px; width: 260px; padding: 0 10px; border-radius: 8px; border: 1px solid var(--field); color: var(--muted); }
  .search input { border: 0; outline: 0; flex: 1; min-width: 0; background: transparent; }
  .bulk { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 10px 16px; background: var(--accent-soft); border-bottom: 1px solid #d5ddff; color: var(--accent-ink); }
  .waitbar { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 10px 16px; background: var(--warn-soft); border-bottom: 1px solid #f3d9a4; color: var(--warn); font-size: 13px; }
  .bulk .field { height: 30px; border-color: var(--accent-line); }
  .sep { width: 1px; height: 22px; background: var(--accent-line); }
  .tags { display: flex; flex-wrap: nowrap; align-items: center; gap: 4px; overflow: hidden; }
  .field.sm { height: 30px; }
  .gt th, .gt td { height: 40px; }
  .gt thead th { height: 34px; }
  .gt .ck { width: 44px; }
  .gt tr.grp th, .gt tr.grp td { background: #f7f8fa; height: 44px; cursor: pointer; font-weight: 400; }
  .gt tr.grp:hover th, .gt tr.grp:hover td { background: #f1f3f6; }
  .chev { width: 22px; height: 22px; border: 0; background: transparent; cursor: pointer; color: var(--muted); padding: 0; font-size: 13px; }
  .gt { table-layout: fixed; }
  .ncell { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .gname { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .ncell .src { margin-left: 0; flex: none; }
  .bulk select.field { max-width: 200px; }
  .bulk { column-gap: 8px; }
  .bulk { row-gap: 8px; }
  .clr { margin-left: -8px; color: var(--accent-ink); text-decoration: underline; }
  .src { margin-left: 8px; font-size: 11px; padding: 1px 6px; border-radius: 5px; background: #eef1f6; color: var(--muted); }
  .src.heroic { background: #f3eefe; color: #5b3fa8; }
  .okst { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--ok); }
  tbody tr { cursor: default; }
  .act { display: flex; gap: 10px; }
  .adot { width: 8px; height: 8px; margin-top: 6px; flex: none; border-radius: 4px; background: var(--faint); }
  .adot.okd { background: var(--ok-dot); }
  .adot.badd { background: #d64545; }
  .atext { overflow-wrap: anywhere; }
</style>
