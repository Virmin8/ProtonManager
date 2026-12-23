<script lang="ts">
  // Settings: where the disk space goes. One row per game (its files, prefix, shader caches and backups
  // together), then Proton builds and the rest. Measured when Settings opens (every folder is walked,
  // so the result is kept for a few minutes). Games left behind by Steam and the installers' prefix
  // can be removed here; unused builds go through the usual uninstall; shader caches through the
  // game's Shader cache section.
  import { untrack } from "svelte";
  import { api, launcherName, type StorageItem } from "./api";
  import { bytes } from "./format";
  import { app } from "./state.svelte";

  let measuring = $state(false);
  let removing = $state<Set<string>>(new Set());
  type Col = "name" | "launcher" | "install" | "prefix" | "shaders" | "backups" | "bytes";
  let sortBy = $state<Col>((localStorage.getItem("pm.diskSort") as Col) || "bytes");
  let desc = $state(localStorage.getItem("pm.diskDesc") !== "0");
  $effect(() => {
    localStorage.setItem("pm.diskSort", sortBy);
    localStorage.setItem("pm.diskDesc", desc ? "1" : "0");
  });

  const items = $derived(app.storage);
  const games = $derived.by(() => {
    const list = (items ?? []).filter((i) => i.kind === "game" || i.kind === "leftover");
    const dir = desc ? -1 : 1;
    return list.sort((a, b) => {
      const x = sortBy === "name" ? a.name.localeCompare(b.name) : sortBy === "launcher" ? a.launcher.localeCompare(b.launcher) : a[sortBy] - b[sortBy];
      return x * dir || b.bytes - a.bytes;
    });
  });
  const leftovers = $derived(games.filter((i) => i.removable));
  const others = $derived(
    (items ?? [])
      .filter((i) => i.kind !== "game" && i.kind !== "leftover")
      .sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind) || b.bytes - a.bytes),
  );
  const ORDER: StorageItem["kind"][] = ["build", "installers", "steamtools", "backups", "shared"];
  const sum = (l: StorageItem[], k: "install" | "prefix" | "shaders" | "backups" | "bytes") => l.reduce((n, i) => n + i[k], 0);
  const total = $derived(sum(items ?? [], "bytes"));

  async function measure() {
    if (measuring) return;
    measuring = true;
    try {
      app.storage = await api.storageScan();
      app.storageAt = Date.now();
    } catch (e) {
      app.fail(e);
    } finally {
      measuring = false;
    }
  }

  // measured when Settings opens, unless it was a few minutes ago
  $effect(() => {
    untrack(() => {
      if (!app.storage || Date.now() - app.storageAt > 5 * 60_000) void measure();
    });
  });

  function sort(c: Col) {
    if (sortBy === c) desc = !desc;
    else {
      sortBy = c;
      desc = c !== "name" && c !== "launcher";
    }
  }

  const size = (n: number) => (n ? bytes(n) : "—");

  function otherDetail(it: StorageItem): string {
    switch (it.kind) {
      case "build":
        return it.used_by ? `Proton build · ${it.used_by} game${it.used_by === 1 ? "" : "s"}` : "Proton build · unused";
      case "installers":
        return "Used to run installers. Safe to remove";
      case "backups":
        return "Backups of games no longer in the library";
      case "shared":
        return "Shared by the desktop and other programs";
      case "steamtools":
        return "Used by Steam at startup. Recreated if removed";
      default:
        return "";
    }
  }

  async function remove(list: StorageItem[]) {
    const size = bytes(list.reduce((n, i) => n + i.bytes, 0));
    const what = list.length === 1 ? list[0].name : `${list.length} uninstalled games' folders`;
    const body =
      list[0].kind === "installers"
        ? `Frees ${size}. It is recreated when an installer next runs.`
        : `Frees ${size}. Saves stored in ${list.length === 1 ? "this prefix" : "these prefixes"} are lost.`;
    if (!(await app.confirm(`Remove ${what}?`, body, "Remove"))) return;
    for (const it of list) {
      removing = new Set([...removing, it.name]);
      try {
        for (const p of it.paths) await api.storageRemove(p);
        app.storage = (app.storage ?? []).filter((x) => x !== it);
        app.note(`Removed ${it.name} (${bytes(it.bytes)})`, "ok");
      } catch (e) {
        app.fail(e);
      } finally {
        const s = new Set(removing);
        s.delete(it.name);
        removing = s;
      }
    }
  }

  type Column = "prefix" | "shaders" | "backups";
  let clearing = $state<Column | null>(null);
  /** What the last Clear all did, shown under the heading. */
  let cleared = $state<{ text: string; skipped: string[] } | null>(null);
  const CLEAR: Record<Column, { title: string; body: (n: number, size: string) => string; ok: string }> = {
    prefix: {
      title: "Remove every game's prefix?",
      body: (n, size) =>
        `Removes the prefixes of ${n} games (${size}). Saves and settings stored in them are lost unless synced to the cloud.\n\nNew prefixes are created automatically. Running games and games installed inside their prefix are skipped.`,
      ok: "Remove all prefixes",
    },
    shaders: {
      title: "Remove every game's shader cache?",
      body: (n, size) =>
        `Removes the shader caches of ${n} games (${size}). Games recompile their shaders on next launch. Running games are skipped.`,
      ok: "Remove all shader caches",
    },
    backups: {
      title: "Delete every backup?",
      body: (n, size) => `Deletes all backups of ${n} games (${size}). This cannot be undone.`,
      ok: "Delete all backups",
    },
  };

  async function clearAll(c: Column) {
    const list = games.filter((i) => i.kind === "game" && i[c] > 0);
    const size = bytes(sum(list, c));
    const d = CLEAR[c];
    if (!(await app.confirm(d.title, d.body(list.length, size), d.ok))) return;
    clearing = c;
    try {
      const r = await api.storageClear(c);
      const text = `${d.ok}: freed ${bytes(r.freed)} from ${r.games} game${r.games === 1 ? "" : "s"}`;
      cleared = { text, skipped: r.skipped };
      app.note(text + (r.skipped.length ? `. Skipped: ${r.skipped.join("; ")}` : ""), "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      clearing = null;
      await measure();
    }
  }

  function uninstall(it: StorageItem) {
    const b = app.builds.find((b) => b.dir === it.paths[0]);
    if (b) app.removing = [b];
  }
</script>

{#snippet head(c: Col, label: string, cls = "", tip = "")}
  <th scope="col" class={cls} title={tip} aria-sort={sortBy === c ? (desc ? "descending" : "ascending") : "none"}>
    <button class="sort" onclick={() => sort(c)}>{label}{#if sortBy === c}<span class="arr">{desc ? "▾" : "▴"}</span>{/if}</button>
  </th>
{/snippet}

{#snippet actions(it: StorageItem)}
  <td class="acts">
    {#if it.kind === "leftover" && /^Steam app \d+$/.test(it.name)}<button class="btn sm ghost" title="Open the Steam store page to identify this game" onclick={() => app.openLink(`https://store.steampowered.com/app/${it.name.slice(10)}`)}>Store page</button>{/if}
    <button class="btn sm ghost" title="Show in the file manager" onclick={() => app.showInFolder(it.paths[0])}>Show</button>
    {#if it.removable}<button class="btn sm" disabled={removing.has(it.name)} onclick={() => remove([it])}>{removing.has(it.name) ? "Removing…" : "Remove"}</button>{/if}
    {#if it.kind === "build" && !it.used_by && app.builds.some((b) => b.dir === it.paths[0] && b.location !== "system")}<button class="btn sm" disabled={app.busy} onclick={() => uninstall(it)}>Uninstall</button>{/if}
  </td>
{/snippet}

<section class="card" aria-labelledby="disk-h">
  <header class="sec-head">
    <div class="col" style="gap:4px">
      <h2 id="disk-h">Disk space</h2>
      <p class="small muted">
        {items ? `${bytes(total)} used by games and Proton builds.` : "Space used by games and Proton builds."}
        {#if measuring}<span class="meas">{items ? "Measuring again…" : "Measuring…"}</span>{/if}
      </p>
      {#if cleared}
        <p class="small cleared">
          {cleared.text}.{#if cleared.skipped.length}<span class="muted"> Skipped: {cleared.skipped.join("; ")}.</span>{/if}
          <button class="btn sm ghost" onclick={() => (cleared = null)}>Dismiss</button>
        </p>
      {/if}
    </div>
    <div class="row" style="flex-wrap:nowrap">
      {#if leftovers.length > 1}<button class="btn sm" disabled={removing.size > 0} onclick={() => remove(leftovers)} title="Prefixes and shader caches left behind by uninstalled Steam games">Remove uninstalled ({bytes(sum(leftovers, "bytes"))})</button>{/if}
      <button class="btn sm ghost" disabled={measuring} onclick={measure} title="Measure all folders again">Measure again</button>
    </div>
  </header>
  {#if items}
    <div class="scroll-x">
      <table class="t dt">
        <thead>
          <tr>
            {@render head("name", "Game", "namecol")}
            {@render head("launcher", "Launcher")}
            {@render head("install", "Game files", "r", "The game's installation folder")}
            {@render head("prefix", "Prefix", "r")}
            {@render head("shaders", "Shader cache", "r", "Compiled shaders and in-game caches")}
            {@render head("backups", "Backups", "r")}
            {@render head("bytes", "Total", "r", "Overlapping folders are counted once")}
            <th scope="col"><span class="sr">Actions</span></th>
          </tr>
          <tr class="clear">
            <td colspan="3" class="small muted">Clear for all games</td>
            {#each ["prefix", "shaders", "backups"] as const as c (c)}
              <td class="r"><button class="btn sm ghost warnbtn" disabled={clearing !== null || measuring || !games.some((i) => i.kind === "game" && i[c] > 0)} onclick={() => clearAll(c)}>{clearing === c ? "Clearing…" : "Clear all"}</button></td>
            {/each}
            <td colspan="2"></td>
          </tr>
        </thead>
        <tbody>
          {#each games as it (it.kind + it.paths[0] + it.name)}
            <tr>
              <th scope="row" class="name" title={it.paths.join("\n")}>
                {it.name}{#if it.kind === "leftover"}<span class="pill warn sm">Uninstalled</span>{/if}
              </th>
              <td>{#if it.launcher}<span class="src" class:heroic={it.launcher === "heroic"} class:pm={it.launcher === "pm"} title={launcherName(it.launcher)}>{it.launcher === "pm" ? "PM" : launcherName(it.launcher)}</span>{/if}</td>
              <td class="r mono">{size(it.install)}</td>
              <td class="r mono" title={it.shared_with ? `Shared with ${it.shared_with}` : ""}>{it.shared_with ? "shared" : size(it.prefix)}</td>
              <td class="r mono">{size(it.shaders)}{#if it.old_shaders}<div class="sub" title="Compiled for an older graphics driver">{bytes(it.old_shaders)} older driver</div>{/if}</td>
              <td class="r mono">{size(it.backups)}</td>
              <td class="r mono"><strong>{bytes(it.bytes)}</strong></td>
              {@render actions(it)}
            </tr>
          {/each}
        </tbody>
        <tfoot>
          <tr>
            <th scope="row" colspan="2">{games.length} games</th>
            <td class="r mono">{bytes(sum(games, "install"))}</td>
            <td class="r mono">{bytes(sum(games, "prefix"))}</td>
            <td class="r mono">{bytes(sum(games, "shaders"))}</td>
            <td class="r mono">{bytes(sum(games, "backups"))}</td>
            <td class="r mono"><strong>{bytes(sum(games, "bytes"))}</strong></td>
            <td></td>
          </tr>
        </tfoot>
      </table>
    </div>
    {#if others.length}
      <div class="scroll-x">
        <table class="t dt other">
          <thead>
            <tr>
              <th scope="col" class="namecol">Proton builds and other data</th>
              <th scope="col">Details</th>
              <th scope="col" class="r">Size</th>
              <th scope="col"><span class="sr">Actions</span></th>
            </tr>
          </thead>
          <tbody>
            {#each others as it (it.kind + it.paths[0])}
              <tr>
                <th scope="row" class="name" title={it.paths.join("\n")}>{it.name}</th>
                <td class="small muted">{otherDetail(it)}</td>
                <td class="r mono">{bytes(it.bytes)}</td>
                {@render actions(it)}
              </tr>
            {/each}
          </tbody>
          <tfoot>
            <tr>
              <th scope="row" colspan="2">Proton builds: {bytes(sum(others.filter((i) => i.kind === "build"), "bytes"))}</th>
              <td class="r mono"><strong>{bytes(sum(others, "bytes"))}</strong></td>
              <td></td>
            </tr>
          </tfoot>
        </table>
      </div>
    {/if}
  {:else}
    <p class="small muted pad">Measuring…</p>
  {/if}
</section>

<style>
  .sec-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 16px 20px; border-bottom: 1px solid var(--line-soft); }
  .pad { padding: 14px 20px; margin: 0; }
  .cleared { margin: 0; color: var(--ok); }
  .cleared .muted { color: var(--muted); }
  .meas { margin-left: 6px; color: var(--accent); }
  .dt th, .dt td { white-space: nowrap; }
  .dt .namecol { width: 100%; }
  .dt .name { max-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .dt .name .pill { margin-left: 8px; vertical-align: middle; }
  .dt .r { text-align: right; }
  .dt .acts { text-align: right; }
  .dt .acts :global(.btn + .btn) { margin-left: 6px; }
  .dt .sub { font-size: 11px; color: var(--muted); line-height: 1.2; }
  .dt tfoot th, .dt tfoot td { height: 40px; background: var(--tint); font-weight: 500; border-bottom: 0; }
  .other { border-top: 1px solid var(--line-soft); }
  .sort { background: none; border: 0; padding: 0; font: inherit; color: inherit; cursor: pointer; }
  .sort:hover { color: var(--text); }
  .r .sort { text-align: right; }
  .arr { margin-left: 4px; }
  .dt thead tr.clear td { height: 40px; background: var(--panel); position: static; border-bottom: 1px solid var(--line-soft); }
  .src { font-size: 11px; padding: 1px 6px; border-radius: 5px; background: var(--chip); color: var(--muted); }
  .src.heroic { background: var(--heroic-soft); color: var(--heroic-ink); }
  .src.pm { background: var(--pm-soft); color: var(--pm-ink); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip: rect(0 0 0 0); }
</style>
