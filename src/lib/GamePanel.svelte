<script lang="ts">
  // One game's settings, opened from the library: Proton, launch options, switches, and for
  // Proton Manager's own games their program, prefix and cover.
  import { untrack } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import { open as openFile } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import ProtonDb from "./ProtonDb.svelte";
  import Scs from "./Scs.svelte";
  import PendingWraps from "./PendingWraps.svelte";
  import { api, bytes, key, type LaunchSeen, type GameSnapshot, type Backup, type ShaderCache, type CoverOption, type SteamApp, type Game, type LibGame, type Target } from "./api";
  import { app, offValue, ALL_GAMES_NOTE, WRAP_NAMES, type AskOption, type Wrap } from "./state.svelte";

  let { game: g, lib, onclose }: { game: Game; lib: LibGame | undefined; onclose: () => void } = $props();

  const t = $derived<Target>({ src: g.src, id: g.id });
  const scs = $derived(app.scs[key(g)]);
  const pm = $derived(g.src === "pm");
  /** Its launch settings as Game settings counts them (variables with a switch of their own left out). */
  const items = $derived(app.launchSettings(g));
  const ALL_NOTE = ALL_GAMES_NOTE;

  /** What reached the game the last time it started from here (read from its own program). */
  let seen = $state<LaunchSeen | null>(null);
  $effect(() => {
    const k = key(g);
    let gone = false;
    const load = () => api.launchSeen(k).then((s) => { if (!gone) seen = s; }, () => {});
    load();
    const un = api.onLaunchSeen((which) => { if (which === k) load(); });
    return () => { gone = true; un.then((f) => f()); };
  });
  /** "a,b=n,b;c=d" as dll → mode. */
  const overrides = (v: string) => {
    const m = new Map<string, string>();
    for (const part of v.split(";")) {
      const [dlls, mode = ""] = part.split("=");
      for (const d of dlls.split(",")) if (d.trim()) m.set(d.trim().toLowerCase(), mode.trim());
    }
    return m;
  };
  /** Whether an option reached the game. Proton adds its own DLL overrides to the game's, so for
   * WINEDLLOVERRIDES each one set has to be there, not the whole value. */
  const reached = (k: string, want: string, got: string | undefined) => {
    if (got === undefined) return false;
    if (got === want) return true;
    if (k !== "WINEDLLOVERRIDES") return false;
    const had = overrides(got);
    return [...overrides(want)].every(([d, mode]) => had.get(d) === mode);
  };
  const seenRows = $derived(
    seen
      ? Object.entries(seen.expected).map(([k, want]) => {
          const got = seen!.got[k] as string | undefined;
          return { k, want, got, ok: reached(k, want, got) };
        })
      : [],
  );
  /** The options now aren't the ones that launch was checked against. */
  const seenStale = $derived.by(() => {
    if (!seen) return false;
    const now = new Map<string, string>(items.filter((i) => i.kind === "own" || i.kind === "all").map((i) => [i.key, i.text.slice(i.key.length + 1)]));
    const was = Object.entries(seen.expected).filter(([k]) => k !== "MANGOHUD" && k !== "PROTON_USE_OPTISCALER" && k !== "PROTON_MLFG_UPGRADE");
    return was.length !== now.size || was.some(([k, v]) => now.get(k) !== v);
  });
  function ago(t: number) {
    const s = Math.max(0, Date.now() / 1000 - t);
    if (s < 90) return "just now";
    if (s < 5400) return `${Math.round(s / 60)} min ago`;
    if (s < 129600) return `${Math.round(s / 3600)} h ago`;
    return new Date(t * 1000).toLocaleDateString();
  }
  /** Variables that make Proton set the prefix up with other settings than its defaults (games::changes_setup). */
  const SETUP_VARS = ["PROTON_USE_WINED3D", "PROTON_USE_WINED3D11", "PROTON_DISABLE_NVAPI", "PROTON_FORCE_NVAPI", "PROTON_DXVK_D3D8", "PROTON_DLL_COPY", "PROTON_ADD_CONFIG", "STEAM_COMPAT_CONFIG"];
  const setupVar = $derived(
    pm ? g.env.find(([k, v]) => (SETUP_VARS.includes(k) && v !== "" && v !== "0") || (k === "WINEDLLOVERRIDES" && v.replace(/ /g, "").includes("dxgi=b")))?.[0] : undefined,
  );

  // Proton: every build for our games; builds Steam has a copy of for Steam's
  const groups = $derived(app.groups.filter((gr) => pm || app.copyFor(gr, "steam")));
  const current = $derived(app.groups.find((gr) => gr.copies.some((c) => c.dir === g.proton_dir))?.name ?? "");

  let name = $state("");
  let exe = $state("");
  let args = $state("");
  let newKey = $state("");
  let newVal = $state("1");
  let finding = $state(false);
  $effect(() => {
    name = lib?.name ?? g.name;
    exe = lib?.exe ?? "";
    args = lib?.args ?? "";
  });
  const launchChanged = $derived(!!lib && (name !== lib.name || exe !== lib.exe || args !== lib.args));

  async function setProton(groupName: string) {
    const gr = app.groups.find((x) => x.name === groupName);
    if (!gr) return;
    try {
      if (pm) {
        const dir = app.dirForLibrary(gr);
        if (!dir) return;
        await api.setProton([t], dir);
      } else {
        const c = await app.ensureCopy(gr, "steam");
        if (!c || !(await app.readyToWrite([t]))) return;
        await api.setProton([t], c.dir);
        await app.reopenLaunchers();
      }
      app.note(`${g.name} now runs on ${gr.label}`, "ok");
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  async function changeVars(set: [string, string][], remove: string[]) {
    try {
      if (!pm && !(await app.readyToWrite([t]))) return;
      await api.applyLaunch([t], { set, remove, mangohud: null, gamemode: null });
      if (!pm) await app.reopenLaunchers();
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  function addVar() {
    const k = newKey.trim();
    if (!k) return;
    void changeVars([[k, newVal]], []);
    newKey = "";
    newVal = "1";
  }

  async function saveLaunch() {
    if (!lib) return;
    try {
      await api.editLibraryGame(lib.id, { name: name !== lib.name ? name : undefined, exe: exe !== lib.exe ? exe : undefined, args: args !== lib.args ? args : undefined });
      app.note(`Saved ${name}`, "ok");
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  // Box art to pick from, once asked for; pictures that fail to load are left out.
  let covers = $state<CoverOption[] | null>(null);
  let broken = $state(new Set<string>());
  let saving = $state("");
  $effect(() => {
    void lib?.id;
    covers = null;
    broken = new Set();
  });
  const imgSrc = (s: string) => (s.startsWith("https://") ? s : convertFileSrc(s));

  async function findCovers() {
    if (!lib) return;
    finding = true;
    try {
      covers = await api.coverOptions(lib.id);
      if (!covers.length) app.note(`No cover art was found for ${g.name}. You can choose an image of your own.`);
    } catch (e) {
      app.fail(e);
    } finally {
      finding = false;
    }
  }

  async function useCover(src: string) {
    if (!lib) return;
    saving = src;
    try {
      await api.setCover(lib.id, src);
      app.note(`New cover art for ${g.name}`, "ok");
      await app.refresh();
    } catch (e) {
      app.fail(e);
    } finally {
      saving = "";
    }
  }

  async function pickCover() {
    const file = await openFile({ title: `Cover art for ${g.name}`, filters: [{ name: "Images", extensions: ["png", "jpg", "jpeg", "webp"] }] });
    if (typeof file === "string") await useCover(file);
  }

  // Its match in the Steam store: what its ProtonDB rating and cover art come from.
  let searching = $state(false);
  let term = $state("");
  let found = $state<SteamApp[] | null>(null);
  let looking = $state(false);
  const matched = $derived(!!lib?.steam_appid && lib.steam_appid !== "-");
  $effect(() => {
    void lib?.id;
    searching = false;
    found = null;
  });

  async function searchSteam() {
    if (!term.trim()) return;
    looking = true;
    try {
      found = await api.steamSearch(term.trim());
    } catch (e) {
      app.fail(e);
    } finally {
      looking = false;
    }
  }

  async function setMatch(appid: string, steamName: string) {
    if (!lib) return;
    try {
      await api.setSteamMatch(lib.id, appid, steamName);
      searching = false;
      found = null;
      app.note(appid ? `${g.name} matched to ${steamName} on Steam` : `${g.name} marked as not on Steam`, "ok");
      await app.loadLibrary();
    } catch (e) {
      app.fail(e);
    }
  }

  async function useSteamName() {
    if (!lib?.steam_name) return;
    try {
      await api.editLibraryGame(lib.id, { name: lib.steam_name });
      app.note(`Renamed to ${lib.steam_name}`, "ok");
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  async function browseExe() {
    const at = exe.includes("/") ? exe.slice(0, exe.lastIndexOf("/")) : lib?.dir || undefined;
    const file = await openFile({ title: `Program for ${g.name}`, defaultPath: at, filters: [{ name: "Windows programs", extensions: ["exe", "bat"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof file === "string") exe = file;
  }

  async function createPrefix() {
    if (!lib) return;
    app.creating = new Set([...app.creating, lib.id]);
    await api.createGamePrefix(lib.id).catch((e) => app.fail(e));
  }

  async function remove() {
    if (!lib) return;
    const { id } = lib;
    const gname = g.name;
    const info = await api.removalInfo(id).catch(() => null);
    const options: AskOption[] = [];
    if (info?.prefix_exists) {
      const users = info.prefix_users;
      options.push({
        id: "prefix",
        label: info.game_inside ? "Also delete its prefix, including the game installed in it" : "Also delete its prefix",
        hint: users.length ? `Not available: ${users.join(", ")} also ${users.length === 1 ? "uses" : "use"} it.` : lib.prefix,
        checked: false,
        disabled: users.length > 0,
      });
    }
    if (info?.backups) {
      options.push({
        id: "backups",
        label: `Also delete its ${info.backups === 1 ? "backup" : `${info.backups} backups`} (${bytes(info.backups_size)})`,
        hint: "If kept, they are offered again when the game is added back.",
        checked: false,
      });
    }
    const keeps = info?.game_inside ? "Its prefix, including the game installed in it, is kept unless selected below." : `Its files in ${lib.dir || "its folder"} are not changed.`;
    const r = await app.choose(`Remove ${gname} from the library?`, `${keeps} You can add or import it again later.`, "Remove", options);
    if (!r) return;
    try {
      const problems = await api.removeLibraryGame(id, !!r.prefix, !!r.backups);
      const also = [r.prefix && "its prefix", r.backups && "its backups"].filter(Boolean).join(" and ");
      app.note(`Removed ${gname} from the library${also ? `, and deleted ${also}` : ""}`, "ok");
      for (const p of problems) app.note(p, "bad");
      if (problems.length) app.flash(`Removed ${gname}, with a problem: ${problems[0]}`, "bad");
      onclose();
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  function wrapRow(w: Wrap) {
    if (!app.toolOk(w)) return false;
    if (w === "optiscaler") return app.optiscalerWorks(g) || g.optiscaler;
    if (w === "mlfg") return !!app.mlfgGpu && (app.buildReads(g, "PROTON_MLFG_UPGRADE") || g.mlfg);
    return true;
  }
  const WRAP_HELP: Record<Wrap, string> = {
    mangohud: "Performance overlay, configured in Goverlay",
    gamemode: "Feral GameMode: higher CPU performance and priority while playing",
    optiscaler: "Replaces the game's upscaler with another one",
    mlfg: "Uses AMD's ML frame generation instead of FSR frame generation",
  };
  const playtime = (s: number) => (s >= 3600 ? `${Math.floor(s / 3600)} h ${Math.round((s % 3600) / 60)} min` : `${Math.round(s / 60)} min`);
  const running = $derived(pm && app.running.has(g.id));

  const mb = (n: number) => (n >= 1 << 30 ? `${(n / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(n / (1 << 20)))} MB`);

  // Shader caches (each driver's Mesa set, Proton's, the game's own), to remove one by one.
  let caches = $state<ShaderCache[] | null>(null);
  let removingCache = $state("");
  const cacheKey = $derived(key(g));
  $effect(() => {
    // only when another game is opened: refreshes hand the panel a new game object every few seconds
    const k = cacheKey;
    const [src, id] = untrack(() => [g.src, g.id]);
    caches = null;
    api.shaderCaches({ src, id }).then((c) => { if (cacheKey === k) caches = c; }).catch(() => { if (cacheKey === k) caches = []; });
  });
  const inGame = $derived((caches ?? []).filter((c) => c.kind === "game"));
  const olderSets = $derived((caches ?? []).filter((c) => c.kind === "driver" && !c.current));
  const day = (s: number) => new Date(s * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });

  async function removeCaches(list: ShaderCache[], title: string) {
    const size = list.reduce((n, c) => n + c.size, 0);
    const why = list.every((c) => c.kind === "driver" && !c.current)
      ? "They were compiled for an older graphics driver, which no longer uses them."
      : list.some((c) => c.kind === "game")
        ? "The game compiles its shaders again the next time it starts, on its shader compiling screen if it has one. After a graphics driver update this fills the new driver's cache before you play, instead of stuttering while playing."
        : list.some((c) => c.kind === "driver")
          ? "The game compiles them again while it runs, so it may stutter at first. SCSKiller can compile them again."
          : "Proton makes it again when the game runs.";
    if (!(await app.confirm(title, `This frees ${mb(size)}. ${why}`, "Remove"))) return;
    const k = cacheKey;
    removingCache = list[0].paths[0];
    try {
      await api.removeShaderCache({ src: g.src, id: g.id }, list.flatMap((c) => c.paths));
      app.note(`Removed ${mb(size)} of ${g.name}'s shader caches`, "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      removingCache = "";
      if (cacheKey === k) caches = await api.shaderCaches({ src: g.src, id: g.id }).catch(() => []);
    }
  }

  // Prefix backups, listed when a game of Proton Manager's is opened.
  let backups = $state<Backup[] | null>(null);
  const busyHere = $derived(!!app.prefixJob && app.prefixJob.id === lib?.id);
  $effect(() => {
    const id = pm ? lib?.id : undefined;
    void app.backupsChanged;
    backups = null;
    if (id) api.prefixBackups(id).then((b) => { if (lib?.id === id) backups = b; }).catch(() => { if (lib?.id === id) backups = []; });
  });
  const when = (b: Backup) => new Date(b.made * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

  async function backup() {
    if (!lib) return;
    const { id } = lib;
    const gname = g.name;
    app.prefixJob = { id, file: "" };
    app.note(`Backing up ${gname}'s prefix…`);
    try {
      const b = await api.backupPrefix(id);
      app.note(`Backed up ${gname}'s prefix (${mb(b.size)})`, "ok");
      if (lib?.id === id) backups = [b, ...(backups ?? [])];
      app.backupsChanged++;
    } catch (e) {
      app.fail(e);
    } finally {
      app.prefixJob = null;
    }
  }

  /** What a backup's kept settings would change, in words. */
  function snapshotDiff(s: GameSnapshot): string[] {
    if (!lib) return [];
    const envText = (e: [string, string][]) => JSON.stringify([...e].sort());
    const out: string[] = [];
    if (envText(s.env) !== envText(lib.env)) out.push("launch options");
    if (s.mangohud !== lib.mangohud && app.has("mangohud")) out.push("MangoHud");
    if (s.gamemode !== lib.gamemode && app.has("gamemode")) out.push("GameMode");
    if (s.args !== lib.args) out.push("arguments");
    if (s.proton && s.proton !== lib.proton) out.push("Proton");
    if (!!s.cover !== !!lib.cover) out.push("cover");
    return out;
  }

  async function restore(b: Backup, label = when(b)) {
    if (!lib) return;
    const { id } = lib;
    const gname = g.name;
    const none = g.state === "no-prefix" || g.state === "not-custom";
    const title = `Restore ${gname}'s prefix from ${label}?`;
    const body = none ? `Its prefix is made from the backup, with the saves and settings it had then. The backup itself is kept.` : `The prefix is replaced with the backup. Saves, settings and anything installed since the backup was made are reverted. The backup itself is kept.`;
    let withSettings = false;
    const s = b.settings;
    if (s) {
      const diff = snapshotDiff(s);
      const pick = await app.choose(title, body, "Restore", [
        { id: "settings", label: "Also put back its settings from then", hint: diff.length ? `Changed since the backup: ${diff.join(", ")}.` : "The same as now: launch options, switches, arguments, Proton and cover.", checked: diff.length > 0 },
      ]);
      if (!pick) return;
      withSettings = pick.settings;
    } else if (!(await app.confirm(title, body + (b.made ? " This backup is from before Proton Manager kept a game's settings with it, so only the prefix comes back." : ""), "Restore"))) return;
    app.prefixJob = { id, file: b.file };
    try {
      await api.restorePrefix(id, b.file, withSettings);
      app.note(`Restored ${gname}'s prefix${withSettings ? " and settings" : ""} from ${label}`, "ok");
      await app.refresh();
    } catch (e) {
      app.fail(e);
    } finally {
      app.prefixJob = null;
    }
  }

  async function deleteBackup(b: Backup) {
    if (!lib) return;
    const { id } = lib;
    const ok = await app.confirm(`Delete the backup from ${when(b)}?`, `This frees ${mb(b.size)}. ${g.name}'s prefix is not affected.`, "Delete");
    if (!ok) return;
    try {
      await api.deleteBackup(id, b.file);
      if (lib?.id === id) backups = (backups ?? []).filter((x) => x.file !== b.file);
      app.backupsChanged++;
    } catch (e) {
      app.fail(e);
    }
  }

  /** Restore from a backup file kept anywhere (another drive, say). */
  async function restoreFromFile() {
    const file = await openFile({ title: `A backup of ${g.name}'s prefix`, filters: [{ name: "Prefix backups", extensions: ["zst", "gz", "tgz", "xz", "tar"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof file !== "string") return;
    const name = file.split("/").pop() ?? file;
    const settings = (await api.backupSnapshot(file).catch(() => null)) ?? undefined;
    await restore({ file, size: 0, made: 0, scheduled: false, settings }, name);
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={onclose}></div>
<aside class="panel" aria-label={`${g.name} settings`}>
  <header>
    {#if g.cover || g.icon}<img class="thumb" src={convertFileSrc(g.cover || g.icon)} alt="" />{/if}
    <div class="col" style="gap:2px; min-width:0; flex:1">
      <h2>{g.name}</h2>
      <span class="small muted">{pm ? "Runs in Proton Manager" : "Runs through Steam"}{lib?.playtime ? ` · ${playtime(lib.playtime)} played` : ""}</span>
      {#if app.ratings[key(g)]?.tier}<span class="pdbrow"><ProtonDb rating={app.ratings[key(g)]} /></span>{/if}
    </div>
    <button class="btn sm ghost" aria-label="Close" onclick={onclose}>✕</button>
  </header>

  <div class="body">
    {#if running}
      <button class="btn wide stop" onclick={() => app.stop(g)}>Stop</button>
    {:else}
      <button class="btn primary wide" disabled={app.creating.has(g.id) || busyHere} onclick={() => app.play(g)}>{app.creating.has(g.id) ? "Setting up its prefix…" : busyHere ? (app.prefixJob?.file ? "Restoring its prefix…" : "Backing up its prefix…") : "Play"}</button>
    {/if}
    <div class="scsrow">
      <Scs status={scs} full />
      {#if scs?.state === "ready" && app.scsOn && app.scsWin?.connected}
        <button class="btn sm" title="Send this game to SCSKiller's compile queue" onclick={() => app.compile(g)}>Compile</button>
      {/if}
    </div>

    <section>
      <h3>Proton</h3>
      <select class="field" value={current} onchange={(e) => setProton(e.currentTarget.value)} aria-label="Proton build">
        {#if !current}<option value="">{g.tool_label || "Not set"}</option>{/if}
        {#each groups as gr (gr.name)}<option value={gr.name}>{gr.label}</option>{/each}
      </select>
      {#if !pm}<p class="small muted">Steam is closed while this is changed, then restarted.</p>{/if}
    </section>

    <section>
      <h3>Switches</h3>
      {#each ["mangohud", "gamemode", "optiscaler", "mlfg"] as const as w (w)}
        {#if wrapRow(w)}
          {@const waiting = app.pendingWraps[key(g)]?.[w] !== undefined}
          <label class="sw">
            <span class="col" style="gap:1px"><span>{WRAP_NAMES[w]}{#if waiting}<span class="pill warn wait">not saved yet</span>{/if}</span><span class="small muted">{WRAP_HELP[w]}</span></span>
            <input type="checkbox" class="switch" class:waiting checked={app.wrapOn(g, w)} disabled={app.busy}
              title={waiting ? `Waiting for ${g.src === "heroic" ? "Heroic" : "Steam"} to close` : undefined} onchange={() => app.toggleWrap(g, w)} />
          </label>
        {/if}
      {/each}
      {#if app.pendingWraps[key(g)]}<PendingWraps card />{/if}
    </section>

    {#if pm && lib}
      <section>
        <h3>Launch</h3>
        <label class="fl"><span class="small muted">Name</span><input class="field" bind:value={name} /></label>
        <div class="fl">
          <label class="small muted" for="pm-exe">Program</label>
          <div class="row"><input id="pm-exe" class="field mono grow" bind:value={exe} /><button class="btn sm" onclick={browseExe}>Browse…</button></div>
        </div>
        <label class="fl"><span class="small muted">Arguments</span><input class="field mono" bind:value={args} placeholder="For example: -dx12 -skipintro" /></label>
        {#if launchChanged}<div class="row"><button class="btn sm primary" onclick={saveLaunch}>Save</button><button class="btn sm" onclick={() => { name = lib.name; exe = lib.exe; args = lib.args; }}>Undo</button></div>{/if}
              </section>
      <section>
        <h3>On Steam</h3>
        {#if matched}
          <p class="small">Matched to <strong>{lib.steam_name || g.name}</strong> <span class="muted">(Steam app {lib.steam_appid})</span>. Its ProtonDB rating and cover art come from this.</p>
        {:else}
          <p class="small muted">{lib.steam_appid === "-" ? "Set as not on Steam, so it has no ProtonDB rating." : "Not matched to a Steam game yet."}</p>
        {/if}
        <div class="row wrap">
          {#if matched && lib.steam_name && lib.steam_name !== lib.name}<button class="btn sm" onclick={useSteamName}>Rename to “{lib.steam_name}”</button>{/if}
          <button class="btn sm" onclick={() => { searching = !searching; term = lib.steam_name || lib.name; found = null; }}>{matched ? "Change" : "Find on Steam"}</button>
          {#if matched}<button class="btn sm ghost" onclick={() => api.openSteamStore(lib.steam_appid).catch((e) => app.fail(e))}>Store page</button>{/if}
          {#if lib.steam_appid !== "-"}<button class="btn sm ghost" onclick={() => setMatch("", "")}>Not on Steam</button>{/if}
        </div>
        {#if searching}
          <div class="row"><input class="field grow" bind:value={term} onkeydown={(e) => e.key === "Enter" && searchSteam()} aria-label="Search the Steam store" /><button class="btn sm primary" disabled={looking || !term.trim()} onclick={searchSteam}>{looking ? "Searching…" : "Search"}</button></div>
          {#if found}
            {#if found.length}
              <ul class="hits">
                {#each found as f (f.id)}
                  <li><button class="hit" class:on={f.id === lib.steam_appid} onclick={() => setMatch(f.id, f.name)}><span>{f.name}</span><span class="small muted mono">{f.id}</span></button></li>
                {/each}
              </ul>
            {:else}<p class="small muted">No Steam game matches that name.</p>{/if}
          {/if}
        {/if}
      </section>
    {/if}

    <section>
      <h3>Launch options</h3>
      {#each items as it (it.kind + it.text)}
        {@const gv = app.ov?.settings.global_options[it.key]?.value ?? "1"}
        <div class="var" class:ovr={it.kind === "override"} title={it.kind === "all" ? ALL_NOTE : undefined}>
          <span class="mono">{it.text}{#if it.kind === "all"}<span class="star"> *</span>{/if}
            {#if it.kind === "override"}<span class="small ovnote"> set for this game only · {it.key}={gv} for all games</span>{/if}</span>
          {#if it.kind === "own"}<button class="btn sm ghost" aria-label={`Remove ${it.key}`} onclick={() => changeVars([], [it.key])}>✕</button>
          {:else if it.kind === "all"}<button class="btn sm ghost" aria-label={`Turn ${it.key} off for this game`} title={`Turn it off for this game only (${it.key}=${offValue(gv) || '""'}). Other games keep it.`} onclick={() => changeVars([[it.key, offValue(gv)]], [])}>✕</button>
          {:else if it.kind === "override"}<button class="btn sm ghost" aria-label={`Use the All games setting for ${it.key}`} title={`Use the All games setting again (${it.key}=${gv})`} onclick={() => { const c = app.followAll(g, it.key); changeVars(c.set, c.remove); }}>↺</button>
          {:else}<span class="small muted">{it.kind === "wrap" ? "wrapper" : "in Steam's launch options"}</span>{/if}
        </div>
      {:else}
        <p class="small muted">None. The build's defaults still apply.</p>
      {/each}
      {#if items.some((i) => i.kind === "all")}<p class="small muted">* {ALL_NOTE}</p>{/if}
      {#if setupVar}
        <p class="small warnt">{setupVar} makes Proton set the prefix up differently each time the game starts. Proton Manager sets it back after the game closes, so shader compilers like SCSKiller can use it, but each start takes a little longer.</p>
      {/if}
      <div class="add">
        <input class="field mono" placeholder="VARIABLE" bind:value={newKey} onkeydown={(e) => e.key === "Enter" && addVar()} aria-label="Variable name" />
        <input class="field mono val" bind:value={newVal} aria-label="Value" />
        <button class="btn sm" onclick={addVar} disabled={!newKey.trim()}>Add</button>
      </div>
      <div class="seen">
        <h4>Checked at last launch</h4>
        {#if !seen}
          <p class="small muted">Start it with Play here{pm ? "" : " (not from Steam)"} and Proton Manager reads, from the game's own program, which options it really got, including the ones Proton adds itself.</p>
        {:else}
          <p class="small muted">Read from <span class="mono">{seen.process}</span> when it last started here, {ago(seen.at)}:</p>
          {#each seenRows as r (r.k)}
            <div class="seenrow">
              {#if r.ok}<span class="okt" aria-label="reached the game">✓</span>
              {:else}<span class="badt" aria-label="not applied to the game">✗</span>{/if}
              <span class="mono">{r.k}={r.want}</span>
              {#if r.got === undefined}<span class="small badt">not set in the game</span>
              {:else if r.ok && r.got !== r.want}<span class="small muted" title={r.got}>with Proton's own overrides added</span>
              {:else if r.got !== r.want}<span class="small badt">the game had {r.got}</span>{/if}
            </div>
          {:else}
            <p class="small muted">There were no launch options to check.</p>
          {/each}
          {#if seen.radv}<div class="seenrow"><span class="okt">✓</span><span>Proton switched to its own RADV driver <span class="mono">{seen.radv}</span></span></div>
          {:else if seen.got.PROTON_RADV === "1"}<div class="seenrow"><span class="badt">✗</span><span class="small">PROTON_RADV was applied, but Proton did not switch to its RADV driver. The Proton log gives the reason.</span></div>{/if}
          {#if seen.gamemode !== null && app.has("gamemode")}<div class="seenrow">{#if seen.gamemode}<span class="okt">✓</span><span>GameMode on for the game</span>{:else}<span class="badt">✗</span><span class="small">GameMode was enabled, but gamemoded did not register the game. Check that gamemoded is installed and running.</span>{/if}</div>{/if}
          {#if seenStale}<p class="small warnt">The options have changed since then. Launch the game again to check them.</p>{/if}
        {/if}
      </div>
    </section>

{#snippet shaderSection()}
      {#if caches?.length}
        <section>
          <h3>Shader cache</h3>
          <div class="row wrap">
            <span class="small muted">{mb(caches.reduce((n, c) => n + c.size, 0))} in all</span>
            {#if olderSets.length}<button class="btn sm ghost" disabled={!!removingCache || running} onclick={() => removeCaches(olderSets, `Remove the shaders of older graphics drivers?`)}>Remove older drivers' shaders</button>{/if}
          </div>
          <ul class="backups">
            {#each caches.filter((c) => c.kind !== "game") as c (c.paths[0])}
              <li>
                <span class="col" style="gap:1px; min-width:0">
                  <span class="cname">{c.label}{#if c.kind === "driver"}<span class="sched" class:old={!c.current}>{c.current ? "Current driver" : "Older driver"}</span>{:else if c.kind === "game"}<span class="sched" title="The game's own cache: removing it makes the game compile its shaders again at its next start, on its compile screen if it has one">In-game cache</span>{/if}</span>
                  <span class="small muted cname" title={c.paths.join("\n")}>{c.place} · {mb(c.size)} · last written {day(c.used)}</span>
                </span>
                <span class="grow"></span>
                <button class="btn sm ghost" disabled={!!removingCache || running} title={running ? "Close the game first" : ""} aria-label={`Remove ${c.label}`} onclick={() => removeCaches([c], `Remove ${c.kind === "driver" ? `the ${c.label} shaders` : c.label}?`)}>{removingCache === c.paths[0] ? "…" : "✕"}</button>
              </li>
            {/each}
            {#if inGame.length}
              <li class="ingame">
                <span class="col" style="gap:1px; min-width:0">
                  <span class="cname">In-game caches<span class="sched" title="The game's own caches: removing them makes the game compile its shaders again at its next start, on its compile screen if it has one">{inGame.length}</span></span>
                  <span class="small muted">{mb(inGame.reduce((n, c) => n + c.size, 0))} · last written {day(Math.max(...inGame.map((c) => c.used)))}</span>
                </span>
                <span class="grow"></span>
                <button class="btn sm ghost" disabled={!!removingCache || running} title={running ? "Close the game first" : ""} aria-label="Remove all in-game caches" onclick={() => removeCaches(inGame, `Remove ${inGame.length === 1 ? "the in-game cache" : `all ${inGame.length} in-game caches`}?`)}>{removingCache === inGame[0].paths[0] ? "…" : "✕"}</button>
                <ul class="sub">
                  {#each inGame as c (c.paths[0])}
                    <li title={c.paths[0]}><span class="cname">{c.label}</span><span class="small muted cname">{c.place} · {mb(c.size)} · {day(c.used)}</span></li>
                  {/each}
                </ul>
              </li>
            {/if}
          </ul>
        </section>
      {/if}
    {/snippet}
    {#if !pm}{@render shaderSection()}{/if}
    {#if pm && lib}
      <section>
        <h3>Prefix</h3>
        <p class="mono small path">{lib.prefix}</p>
        {#snippet backupList(l: Backup[])}
          <ul class="backups">
            {#each l as b (b.file)}
              <li>
                <span class="col" style="gap:1px; min-width:0"><span>{when(b)}{#if b.scheduled}<span class="sched" title="Created by the schedule or by Back up all. Only the most recent ones are kept.">Scheduled</span>{/if}</span><span class="small muted">{mb(b.size)}</span></span>
                <span class="grow"></span>
                <button class="btn sm" disabled={!!app.prefixJob || !!app.backupProgress || running || app.creating.has(lib.id)} onclick={() => restore(b)}>{busyHere && app.prefixJob?.file === b.file ? "Restoring…" : "Restore"}</button>
                <button class="btn sm ghost" disabled={!!app.prefixJob} aria-label={`Delete the backup from ${when(b)}`} onclick={() => deleteBackup(b)}>✕</button>
              </li>
            {/each}
          </ul>
        {/snippet}
        {#if g.state === "no-prefix" || g.state === "not-custom"}
          <div class="row wrap">
            <button class="btn sm" disabled={app.creating.has(lib.id) || !!app.prefixJob} onclick={createPrefix}>{app.creating.has(lib.id) ? "Creating…" : "Create it now"}</button>
            <button class="btn sm ghost" disabled={app.creating.has(lib.id) || !!app.prefixJob || !!app.backupProgress} onclick={restoreFromFile}>{busyHere && app.prefixJob?.file ? "Restoring…" : "Restore from a file…"}</button>
          </div>
          {#if backups?.length}
            <p class="small muted">Or make it from one of its backups:</p>
            {@render backupList(backups)}
          {/if}
        {:else}
          <div class="row wrap">
            <button class="btn sm" disabled={!!app.prefixJob || !!app.backupProgress || running} onclick={backup} title={running ? "Close the game first" : ""}>{busyHere && !app.prefixJob?.file ? "Backing up…" : "Back up prefix"}</button>
            <button class="btn sm ghost" disabled={!!app.prefixJob || !!app.backupProgress || running} onclick={restoreFromFile}>Restore from a file…</button>
            {#if backups?.length}<button class="btn sm ghost" onclick={() => backups?.[0] && revealItemInDir(backups[0].file).catch((e) => app.fail(e))}>Show backups</button>{/if}
          </div>
          {#if backups?.length}
            {@render backupList(backups)}
          {:else}
            <p class="small muted">A backup is the whole prefix in one file. Restore one if a new Proton build or a mod breaks the game. Kept in {app.lib?.prefix_root ?? "~/Games/Prefixes"}/.backups. To back up every game on a schedule, see Settings.</p>
          {/if}
        {/if}
      </section>
      {@render shaderSection()}
      <section>
        <h3>Cover art</h3>
        <div class="row">
          <button class="btn sm" disabled={finding} onclick={findCovers}>{finding ? "Searching…" : covers ? "Search again" : "Find cover art"}</button>
          <button class="btn sm" onclick={pickCover}>Choose an image…</button>
        </div>
        {#if covers}
          {@const shown = covers.filter((c) => !broken.has(c.src))}
          {#if shown.length}
            <div class="covers">
              {#each shown as c (c.src)}
                <button class="cov" disabled={!!saving} onclick={() => useCover(c.src)} title={c.label}>
                  <img src={imgSrc(c.preview || c.src)} alt="" loading="lazy" onerror={() => (broken = new Set([...broken, c.src]))} />
                  <span class="small">{saving === c.src ? "Saving…" : c.label}</span>
                </button>
              {/each}
            </div>
          {/if}
          {#if !app.lib?.steamgriddb_key}<p class="small muted">Add a SteamGridDB key in Settings for more choices.</p>{/if}
        {:else}
          <p class="small muted">Searches SteamGridDB and the Steam store for box art by the game's name{app.has("heroic") ? ", and includes any that Heroic already has" : ""}.</p>
        {/if}
      </section>
      <section>
        <button class="btn sm ghost warnbtn" onclick={remove}>Remove from library</button>
      </section>
    {/if}
  </div>
</aside>

<style>
  .scsrow { display: flex; align-items: center; gap: 10px; }
  .scsrow :global(p) { flex: 1; margin: 0; }
  .scrim { position: fixed; inset: 0; background: var(--scrim-soft); z-index: 40; }
  .panel { position: fixed; top: 0; right: 0; bottom: 0; width: min(440px, 92vw); background: var(--panel); border-left: 1px solid var(--line); box-shadow: var(--elev-side); z-index: 41; display: flex; flex-direction: column; }
  header { display: flex; align-items: center; gap: 12px; padding: 16px 18px; border-bottom: 1px solid var(--line-soft); }
  h2 { margin: 0; font-size: 17px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .thumb { width: 44px; height: 66px; object-fit: cover; border-radius: 6px; flex: none; }
  .body { flex: 1; min-height: 0; overflow-y: auto; padding: 16px 18px 24px; display: flex; flex-direction: column; gap: 18px; }
  .body > * { flex-shrink: 0; }
  section { display: flex; flex-direction: column; gap: 8px; }
  h3 { margin: 0; font-size: 12px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--muted); }
  .wide { width: 100%; height: 40px; font-size: 15px; }
  .sw { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 6px 0; cursor: pointer; }
  .fl { display: flex; flex-direction: column; gap: 3px; }
  .row { display: flex; gap: 8px; }
  .grow { flex: 1; min-width: 0; }
  .wrap { flex-wrap: wrap; }
  .hits { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .hit { width: 100%; display: flex; justify-content: space-between; gap: 8px; text-align: left; padding: 7px 10px; border-radius: 7px; border: 1px solid var(--line); background: var(--panel); cursor: pointer; color: inherit; font: inherit; }
  .hit:hover, .hit.on { border-color: var(--accent, #3b5bdb); background: var(--sel); }
  .pdbrow { display: block; margin-top: 4px; }
  .covers { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 10px; align-items: start; }
  .cov { min-width: 0; display: flex; flex-direction: column; gap: 4px; padding: 0; border: 0; background: none; cursor: pointer; text-align: left; color: inherit; }
  .cov img { width: 100%; aspect-ratio: 2 / 3; object-fit: cover; border-radius: 6px; border: 2px solid transparent; background: var(--cover); }
  .cov:hover img, .cov:focus-visible img { border-color: var(--accent, #3b5bdb); }
  .cov span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--muted); }
  .cov:disabled { cursor: wait; opacity: 0.7; }
  .star { color: var(--accent); font-weight: 700; }
  .wait { margin-left: 6px; font-size: 11px; }
  .seen { margin-top: 12px; }
  .seen h4 { margin: 0 0 4px; font-size: 13px; }
  .seenrow { display: flex; align-items: baseline; gap: 6px; font-size: 12.5px; padding: 2px 0; overflow-wrap: anywhere; }
  .okt { color: var(--ok); font-weight: 700; }
  .badt { color: var(--bad); }
  .ovr { background: var(--warn-soft); }
  .ovnote { color: var(--warn); font-family: inherit; }
  .var { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 4px 8px; background: var(--tint); border-radius: 7px; font-size: 12.5px; overflow-wrap: anywhere; }
  .add { display: flex; gap: 6px; }
  .add .field { flex: 1; min-width: 0; height: 30px; font-size: 12.5px; }
  .add .val { flex: 0 0 70px; }
  .path { margin: 0; overflow-wrap: anywhere; color: var(--muted); }
  .mono { font-family: var(--mono, monospace); }
  .btn.stop { background: var(--panel); border-color: var(--stop-line); color: var(--stop-ink); }
  .backups { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .sched { margin-left: 8px; font-size: 10.5px; font-weight: 600; padding: 1px 6px; border-radius: 5px; background: var(--info-soft); color: var(--accent-ink); }
  .backups li { display: flex; align-items: center; gap: 6px; padding: 6px 10px; border: 1px solid var(--line); border-radius: 8px; background: var(--panel); }
  .warnt { color: var(--warn); }
  .sched.old { background: var(--tint); color: var(--warn); }
  .cname { overflow-wrap: anywhere; }
  .backups li.ingame { flex-wrap: wrap; }
  .sub { list-style: none; margin: 2px 0 0; padding: 6px 0 0; width: 100%; border-top: 1px solid var(--line); display: flex; flex-direction: column; gap: 6px; }
  .backups .sub li { display: flex; flex-direction: column; gap: 1px; padding: 0; border: 0; background: none; font-size: 12.5px; }
</style>
