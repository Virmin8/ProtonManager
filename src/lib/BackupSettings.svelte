<script lang="ts">
  // Settings: back up every game's prefix on a schedule (a systemd user timer, so it runs with
  // Proton Manager closed too), into a folder you pick, keeping the newest few; or all at once now.
  import { open as openDialog } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { api, bytes, type BackupSettings } from "./api";
  import { app } from "./state.svelte";

  let s = $state<BackupSettings | null>(null);
  let saving = $state(false);

  async function load() {
    try {
      s = await api.backupSettings();
    } catch (e) {
      app.fail(e);
    }
  }
  // Loaded when shown, and again after any backups were made (here, from a game, or a scheduled run).
  $effect(() => {
    void app.backupsChanged;
    void app.stamp;
    void load();
  });

  const SCHEDULES: Record<string, string> = { off: "Off", daily: "Every day", weekly: "Every week", monthly: "Every month" };
  const KEEPS = [1, 2, 3, 5, 10];
  const games = $derived((app.lib?.games ?? []).length);

  async function save(ch: { schedule?: string; keep?: number; location?: string }) {
    if (!s) return;
    const next = { schedule: s.schedule, keep: s.keep, location: s.location, ...ch };
    saving = true;
    try {
      await api.setBackupSettings(next.schedule, next.keep, next.location);
      if (ch.schedule !== undefined) app.note(next.schedule === "off" ? "Scheduled prefix backups are off" : `Prefix backups scheduled: ${SCHEDULES[next.schedule].toLowerCase()}`, "ok");
      if (ch.location !== undefined) app.note(next.location ? `Scheduled backups now go to ${next.location}` : "Scheduled backups now go beside your prefixes", "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      saving = false;
      await load();
    }
  }

  async function pickLocation() {
    const dir = await openDialog({ directory: true, title: "Where scheduled backups go", defaultPath: s?.location || undefined });
    if (typeof dir === "string") await save({ location: dir });
  }

  const when = (t: number) => new Date(t * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
  const lastRun = $derived.by(() => {
    const r = s?.last_run;
    if (!r) return "";
    if (r.error) return `Last run ${when(r.at)}: ${r.error}`;
    const parts = [`${r.made} backed up${r.made ? ` (${bytes(r.size)})` : ""}`];
    if (r.unchanged) parts.push(`${r.unchanged} unchanged`);
    if (r.failed.length) parts.push(`${r.failed.length} failed`);
    if (r.skipped.length) parts.push(`${r.skipped.length} skipped`);
    return `Last run ${when(r.at)}${r.cancelled ? " (cancelled)" : ""}: ${parts.join(", ")}`;
  });
  const p = $derived(app.backupProgress);
</script>

{#if s}
  <section class="card" aria-labelledby="bk-h">
    <header class="sec-head">
      <div class="col" style="gap:4px">
        <h2 id="bk-h">Prefix backups</h2>
        <p class="small muted">Each of your {games === 1 ? "game's" : `${games} games'`} prefixes in one file, to restore from its settings if an update or a mod breaks it. Games that haven't changed since their last backup are left as they are.</p>
      </div>
    </header>
    <label class="sec-row">
      <span class="txt">
        <span class="lbl">Back up automatically</span>
        <span class="small muted">{s.schedule === "off" ? "Runs in the background, with Proton Manager closed too." : s.next_run && s.next_run !== "n/a" ? `Next: ${s.next_run}` : "Runs in the background, with Proton Manager closed too."}</span>
      </span>
      <select class="field" value={s.schedule} disabled={saving} onchange={(e) => save({ schedule: e.currentTarget.value })}>
        {#each Object.entries(SCHEDULES) as [v, l] (v)}<option value={v}>{l}</option>{/each}
      </select>
    </label>
    <label class="sec-row">
      <span class="txt"><span class="lbl">Backups to keep of each game</span><span class="small muted">The newest; older scheduled ones are deleted. Backups you make from a game's settings are never deleted.</span></span>
      <select class="field" value={s.keep} disabled={saving} onchange={(e) => save({ keep: Number(e.currentTarget.value) })}>
        {#each KEEPS as k (k)}<option value={k}>{k}</option>{/each}
        {#if !KEEPS.includes(s.keep)}<option value={s.keep}>{s.keep}</option>{/if}
      </select>
    </label>
    <div class="sec-row">
      <span class="txt">
        <span class="lbl">Backup location</span>
        <span class="small muted mono path">{s.folder}</span>
        <span class="small muted">{s.location ? "Another drive works too: if it isn't connected when a backup is due, that one is skipped." : "Beside your prefixes. Pick another folder, on another drive say, to keep them safe if that drive fails."}</span>
      </span>
      <span class="btns">
        <button class="btn sm" disabled={saving} onclick={pickLocation}>Choose…</button>
        {#if s.location}<button class="btn sm ghost" disabled={saving} onclick={() => save({ location: "" })}>Beside prefixes</button>{/if}
        <button class="btn sm ghost" onclick={() => revealItemInDir(s!.folder).catch(() => app.fail("No backups there yet"))}>Show</button>
      </span>
    </div>
    <div class="sec-row">
      <span class="txt">
        <span class="lbl">Back up all now</span>
        {#if p}
          <span class="small">{p.total ? `Backing up ${Math.min(p.done + 1, p.total)} of ${p.total}${p.name ? `: ${p.name}` : ""}…` : "Starting…"}</span>
          {#if p.total}<progress max={p.total} value={p.done}></progress>{/if}
        {:else}
          <span class="small muted">{lastRun || "Into the backup location, like a scheduled run. Running games are skipped."}</span>
        {/if}
      </span>
      {#if p}
        <button class="btn sm" onclick={() => api.cancelBackups().catch((e) => app.fail(e))}>Cancel</button>
      {:else}
        <button class="btn sm primary" disabled={!games || !!app.prefixJob} onclick={() => app.backupAllNow()}>Back up all</button>
      {/if}
    </div>
  </section>
{/if}

<style>
  .sec-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 16px 20px; border-bottom: 1px solid var(--line-soft); }
  .sec-row { display: flex; align-items: center; justify-content: space-between; gap: 16px; min-height: 64px; padding: 12px 20px; border-bottom: 1px solid var(--line-soft); }
  .sec-row:last-child { border-bottom: 0; }
  label.sec-row { cursor: pointer; }
  .txt { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .lbl { font-weight: 500; }
  p { margin: 0; line-height: 1.5; }
  .path { overflow-wrap: anywhere; }
  .btns { display: flex; gap: 6px; flex: none; }
  progress { width: 100%; max-width: 360px; height: 6px; }
</style>
