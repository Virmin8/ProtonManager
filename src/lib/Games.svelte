<script lang="ts">
  import { api, key, launcherName, type Game } from "./api";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { app, ALL_GAMES_NOTE, WRAP_NAMES, type Group, type Wrap } from "./state.svelte";
  import PendingWraps from "./PendingWraps.svelte";
  import { chips as upChips, fgChips, mlfgBlocker, optiscalerReason, rrChips, upgradePlan } from "./upscale";
  import { capLabel, capOf } from "./fpscap";

  let search = $state("");
  let launcher = $state<"all" | "steam" | "heroic" | "pm">("all");
  let onlyAttention = $state(false);
  let protonChoice = $state("__none");
  let updateAfter = $state(true);
  /** How the games list is grouped (remembered). */
  let groupBy = $state<"proton" | "launcher" | "none">((localStorage.getItem("pm.groupBy") as "proton" | "launcher" | "none") ?? "proton");
  /** Groups opened or closed by hand (remembered); others open only when something needs attention. */
  let opened = $state<Record<string, boolean>>(JSON.parse(localStorage.getItem("pm.opened") ?? "{}"));
  $effect(() => localStorage.setItem("pm.groupBy", groupBy));
  /** How games are ordered, within each group (remembered). */
  type SortBy = "name" | "name-desc" | "launcher" | "proton" | "attention" | "settings";
  const SORTS: Record<SortBy, string> = { name: "Name, A to Z", "name-desc": "Name, Z to A", launcher: "Launcher", proton: "Proton", attention: "Needs attention first", settings: "Most launch settings" };
  let sortBy = $state<SortBy>(((s) => (s && s in SORTS ? s : "name"))(localStorage.getItem("pm.gamesSort")) as SortBy);
  $effect(() => localStorage.setItem("pm.gamesSort", sortBy));
  $effect(() => localStorage.setItem("pm.opened", JSON.stringify(opened)));

  const stateOf = (g: Game) => app.live[key(g)] ?? g.state;
  const attention = (g: Game) => !["ok", "not-custom", "no-prefix", "updated"].includes(stateOf(g));

  const byName = (a: Game, b: Game) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true });
  const LAUNCHERS: Game["src"][] = ["steam", "heroic", "pm"];
  function order(a: Game, b: Game): number {
    switch (sortBy) {
      case "name-desc":
        return byName(b, a);
      case "launcher":
        return LAUNCHERS.indexOf(a.src) - LAUNCHERS.indexOf(b.src) || byName(a, b);
      case "proton":
        return (a.tool_label || "~").localeCompare(b.tool_label || "~", undefined, { numeric: true }) || byName(a, b);
      case "attention":
        return Number(attention(b)) - Number(attention(a)) || byName(a, b);
      case "settings":
        return chips(b).count - chips(a).count || byName(a, b);
      default:
        return byName(a, b);
    }
  }
  const filtered = $derived(
    app.games
      .filter((g) => {
        if (launcher !== "all" && g.src !== launcher) return false;
        if (onlyAttention && !attention(g)) return false;
        const q = search.trim().toLowerCase();
        return !q || g.name.toLowerCase().includes(q) || g.tool_label.toLowerCase().includes(q) || g.env.some(([k]) => k.toLowerCase().includes(q));
      })
      .sort(order),
  );
  const allShownSelected = $derived(filtered.length > 0 && filtered.every((g) => app.selected.has(key(g))));
  const counts = $derived({
    all: app.games.length,
    steam: app.games.filter((g) => g.src === "steam").length,
    heroic: app.games.filter((g) => g.src === "heroic").length,
    pm: app.games.filter((g) => g.src === "pm").length,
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
        const heroic = games.filter((g) => g.src === "heroic").length;
        const pm = games.length - steam - heroic;
        const sub = groupBy === "proton" ? [steam && `Steam ${steam}`, heroic && `Heroic ${heroic}`, pm && `Proton Manager ${pm}`].filter(Boolean).join(" · ") : "";
        return { id: `${groupBy}:${k}`, title: groupBy === "launcher" ? launcherName(k as Game["src"]) : k, sub, games };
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
      app.note("MangoHud is no longer enabled globally. Each game's switch now controls it.", "ok");
      app.flash(`Done. Log out and back in, or restart, so that ${[app.has("steam") && "Steam", app.has("heroic") && "Heroic"].filter(Boolean).join(" and ") || "games"} start without it.`);
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  /** Icons that failed to load: show the letter instead. */
  let broken = $state(new Set<string>());
  /** A game's small picture: its icon, else its cover (games you add get only a cover). */
  const thumb = (g: Game) => g.icon || g.cover;
  /** What the updaters on for this game replace its upscalers with: its own options over its build's. */
  function planOf(g: Game) {
    const b = app.builds.find((x) => x.dir === g.proton_dir);
    const env: Record<string, string> = { ...(b?.user ?? {}), ...Object.fromEntries(g.env) };
    // the OptiScaler and ML FG switches show waiting changes too
    if (app.wrapOn(g, "optiscaler")) env.PROTON_USE_OPTISCALER ??= app.optiscalerValue(g);
    else delete env.PROTON_USE_OPTISCALER;
    if (app.wrapOn(g, "mlfg")) env.PROTON_MLFG_UPGRADE ??= "1";
    else delete env.PROTON_MLFG_UPGRADE;
    return upgradePlan(app.upscalers[key(g)], b, env, app.ov?.system);
  }

  // MangoHud frame rate limit: MangoHud.conf's for every game, or the game's own (MANGOHUD_CONFIG)
  const globalCap = $derived(app.ov?.mangohud_fps_limit ?? null);
  const showCap = $derived(app.has("mangohud") && app.games.some((g) => app.wrapOn(g, "mangohud")));
  // MangoHud and GameMode columns only while they are installed
  const hasHud = $derived(app.has("mangohud"));
  const hasGm = $derived(app.has("gamemode"));
  const ncols = $derived(9 + (groupBy !== "launcher" ? 1 : 0) + (groupBy !== "proton" ? 1 : 0) + (app.mlfgGpu ? 1 : 0) + (showCap ? 1 : 0) - (hasHud ? 0 : 1) - (hasGm ? 0 : 1));
  let capEdit = $state<string | null>(null);
  let capDraft = $state("");
  function editCap(g: Game) {
    capEdit = key(g);
    const own = capOf(g.env);
    capDraft = own === null ? "" : String(own);
  }
  async function saveCap(g: Game) {
    if (capEdit !== key(g)) return;
    const v = capDraft.trim();
    capEdit = null;
    const n = v === "" ? null : Math.round(Number(v));
    if (n !== null && (!Number.isFinite(n) || n < 0)) return app.flash("Enter a whole number of frames per second, or 0 for unlimited.", "bad");
    if (n === capOf(g.env)) return;
    await app.setFpsCap(g, n);
  }
  function focusSelect(el: HTMLInputElement) {
    el.focus();
    el.select();
  }

  /** A game's launch settings (as its panel lists them): how many, and a tooltip listing them. */
  function chips(g: Game) {
    const all = app.launchSettings(g);
    const star = all.some((c) => c.kind === "all") ? `\n\n* ${ALL_GAMES_NOTE}` : "";
    return { count: all.length, title: `${all.length} launch setting${all.length === 1 ? "" : "s"}:\n` + all.map((c) => c.text + (c.kind === "all" ? " *" : c.kind === "override" ? " (this game only, not All games)" : c.kind === "wrap" ? " (wrapper)" : "")).join("\n") + star };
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
      case "no-prefix": return ["Not yet run", "dim"];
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
    const pmT = targets.filter((t) => t.src === "pm");
    let pmDir: string | null = null;
    // Which folder each launcher's games go to.
    let steamDir: string | null = null;
    let heroicDir: string | null = null;
    let label = "Steam's default";
    if (protonChoice.startsWith("s:")) {
      steamDir = protonChoice.slice(2);
      pmDir = steamDir;
      label = app.builds.find((b) => b.dir === steamDir)?.display_name ?? steamDir;
    } else if (protonChoice.startsWith("g:")) {
      let g = app.groups.find((x) => x.name === protonChoice.slice(2));
      if (!g) return;
      label = g.label;
      pmDir = app.dirForLibrary(g) ?? null;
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
      if (pmT.length && pmDir) n += await api.setProton(pmT, pmDir);
      app.note(`${n} game${n === 1 ? "" : "s"} switched to ${label}`, "ok");
      app.flash(`${n} game${n === 1 ? "" : "s"} switched to ${label}` + (skipHeroic && heroicT.length ? ` (${heroicT.length} Heroic games skipped)` : ""));
      protonChoice = "__none";
      await app.reopenLaunchers();
      await app.refresh();
      if (updateAfter) await app.sync(targets);
    } catch (e) {
      app.fail(e);
      await app.reopenLaunchers();
    } finally {
      app.busy = false;
    }
  }
</script>

<div class="page">
  <header class="phead">
    <div><h1 class="title">Game settings</h1><div class="small muted">Select games to change their Proton build, edit launch settings or update prefixes in one step.</div></div>
  </header>
      <section class="card games" aria-label="Games">
        <div class="card-head">
          <div class="seg" role="group" aria-label="Show">
            <button class:on={launcher === "all" && !onlyAttention} onclick={() => { launcher = "all"; onlyAttention = false; }}>All <span>{counts.all}</span></button>
            <button class:on={launcher === "steam" && !onlyAttention} onclick={() => { launcher = "steam"; onlyAttention = false; }}>Steam <span>{counts.steam}</span></button>
            {#if counts.heroic}<button class:on={launcher === "heroic" && !onlyAttention} onclick={() => { launcher = "heroic"; onlyAttention = false; }}>Heroic <span>{counts.heroic}</span></button>{/if}
            {#if counts.pm}<button class:on={launcher === "pm" && !onlyAttention} onclick={() => { launcher = "pm"; onlyAttention = false; }}>Proton Manager <span>{counts.pm}</span></button>{/if}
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
          <label class="row small" style="gap:6px"><span class="muted">Sort by</span>
            <select class="field sm" bind:value={sortBy}>
              {#each Object.entries(SORTS) as [v, label] (v)}<option value={v}>{label}</option>{/each}
            </select>
          </label>
        </div>

        {#each [["mangohud", "MangoHud", "mangohud"], ["gamemode", "GameMode", "gamemode"]] as const as [w, label, pkg] (w)}
          {@const gs = app.stranded(w)}
          {#if gs.length}
            <div class="waitbar" role="alert">
              <span><strong>{label} is not installed, but {gs.length} game{gs.length === 1 ? " still uses" : "s still use"} it</strong>: {gs.map((g) => g.name).join(", ")}. Steam and Heroic cannot start {gs.length === 1 ? "it" : "them"} until it is turned off or {label} is installed (sudo pacman -S {pkg}).</span>
              <span class="grow"></span>
              <button class="btn sm primary" disabled={app.busy} onclick={() => app.turnOffMissing(w)}>Turn off</button>
            </div>
          {/if}
        {/each}

        {#if hasHud && app.ov?.mangohud_global}
          <div class="waitbar" role="status">
            <span><strong>MangoHud is enabled for every game</strong> (Goverlay's Global Enable), so turning it off for a single game here has no effect.</span>
            <span class="grow"></span>
            <button class="btn sm primary" disabled={app.busy} onclick={disableGlobalHud}>Disable globally</button>
          </div>
        {/if}

        <PendingWraps />

        {#if app.selected.size}
          <div class="bulk">
            <strong>{app.selected.size} selected</strong>
            <button class="btn sm ghost clr" onclick={() => app.setSelection([])} title="Clear the selection">Clear</button>
            <label class="row" style="gap:6px"><span class="sr">Proton</span>
              <select class="field" bind:value={protonChoice}>
                <option value="__none">Change Proton build to…</option>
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

        {#snippet wrapSwitch(g: Game, w: Wrap, hint: string)}
          {@const waiting = app.pendingWraps[key(g)]?.[w] !== undefined}
          <input type="checkbox" class="switch sm" class:waiting
            aria-label={`${WRAP_NAMES[w]} for ${g.name}`}
            title={waiting ? `Waiting for ${launcherName(g.src)} to close` : `${WRAP_NAMES[w]} ${g[w] ? "on" : "off"}${hint ? `\n${hint}` : ""}`}
            checked={app.wrapOn(g, w)} disabled={app.busy}
            onchange={() => app.toggleWrap(g, w)} />
        {/snippet}

        <div class="scroll-x gwrap">
          <table class="t gt">
            <thead>
              <tr>
                <th scope="col" class="ck pin0"><input type="checkbox" aria-label="Select all shown" checked={allShownSelected} onchange={toggleAll} /></th>
                <th scope="col" class="pin1">Title</th>
                {#if groupBy !== "launcher"}<th scope="col" class="c">Launcher</th>{/if}
                {#if groupBy !== "proton"}<th scope="col">Proton</th>{/if}
                <th scope="col" class="c">Launch settings</th>
                <th scope="col" title="Upscalers the game ships, found from the DLLs in its folder. FSR 1 and 2 are often built into the game itself and cannot be detected.">Upscalers{#if !app.upscalersLoaded}<span class="small muted"> …</span>{/if}</th>
                <th scope="col" title="Frame generation the game ships, found from the DLLs in its folder">Frame Generation</th>
                <th scope="col" title="Ray reconstruction (ML denoising for ray tracing) the game ships, found from the DLLs in its folder">Ray Reconstruction</th>
                {#if hasHud}<th scope="col" class="c" title="MangoHud overlay (configured in Goverlay)">MangoHud</th>{/if}
                {#if showCap}<th scope="col" class="c" title={`MangoHud frame rate limit. Every game with MangoHud on uses the global limit (${globalCap ? `${globalCap} FPS` : "none"}, set in Settings) unless it has its own. Click a value to change it.`}>FPS limit</th>{/if}
                {#if hasGm}<th scope="col" class="c" title="Feral GameMode">GameMode</th>{/if}
                <th scope="col" class="c optic" title="OptiScaler: replaces the game's upscaler with another (★ recommended for this PC)">OptiScaler</th>
                {#if app.mlfgGpu}<th scope="col" class="c" title={`AMD's machine-learning frame generation in place of the game's FSR frame generation (PROTON_MLFG_UPGRADE). Detected GPU: RDNA ${app.mlfgGpu === 11 ? "3 (emulated and slower)" : "4"}.`}>ML FG</th>{/if}
                <th scope="col">Prefix</th>
              </tr>
            </thead>
            {#each gameGroups as gg (gg.id)}
              {@const open = isOpen(gg)}
              {@const nsel = gg.games.filter((g) => app.selected.has(key(g))).length}
              <tbody>
                {#if groupBy !== "none"}
                  <tr class="grp" onclick={(e) => { if (!(e.target as HTMLElement).closest("input")) toggleOpen(gg); }}>
                    <td class="ck pin0"><input type="checkbox" aria-label={`Select all in ${gg.title}`} checked={nsel === gg.games.length} indeterminate={nsel > 0 && nsel < gg.games.length} onchange={(e) => selectGroup(gg, e.currentTarget.checked)} /></td>
                    <th scope="rowgroup" colspan={ncols}>
                      <span class="row grow-row">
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
                    {@const up = app.upscalers[key(g)]}
                    {@const why = optiscalerReason(up, app.ov?.system)}
                    {@const plan = planOf(g)}
                    {@const ups = upChips(up, plan)}
                    {@const fgs = fgChips(up, plan)}
                    {@const rrs = rrChips(up, plan)}
                    <tr class:sel={app.selected.has(key(g))} onclick={(e) => { if (!(e.target as HTMLElement).closest("input")) app.toggle(key(g)); }}>
                      <td class="ck pin0"><input type="checkbox" aria-label={`Select ${g.name}`} checked={app.selected.has(key(g))} onchange={() => app.toggle(key(g))} /></td>
                      <th scope="row" class="name pin1">
                        <span class="ncell">
                          {#if thumb(g) && !broken.has(thumb(g))}
                            <img class="gicon" src={convertFileSrc(thumb(g))} alt="" loading="lazy" onerror={() => (broken = new Set([...broken, thumb(g)]))} />
                          {:else}<span class="gicon none" aria-hidden="true">{g.name.slice(0, 1)}</span>{/if}
                          <span class="gname" title={g.name}>{g.name}</span>
                          {#if groupBy === "proton" && g.src === "steam" && !g.own_setting}<span class="small muted" title="Follows Steam's default Proton">default</span>{/if}
                        </span>
                      </th>
                      {#if groupBy !== "launcher"}
                        <td class="c"><span class="src" class:heroic={g.src === "heroic"} class:pm={g.src === "pm"}>{g.src === "pm" ? "Proton Manager" : launcherName(g.src)}</span></td>
                      {/if}
                      {#if groupBy !== "proton"}
                        <td class="nowrap" title={g.tool_label}>{g.tool_label || "—"}{#if g.src === "steam" && !g.own_setting}<span class="small muted"> · default</span>{/if}</td>
                      {/if}
                      <td class="c">
                        {#if c.count}<span class="lcount" title={c.title}>{c.count}</span>{:else}<span class="small muted" title="No launch settings">—</span>{/if}
                      </td>
                      <td>
                        <div class="tags uptags">
                          {#each ups as u (u.kind)}<span class={`up ${u.kind}`} class:upg={!!u.up} title={u.title}>{u.text}{#if u.up}<span class="arrow" aria-label=", upgraded">↑</span>{/if}</span>{/each}
                          {#if up && !ups.length}<span class="small muted" title="No DLSS, FSR or XeSS files were found in the game folder. FSR 1 or 2 may still be built into the game.">Not supported</span>{/if}
                          {#if !up && app.upscalersLoaded}<span class="small muted" title={g.dir ? `Could not read ${g.dir}` : "Game folder unknown"}>—</span>{/if}
                        </div>
                      </td>
                      <td>
                        <div class="tags uptags">
                          {#each fgs as u (u.kind)}<span class={`up ${u.kind}`} class:upg={!!u.up} title={u.title}>{u.text}{#if u.up}<span class="arrow" aria-label=", upgraded">↑</span>{/if}</span>{/each}
                          {#if up && !fgs.length}<span class="small muted" title="No DLSS, FSR or XeSS frame generation files were found in the game folder">Not supported</span>{/if}
                          {#if !up && app.upscalersLoaded}<span class="small muted">—</span>{/if}
                        </div>
                      </td>
                      <td>
                        <div class="tags uptags">
                          {#each rrs as u (u.kind)}<span class={`up ${u.kind}`} class:upg={!!u.up} title={u.title}>{u.text}{#if u.up}<span class="arrow" aria-label=", upgraded">↑</span>{/if}</span>{/each}
                          {#if up && !rrs.length}<span class="small muted" title="No DLSS or FSR ray reconstruction files were found in the game folder">Not supported</span>{/if}
                          {#if !up && app.upscalersLoaded}<span class="small muted">—</span>{/if}
                        </div>
                      </td>
                      {#if hasHud}<td class="c">{@render wrapSwitch(g, "mangohud", "")}</td>{/if}
                      {#if showCap}
                        {@const own = capOf(g.env)}
                        <td class="c cap">
                          {#if capEdit === key(g)}
                            <input class="field capin mono" type="text" inputmode="numeric" placeholder={globalCap ? String(globalCap) : "None"} bind:value={capDraft}
                              aria-label={`Frame rate limit for ${g.name}`} title="Enter a number of frames per second, 0 for unlimited, or leave empty to use the global limit"
                              use:focusSelect onkeydown={(e) => { if (e.key === "Enter") saveCap(g); else if (e.key === "Escape") capEdit = null; }} onblur={() => saveCap(g)} />
                          {:else if !app.wrapOn(g, "mangohud")}
                            <span class="small muted" title={own === null ? "MangoHud is off for this game, so no frame rate limit applies" : `Own limit ${capLabel(own)}; it applies once MangoHud is on`}>—</span>
                          {:else if own !== null}
                            <span class="capv">
                              <button class="capbtn own" disabled={app.busy} title={`${g.name} has its own limit (MANGOHUD_CONFIG). Click to change it.`} onclick={() => editCap(g)}>{capLabel(own)}</button>
                              <button class="capx" disabled={app.busy} aria-label={`Use the global limit for ${g.name}`} title={`Use the global limit (${globalCap ? globalCap : "none"})`} onclick={() => app.setFpsCap(g, null)}>×</button>
                            </span>
                          {:else}
                            <button class="capbtn" disabled={app.busy} title={`Global limit from MangoHud.conf. Click to set a limit for ${g.name} only.`} onclick={() => editCap(g)}>{globalCap ? globalCap : "None"}</button>
                          {/if}
                        </td>
                      {/if}
                      {#if hasGm}<td class="c">{@render wrapSwitch(g, "gamemode", "")}</td>{/if}
                      <td class="c optic">
                        <span class="opti" class:starred={!!why}>
                          {#if why}<span class="star" role="img" aria-label="Recommended" title={`Recommended for this PC: ${why}`}>★</span>{/if}
                          {#if app.optiscalerWorks(g) || g.optiscaler}
                            {@render wrapSwitch(g, "optiscaler", `${g.optiscaler ? `PROTON_USE_OPTISCALER=${g.env.find(([k]) => k === "PROTON_USE_OPTISCALER")?.[1]}` : `Turns on PROTON_USE_OPTISCALER=${app.optiscalerValue(g)}`}${why ? `\n★ ${why}` : ""}${up?.optiscaler_files ? "\nOptiScaler files are already in the game folder (installed manually)." : ""}`)}
                          {:else}<span class="small muted" title={`${g.tool_label || "This Proton"} cannot install OptiScaler. Use GE, CachyOS or Wineland.`}>—</span>{/if}
                        </span>
                      </td>
                      {#if app.mlfgGpu}
                        {@const block = mlfgBlocker(up, app.wrapOn(g, "optiscaler"))}
                        <td class="c">
                          {#if !app.buildReads(g, "PROTON_MLFG_UPGRADE") && !g.mlfg}
                            <span class="small muted" title={`${g.tool_label || "This Proton"} does not support ML frame generation. Use GE, CachyOS or Wineland.`}>—</span>
                          {:else if block && !g.mlfg}
                            <span class="small muted" title={block}>—</span>
                          {:else}
                            {@render wrapSwitch(g, "mlfg", g.mlfg ? "PROTON_MLFG_UPGRADE=1" : "Sets PROTON_MLFG_UPGRADE=1 so that AMD's ML frame generation replaces the game's FSR frame generation. Frame generation must also be enabled in the game.")}
                          {/if}
                        </td>
                      {/if}
                      <td>{#if tone === "ok"}<span class="okst"><span class="dot"></span>{lbl}</span>{:else}<span class={`pill ${tone}`}><span class="dot"></span>{lbl}</span>{/if}</td>
                    </tr>
                  {/each}
                {/if}
              </tbody>
            {:else}
              <tbody><tr><td colspan={ncols + 1} class="muted" style="text-align:center;height:80px">{app.loading ? "Loading games…" : "No games match."}</td></tr></tbody>
            {/each}
          </table>
        </div>
      </section>
</div>

<style>
  .up { font-size: 11px; font-weight: 600; padding: 2px 6px; border-radius: 5px; white-space: nowrap; }
  .up.dlss { background: var(--dlss-soft); color: var(--dlss-ink); }
  .up.fsr { background: var(--fsr-soft); color: var(--fsr-ink); }
  .up.xess { background: var(--xess-soft); color: var(--xess-ink); }
  .tags.uptags { gap: 3px; }
  /* columns start at their widest cell; spare width is shared out across them */
  .gwrap .gt { width: 100%; }
  .gt th, .gt td { white-space: nowrap; }
  .gt th, .gt td { border-right: 1px solid var(--line-soft); }
  .gt th:last-child, .gt td:last-child { border-right: 0; }
  .gt tr.grp th { border-right: 0; }
  .lcount { display: inline-grid; place-items: center; min-width: 22px; height: 20px; padding: 0 6px; border-radius: 10px; background: var(--chip); color: var(--ink, #222); font-size: 12px; font-weight: 600; cursor: help; }
  .gt .optic { padding-left: 24px; padding-right: 24px; }
  .gt .cap { min-width: 84px; }
  .capbtn { border: 1px solid transparent; background: none; color: var(--muted); font: inherit; font-variant-numeric: tabular-nums; padding: 2px 8px; border-radius: 6px; cursor: pointer; }
  .capbtn:hover:not(:disabled) { border-color: var(--line); background: var(--hover); color: var(--ink); }
  .capbtn.own { color: var(--ink); font-weight: 600; background: var(--chip); }
  .capv { display: inline-flex; align-items: center; gap: 2px; }
  .capx { border: 0; background: none; color: var(--muted); font-size: 14px; line-height: 1; width: 18px; height: 18px; border-radius: 50%; cursor: pointer; }
  .capx:hover:not(:disabled) { background: var(--hover); color: var(--ink); }
  .capin { width: 72px; height: 26px; text-align: center; padding: 0 6px; }
  .up .arrow { margin-left: 2px; font-weight: 700; }
  /* the checkbox and title stay put while the table scrolls sideways */
  .gt .pin0, .gt .pin1 { position: sticky; z-index: 2; background: var(--panel); }
  .gt .pin0 { left: 0; }
  .gt .pin1 { left: 44px; box-shadow: 1px 0 0 var(--line-soft); }
  .gt thead .pin0, .gt thead .pin1 { background: var(--head); z-index: 3; }
  .gt tbody tr.sel .pin0, .gt tbody tr.sel .pin1 { background: var(--sel); }
  .gt tbody tr:hover .pin0, .gt tbody tr:hover .pin1 { background: var(--hover); }
  .gt tbody tr.sel:hover .pin0, .gt tbody tr.sel:hover .pin1 { background: var(--sel-hover); }
  .gicon { width: 24px; height: 24px; flex: none; border-radius: 5px; object-fit: cover; background: var(--line-soft); }
  .gicon.none { display: inline-grid; place-items: center; font-size: 12px; font-weight: 600; color: var(--muted); }
  .grow-row { gap: 10px; }
  .clip { overflow: hidden; text-overflow: ellipsis; max-width: 0; }
  /* the ★ sits to the left of the switch, so every switch lines up */
  .opti { position: relative; display: inline-block; vertical-align: middle; line-height: 0; }
  /* every switch on the same line, whichever column it's in */
  .gt td :global(input.switch) { display: inline-block; vertical-align: middle; margin: 0; }
  .star { position: absolute; right: calc(100% + 5px); top: 50%; transform: translateY(-50%); color: var(--star); font-size: 15px; line-height: 1; cursor: help; }
  .page { max-width: none; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 18px; }
  .phead { display: flex; align-items: flex-end; gap: 12px; flex-wrap: wrap; }
  .title { font-family: var(--display); font-size: 22px; font-weight: 600; }
  .games { min-width: 0; overflow: hidden; }
  .nowrap { white-space: nowrap; }
  .as-btn { border: 0; cursor: pointer; }
  .search { display: flex; align-items: center; gap: 8px; height: var(--field-h); width: 260px; max-width: 100%; padding: 0 10px; border-radius: var(--r-field); border: 1px solid var(--field); color: var(--muted); }
  .search input { border: 0; outline: 0; flex: 1; min-width: 0; background: transparent; }
  .bulk { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 10px 16px; background: var(--accent-soft); border-bottom: 1px solid var(--bulk-line); color: var(--accent-ink); }
  .waitbar { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 10px 16px; background: var(--warn-soft); border-bottom: 1px solid var(--warn-edge); color: var(--warn); font-size: 13px; }
  .bulk .field { height: 30px; border-color: var(--accent-line); }
  .sep { width: 1px; height: 22px; background: var(--accent-line); }
  .tags { display: flex; flex-wrap: nowrap; align-items: center; gap: 4px; overflow: hidden; }
  .field.sm { height: 30px; }
  .gt th, .gt td { height: 40px; }
  .gt thead th { height: 34px; }
  .gt .ck { width: 44px; min-width: 44px; max-width: 44px; box-sizing: border-box; }
  .gt tr.grp th, .gt tr.grp td { background: var(--tint); height: 44px; cursor: pointer; font-weight: 400; }
  .gt tr.grp:hover th, .gt tr.grp:hover td { background: var(--tint-hover); }
  .chev { width: 22px; height: 22px; border: 0; background: transparent; cursor: pointer; color: var(--muted); padding: 0; font-size: 13px; }
  .gt { table-layout: auto; }
  .ncell { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .gname { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
  .bulk select.field { max-width: 200px; }
  .bulk { column-gap: 8px; }
  .bulk { row-gap: 8px; }
  .clr { margin-left: -8px; color: var(--accent-ink); text-decoration: underline; }
  .src { font-size: 11px; padding: 1px 6px; border-radius: 5px; background: var(--chip); color: var(--muted); }
  .src.heroic { background: var(--heroic-soft); color: var(--heroic-ink); }
  .src.pm { background: var(--pm-soft); color: var(--pm-ink); }
  .okst { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; color: var(--ok); }
  tbody tr { cursor: default; }
</style>
