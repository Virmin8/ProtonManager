<script lang="ts">
  import { api, KNOWN_VARS, ownDefaults, type Game } from "./api";
  import { app } from "./state.svelte";

  let { dir }: { dir: string } = $props();

  const b = $derived(app.builds.find((x) => x.dir === dir));
  /** Builds sharing this folder name (Steam's and Heroic's copies) share your defaults. */
  const twins = $derived(b ? app.builds.filter((x) => x.name === b.name) : []);
  const onBuild = $derived(app.games.filter((g) => twins.some((x) => x.dir === g.proton_dir)));
  const stored = $derived<Record<string, string>>(b ? ownDefaults(b) : {});

  let draft = $state<[string, string][]>([]);
  let loadedFor = "";
  $effect(() => {
    if (b && loadedFor !== b.dir) {
      loadedFor = b.dir;
      draft = Object.entries(stored);
    }
  });
  const dirty = $derived(JSON.stringify(draft) !== JSON.stringify(Object.entries(stored)));
  const fromFileOnly = $derived(!b?.saved && Object.keys(stored).length > 0);

  let showDebug = $state(false);
  let newKey = $state("");
  let newVal = $state("1");

  const overriding = (k: string): Game[] => onBuild.filter((g) => g.env.some(([key]) => key === k));
  const builtin = $derived((b?.builtin ?? []).filter((d) => showDebug || !d.debug));
  const debugCount = $derived((b?.builtin ?? []).filter((d) => d.debug).length);
  const suggestions = $derived.by(() => {
    const s = new Set<string>(KNOWN_VARS);
    for (const g of app.games) for (const [k] of g.env) s.add(k);
    return [...s].sort();
  });

  function setDraft(k: string, v: string | null) {
    const rest = draft.filter(([x]) => x !== k);
    draft = v === null ? rest : [...rest, [k, v]].sort((a, c) => a[0].localeCompare(c[0])) as [string, string][];
  }

  function add() {
    const k = newKey.trim();
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)) {
      app.flash(`${k || "This"} is not a valid variable name.`, "bad");
      return;
    }
    setDraft(k, newVal);
    newKey = "";
    newVal = "1";
  }

  async function save() {
    if (!b) return;
    try {
      const vars = Object.fromEntries(draft);
      // Builds with the same folder name (Steam's and Heroic's copies) share the defaults.
      for (const x of twins) await api.setBuildDefaults(x.name, x.dir, vars);
      app.note(`Saved ${draft.length} default${draft.length === 1 ? "" : "s"} for ${b.display_name}`, "ok");
      app.flash(`Defaults saved for ${b.display_name}`);
      loadedFor = "";
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  async function clearFrom(k: string) {
    const gs = overriding(k);
    if (!gs.length) return;
    const ok = await app.confirm(
      `Clear ${k} from ${gs.length} game${gs.length === 1 ? "" : "s"}?`,
      `They will use this build's default instead. Games: ${gs.map((g) => g.name).join(", ")}.`,
      "Clear",
    );
    if (!ok) return;
    const targets = gs.map((g) => ({ src: g.src, id: g.id }));
    if (!(await app.readyToWrite(targets))) return;
    try {
      const n = await api.applyLaunch(targets, { set: [], remove: [k], mangohud: null, gamemode: null });
      app.note(`Cleared ${k} from ${n} game${n === 1 ? "" : "s"}`, "ok");
      app.flash(`Cleared ${k} from ${n} game${n === 1 ? "" : "s"}`);
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
    await app.reopenLaunchers();
  }
</script>

{#if !b}
  <div class="page"><div class="card pad muted">This Proton build is no longer installed. <button class="btn sm" onclick={() => (app.view = { name: "builds" })}>Back</button></div></div>
{:else}
  <div class="page">
    <div class="row">
      <button class="btn" onclick={() => (app.view = { name: "builds" })}>← Proton builds</button>
      <div>
        <h1 class="title">{b.display_name}</h1>
        <div class="small muted"><span class="mono">{b.version || "unknown version"}</span> · used by {onBuild.length} game{onBuild.length === 1 ? "" : "s"}{#if twins.length > 1}{" "}across its {twins.length} copies{/if} · {b.dir}</div>
      </div>
      <span class="grow"></span>
      {#if b.location !== "system"}<button class="btn ghost warnbtn" onclick={() => (app.removing = b ? [b] : null)}>Uninstall this copy</button>{/if}
      <button class="btn primary" disabled={!dirty} onclick={save}>Save</button>
    </div>

    <div class="split">
      <div class="col main">
        <section class="card" aria-labelledby="mine-h">
          <div class="card-head">
            <div>
              <h2 id="mine-h">Defaults for this build</h2>
              <div class="small muted">Every game using this build receives these unless the game sets its own. They are stored in user_settings.py and restored after each update.</div>
            </div>
          </div>
          {#if fromFileOnly}
            <div class="note">These values are already in the build's user_settings.py. Select Save to keep them after updates.</div>
          {/if}
          {#if b && Object.keys(b.global).length}
            <div class="note">Also on for all games, from <button class="link" onclick={() => (app.view = { name: "guide", build: b.name })}>Proton options</button>: <span class="mono">{Object.entries(b.global).map(([k, v]) => `${k}=${v}`).join(", ")}</span>. A value set here wins for this build.</div>
          {/if}
          <div class="scroll-x">
            <table class="t">
              <thead><tr>
                <th scope="col" style="width:36%">Variable</th>
                <th scope="col" style="width:22%">Value</th>
                <th scope="col" style="width:26%">Games with their own value</th>
                <th scope="col" style="width:16%"><span class="sr">Actions</span></th>
              </tr></thead>
              <tbody>
                {#each draft as [k, v] (k)}
                  {@const ov = overriding(k)}
                  <tr>
                    <th scope="row"><span class="mono">{k}</span></th>
                    <td><input class="field mono" style="width:100%" value={v} aria-label={`Value of ${k}`} onchange={(e) => setDraft(k, e.currentTarget.value)} /></td>
                    <td class="small">
                      {#if ov.length}
                        <span title={ov.map((g) => g.name).join(", ")}>{ov.length} game{ov.length === 1 ? "" : "s"}</span>
                        {#if stored[k] !== undefined && !dirty}<button class="link" onclick={() => clearFrom(k)}>clear from them</button>{/if}
                      {:else}<span class="muted">none</span>{/if}
                    </td>
                    <td><button class="btn sm" onclick={() => setDraft(k, null)}>Remove</button></td>
                  </tr>
                {:else}
                  <tr><td colspan="4" class="muted" style="height:56px">No defaults set. Add one below or override a built-in default.</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
          <form class="card-foot" onsubmit={(e) => { e.preventDefault(); add(); }}>
            <input class="field mono" style="flex:2 1 220px" list="bd-suggest" bind:value={newKey} placeholder="Variable" aria-label="Variable" spellcheck="false" autocomplete="off" />
            <input class="field mono" style="flex:1 1 100px" bind:value={newVal} aria-label="Value" spellcheck="false" />
            <button class="btn dark" type="submit">+ Add</button>
            <datalist id="bd-suggest">{#each suggestions as s (s)}<option value={s}></option>{/each}</datalist>
          </form>
        </section>

        <section class="card" aria-labelledby="bi-h">
          <div class="card-head">
            <div>
              <h2 id="bi-h">Built into this build</h2>
              <div class="small muted">Read from its Proton scripts. A game or the defaults above can override any of these.</div>
            </div>
          </div>
          <div class="scroll-x">
            <table class="t">
              <thead><tr>
                <th scope="col" style="width:36%">Variable</th>
                <th scope="col" style="width:22%">Default</th>
                <th scope="col" style="width:26%">Games with their own value</th>
                <th scope="col" style="width:16%"><span class="sr">Actions</span></th>
              </tr></thead>
              <tbody>
                {#each builtin as d (d.key)}
                  {@const ov = overriding(d.key)}
                  <tr>
                    <th scope="row"><span class="mono">{d.key}</span></th>
                    <td><span class="mono">{d.values.join(" / ")}</span>{#if d.values.length > 1}<span class="small muted"> · depends</span>{/if}</td>
                    <td class="small">{#if ov.length}<span title={ov.map((g) => g.name).join(", ")}>{ov.length} game{ov.length === 1 ? "" : "s"}</span>{:else}<span class="muted">none</span>{/if}</td>
                    <td>
                      {#if draft.some(([k]) => k === d.key)}<span class="pill info">overridden</span>
                      {:else}<button class="btn sm" onclick={() => setDraft(d.key, d.values[0])}>Override</button>{/if}
                    </td>
                  </tr>
                {:else}
                  <tr><td colspan="4" class="muted" style="height:56px">No built-in defaults found.</td></tr>
                {/each}
              </tbody>
            </table>
          </div>
          {#if debugCount}
            <div class="card-foot"><button class="link" onclick={() => (showDebug = !showDebug)}>{showDebug ? "Hide" : "Show"} {debugCount} logging and debug default{debugCount === 1 ? "" : "s"}</button></div>
          {/if}
        </section>
      </div>

      <aside class="col side">
        <section class="card pad col" aria-labelledby="wins-h">
          <h2 id="wins-h">Setting precedence</h2>
          <ol class="wins">
            <li>The game's own variables <span class="muted">({[app.has("steam") && "Steam launch options", app.has("heroic") && "Heroic settings", "Proton Manager's game settings"].filter(Boolean).join(", ")})</span></li>
            {#if /wineland/i.test(b.name)}<li>Wineland's ~/.config/proton/config.ini <span class="muted">(per game, then global)</span></li>{/if}
            <li>Defaults for this build</li>
            <li>Built into the build</li>
          </ol>
        </section>
        {#if twins.length > 1}
          <section class="card pad col">
            <h2>Shared name</h2>
            <div class="small muted">Steam's and Heroic's folders both have a “{b.name}”. Defaults are saved to both, and the game counts include both.</div>
          </section>
        {/if}
      </aside>
    </div>
  </div>
{/if}

<style>
  .page { max-width: 1440px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 20px; }
  .title { font-family: var(--display); font-size: 20px; font-weight: 600; }
  .split { display: flex; flex-wrap: wrap; gap: 24px; align-items: flex-start; }
  .main { flex: 999 1 600px; min-width: 0; gap: 20px; }
  .main .card { overflow: hidden; }
  .side { flex: 1 1 280px; max-width: 360px; }
  .note { padding: 10px 16px; background: var(--accent-soft); color: var(--accent-ink); font-size: 13px; }
  .wins { margin: 0; padding-left: 20px; display: flex; flex-direction: column; gap: 6px; line-height: 1.45; }
  .link { background: none; border: 0; padding: 0 0 0 6px; color: var(--accent); cursor: pointer; font-size: 12px; font-weight: 500; }
  .link:hover { text-decoration: underline; }
</style>
