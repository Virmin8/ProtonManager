<script lang="ts">
  // Take games over from other launchers (Heroic, Lutris, Faugus). Each game ends up with a prefix of
  // its own: kept where it is, moved or copied into the prefix folder (named after the game), or new.
  import { api, LAUNCHER_NAMES, type Candidate, type ImportRequest } from "./api";
  import { app } from "./state.svelte";

  let { firstRun = false, onclose }: { firstRun?: boolean; onclose?: () => void } = $props();

  const CHOICES = [
    { id: "keep", label: "Keep in place", help: "Leave each prefix in its current location. The other launcher can continue to use it." },
    { id: "move", label: "Move", help: "Move each prefix into the prefix folder. The other launcher is updated to use the new location." },
    { id: "copy", label: "Copy", help: "Copy each prefix into the prefix folder. The original is left unchanged." },
    { id: "fresh", label: "New prefix", help: "Start each game with a clean prefix. Saves stored in the old prefix are not transferred." },
  ] as const;

  const list = $derived((app.lib?.candidates ?? []).filter((c) => !c.imported));
  const from = $derived([...new Set(list.map((c) => LAUNCHER_NAMES[c.launcher] ?? c.launcher))]);
  const fromText = $derived(from.length > 1 ? `${from.slice(0, -1).join(", ")} and ${from[from.length - 1]}` : (from[0] ?? ""));
  let def = $state(app.lib?.prefs.import_default ?? "keep");
  let root = $state(app.lib?.prefs.prefix_root || "");
  let picked = $state<Record<string, boolean>>({});
  let per = $state<Record<string, string>>({});
  let working = $state(false);

  const k = (c: Candidate) => `${c.launcher}:${c.id}`;
  const played = (s: number) => (s >= 3600 ? `${Math.round(s / 360) / 10} h` : `${Math.round(s / 60)} min`);
  const on = (c: Candidate) => picked[k(c)] ?? true;
  const how = (c: Candidate) => per[k(c)] ?? def;
  const rootShown = $derived(root.trim() || app.lib?.prefix_root || "~/Games/Prefixes");

  /** What will actually happen to this game's prefix, in words. */
  function outcome(c: Candidate): string {
    if (!c.prefix || !c.prefix_exists) return `New prefix in ${rootShown}/${c.name}`;
    const h = how(c);
    if (c.shared_with.length && (h === "keep" || h === "move")) return `Shares its prefix with ${c.shared_with.join(", ")}, so it receives its own copy in ${rootShown}/${c.name}`;
    if (h === "keep") return `Stays in ${c.prefix}`;
    if (h === "move") return `Moves to ${rootShown}/${c.name}`;
    if (h === "copy") return `Copied to ${rootShown}/${c.name}`;
    return `New prefix in ${rootShown}/${c.name}`;
  }

  async function run() {
    const chosen = list.filter(on);
    if (!chosen.length) return;
    working = true;
    try {
      if (app.lib) await api.setLibraryPrefs({ ...app.lib.prefs, import_default: def, prefix_root: root.trim() });
      const reqs: ImportRequest[] = chosen.map((c) => ({ launcher: c.launcher, id: c.id, prefix: how(c) }));
      // Moving rewrites Heroic's settings, so Heroic has to be closed
      const heroicMoves = chosen.filter((c) => c.launcher === "heroic" && how(c) === "move");
      if (heroicMoves.length && !(await app.readyToWrite(heroicMoves.map((c) => ({ src: "heroic", id: c.id }))))) return;
      const done = await api.importGames(reqs);
      await app.reopenLaunchers();
      app.creating = new Set([...app.creating, ...done.filter((d) => d.fresh).map((d) => d.id)]);
      for (const d of done) app.note(`Imported ${d.name}. ${d.note}`, "ok");
      app.flash(`Imported ${done.length} game${done.length === 1 ? "" : "s"}`);
      await app.refresh();
      onclose?.();
    } catch (e) {
      app.fail(e);
      await app.reopenLaunchers();
    } finally {
      working = false;
    }
  }

  async function skip() {
    if (!app.lib) return;
    await api.setLibraryPrefs({ ...app.lib.prefs, import_default: def, prefix_root: root.trim(), setup_done: true }).catch((e) => app.fail(e));
    await app.loadLibrary();
    onclose?.();
  }
</script>

