<script lang="ts">
  // The game library: Steam games (launched through Steam) and Proton Manager's own (launched
  // in-house through umu-run), as a grid of covers or a list. Each game's settings open beside it.
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { key, LAUNCHER_NAMES, type Game, type LibGame } from "./api";
  import { app } from "./state.svelte";
  import GamePanel from "./GamePanel.svelte";
  import ProtonDb from "./ProtonDb.svelte";
  import Scs from "./Scs.svelte";
  import ImportGames from "./ImportGames.svelte";
  import AddGame from "./AddGame.svelte";
  import PendingWraps from "./PendingWraps.svelte";

  const view = $derived(app.libView);
  const hasScs = $derived(Object.keys(app.scs).length > 0);
  const setView = (v: "grid" | "list") => {
    app.libView = v;
    localStorage.setItem("pm.libView", v);
  };
  let sort = $state<"name" | "played">(localStorage.getItem("pm.libSort") === "played" ? "played" : "name");
  $effect(() => localStorage.setItem("pm.libSort", sort));
  let show = $state<"all" | "steam" | "pm">("all");
  let search = $state("");
  let importing = $state(app.libDialog === "import");
  let adding = $state(app.libDialog === "add");
  $effect(() => {
    if (app.libDialog === "import") importing = true;
    else if (app.libDialog === "add") adding = true;
  });
  let addMenu = $state(false);
  let broken = $state(new Set<string>());

  const libById = $derived(new Map((app.lib?.games ?? []).map((g) => [g.id, g])));
  const entry = (g: Game): LibGame | undefined => (g.src === "pm" ? libById.get(g.id) : undefined);
  const games = $derived(app.games.filter((g) => g.src === "steam" || g.src === "pm"));
  const shown = $derived(
    games
      .filter((g) => (show === "all" || g.src === show) && (!search.trim() || g.name.toLowerCase().includes(search.trim().toLowerCase())))
      .sort((a, b) => (sort === "played" ? (entry(b)?.last_played ?? 0) - (entry(a)?.last_played ?? 0) : 0) || a.name.localeCompare(b.name)),
  );
  const waiting = $derived((app.lib?.candidates ?? []).filter((c) => !c.imported));
  /** Installed launchers games can be imported from. */
  const importers = $derived(["heroic", "lutris", "faugus"].filter((l) => app.has(l)).map((l) => LAUNCHER_NAMES[l]));
  const firstRun = $derived(!!app.lib && !app.lib.prefs.setup_done && waiting.length > 0);
  // Steam only, nothing of its own yet: say what Add a game is for, until dismissed.
  let hintGone = $state(localStorage.getItem("pm.addHint") === "off");
  const showHint = $derived(!!app.lib && !app.loading && !hintGone && !importers.length && !games.some((g) => g.src === "pm"));
  function dismissHint() {
    hintGone = true;
    localStorage.setItem("pm.addHint", "off");
  }
  const opened = $derived(app.libOpen ? games.find((g) => key(g) === app.libOpen) : undefined);

  function playtime(s: number): string {
    if (!s) return "";
    const h = Math.floor(s / 3600);
    const m = Math.round((s % 3600) / 60);
    return h ? `${h} h ${m} min` : `${m} min`;
  }
  function ago(t: number): string {
    if (!t) return "Never";
    const d = Math.floor((Date.now() / 1000 - t) / 86400);
    return d <= 0 ? "Today" : d === 1 ? "Yesterday" : d < 30 ? `${d} days ago` : new Date(t * 1000).toLocaleDateString();
  }
  const art = (g: Game) => g.cover || g.icon;
  const isRunning = (g: Game) => g.src === "pm" && app.running.has(g.id);
  const playLabel = (g: Game) => (isRunning(g) ? "Stop" : app.creating.has(g.id) ? "Setting up…" : "Play");
  function playOrStop(g: Game) {
    if (isRunning(g)) void app.stop(g);
    else void app.play(g);
  }
  const intro = $derived(app.has("steam") ? "Steam games launch through Steam. All other games run here, each with its own prefix." : "Games run here, each with its own prefix.");
</script>

