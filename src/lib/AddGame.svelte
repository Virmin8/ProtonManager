<script lang="ts">
  // Add a game you have by hand: pick its program, and it gets a prefix of its own (a new one, one
  // you have, or one made from a backup: one left by a game of this name removed earlier, or a
  // backup file of yours). Installers are run from the Add a game menu, without this dialog.
  import { open as openFile } from "@tauri-apps/plugin-dialog";
  import { api, bytes, type Backup, type GameSnapshot } from "./api";
  import { app } from "./state.svelte";

  let { onclose }: { onclose: () => void } = $props();

  let name = $state("");
  let exe = $state("");
  let args = $state("");
  // the prefix: a new one, one you have, one of the game's backups, or a backup file of yours
  let pfx = $state<"new" | "own" | "restore" | "file">("new");
  let pfxChosen = false;
  let prefix = $state("");
  let backups = $state<Backup[]>([]);
  let restore = $state("");
  let backupFile = $state("");
  let working = $state(false);
  /** Bring back the settings and cover kept with the backup too. */
  let withSettings = $state(true);
  /** What the chosen backup file keeps beside it (looked up as it's picked). */
  let fileSnap = $state<GameSnapshot | null>(null);
  $effect(() => {
    const f = pfx === "file" ? backupFile.trim() : "";
    fileSnap = null;
    if (!f) return;
    let live = true;
    api.backupSnapshot(f).then((s) => { if (live) fileSnap = s; }, () => {});
    return () => { live = false; };
  });
  const snap = $derived(pfx === "restore" ? (backups.find((b) => b.file === restore)?.settings ?? null) : pfx === "file" ? fileSnap : null);
  const defaultGroup = app.groups.find((g) => g.copies.some((c) => c.dir === app.lib?.default_proton))?.name ?? app.groups[0]?.name ?? "";
  let group = $state(defaultGroup);

  const root = $derived(app.lib?.prefix_root ?? "~/Games/Prefixes");
  const restoreFrom = $derived(pfx === "restore" ? restore : pfx === "file" ? backupFile.trim() : "");
  const ready = $derived(!!name.trim() && !!exe && !!group && (pfx !== "own" || !!prefix.trim()) && (pfx !== "file" || !!backupFile.trim()) && (pfx !== "restore" || !!restore));
  /** "Hades's" or "its": whose backup it is, when that's a different name from the one typed. */
  const of = (b: Backup) => (b.game && b.game.toLowerCase() !== name.trim().toLowerCase() ? `${b.game}'s` : "its");
  const when = (b: Backup) => new Date(b.made * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

  // Backups of a game removed earlier that this one matches (its program, folder, Steam game or
  // name), looked up as you pick the program and type the name.
  $effect(() => {
    const n = name.trim();
    const x = exe.trim();
    if (!n && !x) {
      backups = [];
      return;
    }
    let live = true;
    const t = setTimeout(async () => {
      const found = await api.backupsForNew(n, x).catch(() => [] as Backup[]);
      if (!live) return;
      backups = found;
      if (!found.some((b) => b.file === restore)) restore = found[0]?.file ?? "";
      // one is there: restoring it is what you most likely want, unless you've picked already
      if (found.length && !pfxChosen) pfx = "restore";
      if (!found.length && pfx === "restore") pfx = "new";
    }, 500);
    return () => {
      live = false;
      clearTimeout(t);
    };
  });

  function choosePfx(p: typeof pfx) {
    pfx = p;
    pfxChosen = true;
  }

  /** A game's name from its program's folder, past folders like bin, x64 or Binaries/Win64. */
  function folderName(file: string): string {
    const GENERIC = /^(bin(64|32)?|binaries|win(64|32)|x64|x86(_64)?|game|shipping|retail|release|exe|program|drive_c|program files( \(x86\))?|games)$/i;
    const parts = file.split("/").slice(0, -1).reverse();
    return parts.find((p) => p && !GENERIC.test(p)) ?? (file.split("/").pop() ?? "").replace(/\.(exe|bat)$/i, "");
  }

  async function browse() {
    const file = await openFile({ title: "The game's executable", filters: [{ name: "Windows programs", extensions: ["exe", "bat"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof file !== "string") return;
    exe = file;
    if (!name.trim()) name = folderName(file);
  }

  async function browsePrefix() {
    const dir = await openFile({ title: "An existing prefix", directory: true });
    if (typeof dir === "string") prefix = dir;
  }

  async function browseBackup() {
    const file = await openFile({ title: "A backup of the game's prefix", filters: [{ name: "Prefix backups", extensions: ["zst", "gz", "tgz", "xz", "tar"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof file !== "string") return;
    backupFile = file;
    choosePfx("file");
  }

  async function add() {
    const gr = app.groups.find((g) => g.name === group);
    const proton = gr ? app.dirForLibrary(gr) : undefined;
    const gname = name.trim();
    working = true;
    try {
      const id = await api.addGame({ name: gname, exe, args, proton: proton ?? "", prefix: pfx === "own" ? prefix.trim() : "", restore: restoreFrom, restore_settings: !!snap && withSettings });
      if (pfx === "new") app.creating = new Set([...app.creating, id]);
      app.note(restoreFrom ? `Added ${gname}, with its prefix${snap && withSettings ? ", settings and cover" : ""} from the backup` : `Added ${gname}`, "ok");
      app.flash(`Added ${gname}`);
      await app.refresh();
      app.libOpen = `pm:${id}`;
      onclose();
    } catch (e) {
      app.fail(e);
    } finally {
      working = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={working ? undefined : onclose}></div>
<div class="card dlg" role="dialog" aria-label="Add a game">
  <div class="intro">
    <strong>Add a game</strong>
    <span class="small muted">An installed game. It runs here with its own prefix, like imported games.</span>
  </div>

  <label class="f"><span class="small muted">Executable</span>
    <span class="row">
      <input class="field mono grow" bind:value={exe} placeholder="/path/to/Game.exe" />
      <button class="btn" onclick={browse}>Browse…</button>
    </span>
  </label>

  <label class="f"><span class="small muted">Name</span><input class="field" bind:value={name} placeholder="Game name" /></label>

  <label class="f"><span class="small muted">Arguments (optional)</span><input class="field mono" bind:value={args} placeholder="-dx11 -skipintro" /></label>

  <label class="f"><span class="small muted">Proton</span>
    <select class="field" bind:value={group}>
      {#each app.groups as g (g.name)}<option value={g.name}>{g.label}</option>{/each}
    </select>
  </label>

  <div class="f">
    <span class="small muted">Prefix</span>
    {#if backups.length}
      <label class="opt"><input type="radio" name="add-pfx" checked={pfx === "restore"} onchange={() => choosePfx("restore")} />
        <span>{#if backups.length === 1}Restore from the {of(backups[0])} backup of {when(backups[0])} ({bytes(backups[0].size)}){:else}Restore from one of {backups.length} backups{/if}</span>
      </label>
      <span class="small muted indent">Matched by {backups[0].why || "the name"}{backups[0].game ? `: ${backups[0].game}` : ""}{backups.length > 1 && backups.some((b) => b.game !== backups[0].game) ? ", and others" : ""}. Its saves and settings are restored into a new prefix.</span>
      {#if pfx === "restore" && backups.length > 1}
        <select class="field indent" bind:value={restore}>
          {#each backups as b (b.file)}<option value={b.file}>{b.game ? `${b.game} · ` : ""}{when(b)} · {bytes(b.size)}{b.scheduled ? " · scheduled" : ""}</option>{/each}
        </select>
      {/if}
    {/if}
    <label class="opt"><input type="radio" name="add-pfx" checked={pfx === "new"} onchange={() => choosePfx("new")} /> Create a new prefix in {root}/{name.trim() || "…"}</label>
    <label class="opt"><input type="radio" name="add-pfx" checked={pfx === "own"} onchange={() => choosePfx("own")} /> Use an existing prefix</label>
    {#if pfx === "own"}
      <span class="row indent"><input class="field mono grow" bind:value={prefix} placeholder="/path/to/prefix" /><button class="btn" onclick={browsePrefix}>Browse…</button></span>
    {/if}
    <label class="opt"><input type="radio" name="add-pfx" checked={pfx === "file"} onchange={() => choosePfx("file")} /> Restore from a backup file</label>
    {#if pfx === "file"}
      <span class="row indent"><input class="field mono grow" bind:value={backupFile} placeholder="/path/to/backup.tar.zst" /><button class="btn" onclick={browseBackup}>Browse…</button></span>
      <span class="small muted indent">Its saves and settings are restored into a new prefix in {root}/{name.trim() || "…"}.</span>
    {/if}
    {#if snap}
      <label class="opt indent"><input type="checkbox" bind:checked={withSettings} />
        <span>Also restore its launch options{snap.env.length ? ` (${snap.env.length})` : ""}{[app.has("mangohud") && "MangoHud", app.has("gamemode") && "GameMode"].filter(Boolean).length ? `, ${[app.has("mangohud") && "MangoHud", app.has("gamemode") && "GameMode"].filter(Boolean).join(" and ")} switches` : ""}{snap.cover ? ", and cover" : ""} from the backup</span>
      </label>
    {:else if restoreFrom}
      <span class="small muted indent">This backup predates game settings being included in backups, so only the prefix is restored.</span>
    {/if}
  </div>

  <div class="foot">
    <button class="btn" onclick={onclose} disabled={working}>Cancel</button>
    <span class="grow"></span>
    <button class="btn primary" onclick={add} disabled={working || !ready}>{working ? (restoreFrom ? "Restoring…" : "Adding…") : "Add game"}</button>
  </div>
</div>

<style>
  .dlg { position: fixed; z-index: 41; top: 6vh; left: 50%; transform: translateX(-50%); width: min(640px, 94vw); max-height: 88vh; overflow-y: auto; padding: 18px 20px; display: flex; flex-direction: column; gap: 14px; box-shadow: var(--elev-3); }
  .scrim { position: fixed; inset: 0; background: var(--scrim); z-index: 40; }
  .intro { display: flex; flex-direction: column; gap: 3px; }
  .intro strong { font-size: 16px; }
  .f { display: flex; flex-direction: column; gap: 5px; }
  .row { display: flex; gap: 8px; align-items: center; }
  .grow { flex: 1; min-width: 0; }
  .opt { display: flex; gap: 8px; align-items: center; font-size: 13.5px; }
  .indent { margin-left: 24px; }
  select.indent { width: auto; align-self: flex-start; }
  .foot { display: flex; align-items: center; gap: 10px; }
  .mono { font-family: var(--mono, monospace); }
</style>