{#snippet body()}
  <div class="intro">
    <strong>{firstRun ? `Found ${list.length} game${list.length === 1 ? "" : "s"} in ${fromText}` : "Import games"}</strong>
    <span class="small muted">Proton Manager can run {list.length === 1 ? "it" : "them"} directly, each with its own prefix. {fromText} {from.length > 1 ? "are" : "is"} not changed unless a prefix is moved.</span>
  </div>

  <fieldset class="choices">
    <legend class="small muted">Prefix handling</legend>
    {#each CHOICES as c (c.id)}
      <label class="choice" class:on={def === c.id}>
        <input type="radio" name="imp-def" value={c.id} bind:group={def} />
        <span class="col" style="gap:2px"><span>{c.label}{c.id === "keep" ? " (recommended)" : ""}</span><span class="small muted">{c.help}</span></span>
      </label>
    {/each}
  </fieldset>

  <label class="rootf"><span class="small muted">Prefix folder (new, moved and copied prefixes are stored here, in one folder per game)</span>
    <input class="field mono" placeholder={app.lib?.prefix_root ?? "~/Games/Prefixes"} bind:value={root} /></label>

  {#if !list.length}
    <p class="small muted none">No new games to import. Every Windows game in {["heroic", "lutris", "faugus"].filter((l) => app.has(l)).map((l) => LAUNCHER_NAMES[l]).join(", ") || "the installed launchers"} has already been added. Store games remain in their launcher, which they require to start.</p>
  {/if}
  <div class="games" class:hidden={!list.length}>
    {#each list as c (k(c))}
      <div class="g" class:off={!on(c)}>
        <input type="checkbox" checked={on(c)} onchange={(e) => (picked = { ...picked, [k(c)]: e.currentTarget.checked })} aria-label={`Import ${c.name}`} />
        <div class="col" style="gap:2px; min-width:0; flex:1">
          <span class="gn">{c.name}{#if from.length > 1}<span class="from">{LAUNCHER_NAMES[c.launcher] ?? c.launcher}</span>{/if}</span>
          <span class="small muted ell" title={outcome(c)}>{outcome(c)}{c.playtime >= 60 ? ` · ${played(c.playtime)} played, kept` : ""}</span>
        </div>
        {#if c.prefix && c.prefix_exists}
          <select class="field sm" value={how(c)} onchange={(e) => (per = { ...per, [k(c)]: e.currentTarget.value })} aria-label={`Prefix for ${c.name}`} disabled={!on(c)}>
            {#each CHOICES as ch (ch.id)}<option value={ch.id}>{ch.label}</option>{/each}
          </select>
        {/if}
      </div>
    {/each}
  </div>

  <div class="foot">
    {#if firstRun}<button class="btn" onclick={skip} disabled={working}>Not now</button>{:else}<button class="btn" onclick={onclose} disabled={working}>Cancel</button>{/if}
    <span class="grow"></span>
    <button class="btn primary" onclick={run} disabled={working || !list.some(on)}>{working ? "Importing…" : `Import ${list.filter(on).length} game${list.filter(on).length === 1 ? "" : "s"}`}</button>
  </div>
{/snippet}

{#if firstRun}
  <section class="card imp">{@render body()}</section>
{:else}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="scrim" onclick={onclose}></div>
  <div class="card imp dlg" role="dialog" aria-label="Import games">{@render body()}</div>
{/if}

<style>
  .imp { padding: 18px 20px; display: flex; flex-direction: column; gap: 14px; }
  .dlg { position: fixed; z-index: 41; top: 6vh; left: 50%; transform: translateX(-50%); width: min(820px, 94vw); max-height: 88vh; overflow-y: auto; box-shadow: var(--elev-3); }
  .scrim { position: fixed; inset: 0; background: var(--scrim); z-index: 40; }
  .intro { display: flex; flex-direction: column; gap: 3px; }
  .intro strong { font-size: 16px; }
  .choices { border: 0; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fit, minmax(170px, 1fr)); gap: 8px; }
  .choices legend { margin-bottom: 6px; }
  .choice { display: flex; gap: 8px; align-items: flex-start; padding: 10px 12px; border: 1px solid var(--line); border-radius: 10px; cursor: pointer; }
  .choice.on { border-color: var(--accent); background: var(--sel); }
  .rootf { display: flex; flex-direction: column; gap: 4px; }
  .games { display: flex; flex-direction: column; border: 1px solid var(--line-soft); border-radius: 10px; max-height: 340px; overflow-y: auto; }
  .g { display: flex; align-items: center; gap: 10px; padding: 8px 12px; border-bottom: 1px solid var(--line-soft); }
  .g:last-child { border-bottom: 0; }
  .g.off { opacity: 0.55; }
  .hidden { display: none; }
  .none { margin: 0; padding: 10px 12px; border: 1px dashed var(--line); border-radius: 10px; }
  .gn { font-weight: 500; display: flex; align-items: center; gap: 8px; }
  .from { font-size: 11px; font-weight: 500; padding: 1px 7px; border-radius: 5px; background: var(--chip); color: var(--muted); }
  .ell { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .foot { display: flex; align-items: center; gap: 10px; }
  .mono { font-family: var(--mono, monospace); }
</style>
