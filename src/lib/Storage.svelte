<script lang="ts">
  // Settings: where the disk space goes. Measured on request (every folder is walked), grouped by
  // kind, biggest first. What's left behind by Steam games you've uninstalled and the installers'
  // prefix can be removed here; unused Proton builds go through the usual uninstall.
  import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, bytes, type StorageItem } from "./api";
  import { app } from "./state.svelte";

  let items = $state<StorageItem[] | null>(null);
  let measuring = $state(false);
  let removing = $state<Set<string>>(new Set());
  let open = $state<Set<string>>(new Set());

  const GROUPS: { kind: StorageItem["kind"]; title: string; help: string }[] = [
    { kind: "leftover", title: "Left over from uninstalled Steam games", help: "Prefixes and shader caches that Steam keeps after a game is uninstalled. Removing a prefix also removes any saves stored in it." },
    { kind: "prefix", title: "Proton Manager's games", help: "Each game's prefix." },
    { kind: "steam", title: "Steam games", help: "Each installed game's prefix and shader cache (managed by Steam)." },
    { kind: "shortcut", title: "Non-Steam games in Steam", help: "Prefixes of games added to Steam as shortcuts." },
    { kind: "build", title: "Proton builds", help: "Every copy of every build. Builds not used by any game can be uninstalled. Builds installed as system packages are removed with the package manager." },
    { kind: "installers", title: "Installers", help: "The prefix that installers run in. Games installed with them are stored elsewhere, so it is safe to remove when no installer is running." },
    { kind: "backups", title: "Backups", help: "Prefix backups (managed under Backups above)." },
  ];
  const SHOWN = 6;

  const groups = $derived(
    GROUPS.map((g) => {
      const list = (items ?? []).filter((i) => i.kind === g.kind);
      return { ...g, list, total: list.reduce((n, i) => n + i.bytes, 0) };
    }).filter((g) => g.list.length),
  );
  const total = $derived((items ?? []).reduce((n, i) => n + i.bytes, 0));

  async function measure() {
    measuring = true;
    try {
      items = await api.storageScan();
    } catch (e) {
      app.fail(e);
    } finally {
      measuring = false;
    }
  }

  $effect(() => {
    if (app.measureNow) {
      app.measureNow = false;
      void measure();
    }
  });

  async function remove(list: StorageItem[]) {
    const size = bytes(list.reduce((n, i) => n + i.bytes, 0));
    const what = list.length === 1 ? list[0].name : `${list.length} leftovers`;
    const body =
      list[0].kind === "installers"
        ? `This frees ${size}. The prefix is recreated the next time an installer runs.`
        : `This frees ${size}. A prefix may contain saves for games that store them there. If ${list.length === 1 ? "this game" : "any of these games"} may be reinstalled, back up the prefix first. Steam creates a new prefix when a game is reinstalled.`;
    if (!(await app.confirm(`Remove ${what}?`, body, "Remove"))) return;
    for (const it of list) {
      removing = new Set([...removing, it.name]);
      try {
        for (const p of it.paths) await api.storageRemove(p);
        items = (items ?? []).filter((x) => x !== it);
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

  function uninstall(it: StorageItem) {
    const b = app.builds.find((b) => b.dir === it.paths[0]);
    if (b) app.removing = [b];
  }
</script>

<section class="card" aria-labelledby="disk-h">
  <header class="sec-head">
    <div class="col" style="gap:4px">
      <h2 id="disk-h">Disk space</h2>
      <p class="small muted">Space used by game prefixes, shader caches, Proton builds and backups{items ? `: ${bytes(total)} in total` : ""}.</p>
    </div>
    <button class="btn" disabled={measuring} onclick={measure}>{measuring ? "Measuring…" : items ? "Measure again" : "Measure"}</button>
  </header>
  {#if items}
    {#each groups as g (g.kind)}
      <div class="grp">
        <div class="ghead">
          <div class="txt"><span class="lbl">{g.title} <span class="muted">· {bytes(g.total)}</span></span><span class="small muted">{g.help}</span></div>
          {#if g.kind === "leftover" && g.list.filter((i) => i.removable).length > 1}
            <button class="btn sm" disabled={removing.size > 0} onclick={() => remove(g.list.filter((i) => i.removable))}>Remove all</button>
          {/if}
        </div>
        <ul>
          {#each open.has(g.kind) ? g.list : g.list.slice(0, SHOWN) as it (it.paths[0])}
            <li>
              <span class="name" title={it.paths.join("\n")}>{it.name}{#if it.kind === "build"}<span class="small muted">{" · "}{it.used_by ? `${it.used_by} game${it.used_by === 1 ? "" : "s"}` : "unused"}</span>{/if}</span>
              <span class="size mono">{bytes(it.bytes)}</span>
              <span class="acts">
                {#if it.kind === "leftover" && /^Steam app \d+$/.test(it.name)}<button class="btn sm ghost" title="Open the Steam store page to identify this game" onclick={() => openUrl(`https://store.steampowered.com/app/${it.name.slice(10)}`).catch((e) => app.fail(e))}>Store page</button>{/if}
                <button class="btn sm ghost" title="Show in the file manager" onclick={() => revealItemInDir(it.paths[0]).catch((e) => app.fail(e))}>Show</button>
                {#if it.removable}<button class="btn sm" disabled={removing.has(it.name)} onclick={() => remove([it])}>{removing.has(it.name) ? "Removing…" : "Remove"}</button>{/if}
                {#if it.kind === "build" && !it.used_by && app.builds.some((b) => b.dir === it.paths[0] && b.location !== "system")}<button class="btn sm" disabled={app.busy} onclick={() => uninstall(it)}>Uninstall</button>{/if}
              </span>
            </li>
          {/each}
        </ul>
        {#if g.list.length > SHOWN}
          <button class="link more" onclick={() => (open = open.has(g.kind) ? new Set([...open].filter((k) => k !== g.kind)) : new Set([...open, g.kind]))}>{open.has(g.kind) ? "Show fewer" : `Show all ${g.list.length}`}</button>
        {/if}
      </div>
    {/each}
  {:else}
    <p class="small muted pad">Measuring reads every folder and may take a moment.</p>
  {/if}
</section>

<style>
  .sec-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 16px 20px; border-bottom: 1px solid var(--line-soft); }
  .pad { padding: 14px 20px; margin: 0; }
  .grp { padding: 12px 20px; border-bottom: 1px solid var(--line-soft); }
  .grp:last-child { border-bottom: 0; }
  .ghead { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; margin-bottom: 6px; }
  .txt { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .lbl { font-weight: 500; }
  ul { list-style: none; margin: 0; padding: 0; }
  li { display: flex; align-items: center; gap: 12px; padding: 4px 0; }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .size { flex: none; width: 80px; text-align: right; }
  .acts { flex: none; display: flex; gap: 6px; }
  .more { margin-top: 4px; }
</style>