<div class="page">
  <div class="phead">
    <div><h1 class="title">Games</h1><div class="small muted">{intro}</div></div>
    <span class="grow"></span>
    {#if importers.length && !firstRun}<button class="btn" onclick={() => (importing = true)} title={`Bring games over from ${importers.join(", ")}`}>Import games{#if waiting.length} <span class="pill info">{waiting.length}</span>{/if}</button>{/if}
    <div class="addwrap">
      <button class="btn primary" aria-haspopup="menu" aria-expanded={addMenu} onclick={() => (addMenu = !addMenu)}>Add a game ▾</button>
      {#if addMenu}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="menuscrim" onclick={() => (addMenu = false)}></div>
        <div class="menu card" role="menu">
          <button role="menuitem" onclick={() => { adding = true; addMenu = false; }}><strong>The game is already installed</strong><span class="small muted">Select its executable</span></button>
          <button role="menuitem" onclick={() => { addMenu = false; void app.runInstaller(); }}><strong>Run an installer</strong><span class="small muted">Run a setup.exe or .msi, then add the game</span></button>
        </div>
      {/if}
    </div>
  </div>

  <PendingWraps card />

  {#if firstRun}
    <ImportGames firstRun />
  {:else if showHint}
    <section class="card hint">
      <div class="col" style="gap:4px; flex:1; min-width:0">
        <strong>Games from outside Steam play here too</strong>
        <span class="small muted">Add GOG, itch.io, disc-based or any other Windows games with Add a game. Each game receives its own prefix and runs on the installed Proton builds, with the same switches and options as Steam games.</span>
      </div>
      <div class="row hint-btns">
        <button class="btn sm primary" onclick={() => (adding = true)}>Add a game</button>
        <button class="btn sm" onclick={() => app.runInstaller()}>Run an installer</button>
        <button class="btn sm ghost" onclick={dismissHint} aria-label="Dismiss">✕</button>
      </div>
    </section>
  {/if}

  <section class="card">
    <div class="toolbar">
      <div class="seg" role="group" aria-label="Show">
        <button class:on={show === "all"} onclick={() => (show = "all")}>All <span>{games.length}</span></button>
        {#if app.has("steam")}<button class:on={show === "steam"} onclick={() => (show = "steam")}>Steam <span>{games.filter((g) => g.src === "steam").length}</span></button>{/if}
        <button class:on={show === "pm"} onclick={() => (show = "pm")}>Proton Manager <span>{games.filter((g) => g.src === "pm").length}</span></button>
      </div>
      <span class="grow"></span>
      <label class="search"><input type="search" placeholder="Search games" bind:value={search} aria-label="Search games" /></label>
      <select class="field sm" bind:value={sort} aria-label="Sort by">
        <option value="name">Name</option>
        <option value="played">Last played</option>
      </select>
      <div class="seg" role="group" aria-label="View">
        <button class:on={view === "grid"} onclick={() => setView("grid")} title="Grid">Grid</button>
        <button class:on={view === "list"} onclick={() => setView("list")} title="List">List</button>
      </div>
    </div>

    {#if !shown.length}
      <div class="empty muted">{app.loading ? "Loading games…" : games.length ? "No games match." : "No games added. Use Add a game to add one."}</div>
    {:else if view === "grid"}
      <div class="grid">
        {#each shown as g (key(g))}
          {@const e = entry(g)}
          <div class="tile" class:sel={app.libOpen === key(g)}>
            <button class="cover" onclick={() => (app.libOpen = key(g))} aria-label={`${g.name}: settings`}>
              {#if art(g) && !broken.has(art(g))}
                <img src={convertFileSrc(art(g))} alt="" loading="lazy" onerror={() => (broken = new Set([...broken, art(g)]))} />
              {:else}<span class="letter" aria-hidden="true">{g.name.slice(0, 1)}</span>{/if}
              {#if isRunning(g)}<span class="badge run">Running</span>{/if}
              <span class="badge src" class:steam={g.src === "steam"}>{g.src === "steam" ? "Steam" : "Proton Manager"}</span>
              <ProtonDb rating={app.ratings[key(g)]} overlay />
              <Scs status={app.scs[key(g)]} overlay />
            </button>
            <div class="tname" title={g.name}>{g.name}</div>
            <div class="tmeta small muted">{e?.playtime ? playtime(e.playtime) : g.tool_label || "—"}</div>
            <button class="btn sm play" class:primary={!isRunning(g)} class:stop={isRunning(g)} disabled={app.creating.has(g.id)} onclick={() => playOrStop(g)}>{playLabel(g)}</button>
          </div>
        {/each}
      </div>
    {:else}
      <table class="t lt">
        <thead><tr>
          <th scope="col">Game</th>
          <th scope="col">Runs through</th>
          <th scope="col">Proton</th>
          <th scope="col">ProtonDB</th>
          {#if hasScs}<th scope="col">SCSKiller</th>{/if}
          <th scope="col">Played</th>
          <th scope="col">Last played</th>
          <th scope="col"><span class="sr">Actions</span></th>
        </tr></thead>
        <tbody>
          {#each shown as g (key(g))}
            {@const e = entry(g)}
            <tr class:sel={app.libOpen === key(g)}>
              <th scope="row">
                <span class="lrow">
                  {#if (g.icon || g.cover) && !broken.has(g.icon || g.cover)}<img class="licon" src={convertFileSrc(g.icon || g.cover)} alt="" loading="lazy" onerror={() => (broken = new Set([...broken, g.icon || g.cover]))} />{:else}<span class="licon none" aria-hidden="true">{g.name.slice(0, 1)}</span>{/if}
                  <span class="lname">{g.name}</span>
                  {#if isRunning(g)}<span class="pill info"><span class="dot"></span>Running</span>{/if}
                </span>
              </th>
              <td><span class="srcchip" class:steam={g.src === "steam"}>{g.src === "steam" ? "Steam" : "Proton Manager"}</span></td>
              <td class="muted">{g.tool_label || "—"}</td>
              <td>{#if app.ratings[key(g)]}<ProtonDb rating={app.ratings[key(g)]} />{:else}<span class="muted">—</span>{/if}</td>
              {#if hasScs}<td>{#if app.scs[key(g)]}<Scs status={app.scs[key(g)]} />{:else}<span class="muted">—</span>{/if}</td>{/if}
              <td class="muted">{g.src === "steam" ? "In Steam" : playtime(e?.playtime ?? 0) || "—"}</td>
              <td class="muted">{g.src === "steam" ? "—" : ago(e?.last_played ?? 0)}</td>
              <td class="acts">
                <button class="btn sm" onclick={() => (app.libOpen = key(g))}>Settings</button>
                <button class="btn sm" class:primary={!isRunning(g)} class:stop={isRunning(g)} disabled={app.creating.has(g.id)} onclick={() => playOrStop(g)}>{playLabel(g)}</button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </section>
</div>

{#if opened}
  <GamePanel game={opened} lib={entry(opened)} onclose={() => (app.libOpen = null)} />
{/if}

{#if importing}
  <ImportGames onclose={() => (importing = false)} />
{/if}

{#if adding}
  <AddGame onclose={() => (adding = false)} />
{/if}

<style>
  .page { max-width: none; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 18px; }
  .phead { display: flex; align-items: flex-end; gap: 12px; flex-wrap: wrap; }
  .title { font-family: var(--display); font-size: 22px; font-weight: 600; }
  .toolbar { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; padding: 12px 16px; border-bottom: 1px solid var(--line-soft); }
  .search { display: flex; align-items: center; height: var(--field-h); width: 220px; max-width: 100%; padding: 0 10px; border-radius: var(--r-field); border: 1px solid var(--field); }
  .search input { border: 0; outline: 0; flex: 1; min-width: 0; background: transparent; font: inherit; }
  .empty { padding: 48px; text-align: center; }
  .hint { display: flex; align-items: center; gap: 16px; padding: 14px 18px; border-left: 3px solid var(--accent, #3b5bdb); }
  .hint-btns { display: flex; gap: 6px; flex: none; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(168px, 1fr)); gap: 18px; padding: 18px; }
  .tile { display: flex; flex-direction: column; gap: 6px; min-width: 0; }
  .cover { position: relative; aspect-ratio: 2 / 3; border: 0; padding: 0; border-radius: 10px; overflow: hidden; background: var(--cover); cursor: pointer; box-shadow: var(--elev-1); transition: transform 0.12s, box-shadow 0.12s; }
  .cover:hover { transform: translateY(-2px); box-shadow: var(--elev-1h); }
  .tile.sel .cover { outline: 3px solid var(--accent); outline-offset: 2px; }
  .cover img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .letter { display: grid; place-items: center; height: 100%; font-size: 48px; font-weight: 600; color: var(--letter); }
  .badge { position: absolute; font-size: 10.5px; font-weight: 600; padding: 2px 7px; border-radius: 6px; }
  .badge.src { left: 8px; bottom: 8px; background: rgba(29, 107, 72, 0.9); color: #fff; }
  .badge.src.steam { background: rgba(23, 26, 33, 0.82); }
  .badge.run { left: 8px; top: 8px; background: var(--accent); color: var(--on-accent); }
  .btn.stop { background: var(--panel); border-color: var(--stop-line); color: var(--stop-ink); }
  .addwrap { position: relative; }
  .menuscrim { position: fixed; inset: 0; z-index: 30; }
  .menu { position: absolute; right: 0; top: calc(100% + 6px); z-index: 31; display: flex; flex-direction: column; padding: 6px; min-width: 250px; box-shadow: var(--elev-2); }
  .menu button { display: flex; flex-direction: column; align-items: flex-start; gap: 2px; text-align: left; border: 0; background: transparent; padding: 8px 10px; border-radius: 8px; cursor: pointer; font: inherit; }
  .menu button:hover { background: var(--sel); }
  .tname { font-weight: 600; font-size: 13.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tmeta { margin-top: -4px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .play { width: 100%; }
  .lt th, .lt td { white-space: nowrap; }
  .lt tr.sel th, .lt tr.sel td { background: var(--sel); }
  .lrow { display: flex; align-items: center; gap: 10px; }
  .licon { width: 28px; height: 28px; border-radius: 6px; object-fit: cover; flex: none; }
  .licon.none { display: inline-grid; place-items: center; background: var(--line-soft); color: var(--muted); font-weight: 600; }
  .lname { font-weight: 500; }
  .acts { text-align: right; display: flex; gap: 6px; justify-content: flex-end; }
  .srcchip { font-size: 11px; padding: 1px 7px; border-radius: 5px; background: var(--pm-soft); color: var(--pm-ink); }
  .srcchip.steam { background: var(--chip); color: var(--muted); }
</style>
