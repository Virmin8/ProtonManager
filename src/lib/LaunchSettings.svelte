<script lang="ts">
  import { api, key, KNOWN_VARS, type Game, type LaunchChange, launcherName } from "./api";
  import { app, ALL_GAMES_NOTE } from "./state.svelte";
  import { VARS } from "./vars";

  type Stage = { kind: "set"; value: string } | { kind: "remove" };
  let staged = $state<Record<string, Stage>>({});
  let mangohud = $state<"keep" | "on" | "off">("keep");
  let gamemode = $state<"keep" | "on" | "off">("keep");
  let newKey = $state("");
  let newVal = $state("1");
  let preview = $state<Record<string, string>>({});

  const games = $derived(app.selectedGames);
  const envOf = (g: Game) => new Map(g.env);

  /** What each game gets from options on for all games (not set on the game itself). */
  const inherited = $derived(games.map((g) => new Map(app.launchSettings(g).filter((i) => i.kind === "all").map((i) => [i.key, i.text.includes("=") ? i.text.slice(i.key.length + 1) : "1"]))));

  const rows = $derived.by(() => {
    const keys: string[] = [];
    for (const g of games) for (const [k] of g.env) if (!keys.includes(k)) keys.push(k);
    for (const m of inherited) for (const k of m.keys()) if (!keys.includes(k)) keys.push(k);
    for (const k of Object.keys(staged)) if (!keys.includes(k)) keys.push(k);
    return keys.map((k) => {
      const inh = inherited.map((m) => m.has(k));
      const inhVal = inherited.map((m) => m.get(k)).find((v) => v !== undefined);
      const vals = games.map((g) => envOf(g).get(k));
      const present = vals.filter((v) => v !== undefined) as string[];
      const distinct = [...new Set(present)];
      return { key: k, vals, inh, inhVal, count: present.length, value: distinct.length === 1 ? distinct[0] : distinct.length ? null : undefined };
    });
  });

  const suggestions = $derived.by(() => {
    const s = new Set<string>();
    for (const g of app.games) for (const [k] of g.env) s.add(k);
    for (const b of app.builds) for (const d of b.builtin) if (!d.debug) s.add(d.key);
    for (const k of KNOWN_VARS) s.add(k);
    for (const k of Object.keys(VARS)) s.add(k);
    for (const b of app.builds) for (const o of b.options) if (o.toggle || VARS[o.key]) s.add(o.key);
    return [...s].sort();
  });

  const change = $derived<LaunchChange>({
    set: Object.entries(staged).flatMap(([k, s]) => (s.kind === "set" ? [[k, s.value] as [string, string]] : [])),
    remove: Object.entries(staged).flatMap(([k, s]) => (s.kind === "remove" ? [k] : [])),
    mangohud: mangohud === "keep" || !app.has("mangohud") ? null : mangohud === "on",
    gamemode: gamemode === "keep" || !app.has("gamemode") ? null : gamemode === "on",
  });
  const pending = $derived(change.set.length + change.remove.length + (change.mangohud !== null ? 1 : 0) + (change.gamemode !== null ? 1 : 0));
  const steamGames = $derived(games.filter((g) => g.src === "steam"));

  $effect(() => {
    const c = change;
    const targets = steamGames.map((g) => ({ src: g.src, id: g.id }));
    if (!targets.length) { preview = {}; return; }
    const t = setTimeout(() => api.launchPreview(targets, c).then((p) => (preview = p)).catch(() => {}), 150);
    return () => clearTimeout(t);
  });

  // Opened from Proton options with a setting to add.
  if (app.stageVar) {
    staged = { [app.stageVar.key]: { kind: "set", value: app.stageVar.value } };
    app.stageVar = null;
  }
  const newInfo = $derived(VARS[newKey.trim()]);

  const validKey =(k: string) => /^[A-Za-z_][A-Za-z0-9_]*$/.test(k);

  function stage(k: string, s: Stage | null) {
    const n = { ...staged };
    if (s) n[k] = s;
    else delete n[k];
    staged = n;
  }

  function addVar() {
    const k = newKey.trim();
    if (!validKey(k)) {
      app.flash(`${k || "This"} is not a valid variable name. Use letters, digits and underscores only, and do not start with a digit.`, "bad");
      return;
    }
    stage(k, { kind: "set", value: newVal });
    newKey = "";
    newVal = "1";
  }

  function count(on: (g: Game) => boolean) {
    return games.filter(on).length;
  }

  async function apply() {
    const targets = app.selectedTargets;
    if (!pending || !targets.length) return;
    if (!(await app.readyToWrite(targets))) return;
    try {
      app.busy = true;
      const n = await api.applyLaunch(targets, change);
      const what = [
        ...change.set.map(([k, v]) => `${k}=${v}`),
        ...change.remove.map((k) => `removed ${k}`),
        ...(change.mangohud !== null ? [`MangoHud ${change.mangohud ? "on" : "off"}`] : []),
        ...(change.gamemode !== null ? [`GameMode ${change.gamemode ? "on" : "off"}`] : []),
      ].join(", ");
      app.note(`Launch settings for ${n} game${n === 1 ? "" : "s"}: ${what}`, "ok");
      app.flash(`Updated launch settings for ${n} game${n === 1 ? "" : "s"}`);
      staged = {};
      mangohud = "keep";
      gamemode = "keep";
      await app.refresh();
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
    }
    await app.reopenLaunchers();
  }

  const presets = $derived(Object.entries(app.ov?.settings.presets ?? {}));
  let presetName = $state("");

  /** Stage a saved preset's changes on top of what's staged now. */
  function usePreset(name: string) {
    const p = app.ov?.settings.presets[name];
    if (!p) return;
    const n = { ...staged };
    for (const [k, v] of p.set) n[k] = { kind: "set", value: v };
    for (const k of p.remove) n[k] = { kind: "remove" };
    staged = n;
    if (p.mangohud !== null) mangohud = p.mangohud ? "on" : "off";
    if (p.gamemode !== null) gamemode = p.gamemode ? "on" : "off";
  }

  async function savePreset() {
    const name = presetName.trim();
    if (!name || !pending) return;
    try {
      await api.savePreset(name, change);
      app.flash(`Saved preset “${name}”`);
      presetName = "";
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  async function deletePreset(name: string) {
    if (!(await app.confirm(`Delete preset “${name}”?`, "Games keep their current settings.", "Delete"))) return;
    try {
      await api.deletePreset(name);
      await app.refresh();
    } catch (e) {
      app.fail(e);
    }
  }

  const short = (n: string) => (n.length > 22 ? n.slice(0, 21) + "…" : n);
</script>

<div class="page">
  <div class="row">
    <button class="btn" onclick={() => (app.view = { name: "games" })}>← Game settings</button>
    <h1 class="title">Launch settings · {games.length} game{games.length === 1 ? "" : "s"}</h1>
    <span class="grow"></span>
    <button class="btn primary" disabled={!pending || app.busy} onclick={apply}>
      {pending ? `Apply ${pending} change${pending === 1 ? "" : "s"}` : "No changes yet"}
    </button>
  </div>

  {#if !games.length}
    <div class="card pad muted">Select games on the Game settings page, then open Launch settings.</div>
  {:else}
    <section class="card presets" aria-label="Presets">
      <strong class="small">Presets</strong>
      {#each presets as [name, p] (name)}
        <span class="preset">
          <button class="btn sm soft" title={[...p.set.map(([k, v]) => `${k}=${v}`), ...p.remove.map((k) => `remove ${k}`), ...(p.mangohud !== null ? [`MangoHud ${p.mangohud ? "on" : "off"}`] : []), ...(p.gamemode !== null ? [`GameMode ${p.gamemode ? "on" : "off"}`] : [])].join("\n")} onclick={() => usePreset(name)}>{name}</button>
          <button class="btn sm ghost" aria-label={`Delete preset ${name}`} onclick={() => deletePreset(name)}>×</button>
        </span>
      {:else}
        <span class="small muted">Stage changes, then save them as a preset to reuse on other games.</span>
      {/each}
      <span class="grow"></span>
      <label class="sr" for="preset-name">Preset name</label>
      <input id="preset-name" class="field" style="width:180px" placeholder="Preset name" bind:value={presetName} onkeydown={(e) => e.key === "Enter" && savePreset()} />
      <button class="btn sm" disabled={!pending || !presetName.trim()} onclick={savePreset}>Save staged changes as preset</button>
    </section>
    <div class="split">
      <section class="card main" aria-labelledby="env-h">
        <div class="card-head">
          <h2 id="env-h">Environment variables</h2>
          <span class="small muted">From {[app.has("steam") && "Steam launch options", app.has("heroic") && "Heroic game settings", app.lib?.games.length && "Proton Manager's own"].filter(Boolean).join(", ") || "each game's settings"}</span>
          <span class="grow"></span>
          <button class="btn sm ghost" onclick={() => (app.view = { name: "guide" })}>Browse Proton options →</button>
        </div>
        <div class="scroll-x">
          <table class="t">
            <thead>
              <tr>
                <th scope="col" style="min-width:200px">Variable</th>
                <th scope="col" style="min-width:70px">Value</th>
                {#each games as g (key(g))}
                  <th scope="col" class="c gcol" title={`${g.name} (${launcherName(g.src)})`}>{short(g.name)}</th>
                {/each}
                <th scope="col"><span class="sr">Actions</span></th>
              </tr>
            </thead>
            <tbody>
              {#each rows as r (r.key)}
                {@const s = staged[r.key]}
                <tr class:adding={s?.kind === "set"} class:removing={s?.kind === "remove"}>
                  <th scope="row"><span class="mono" class:strike={s?.kind === "remove"}>{r.key}</span>{#if VARS[r.key]}<span class="vdesc" title={VARS[r.key].d}>{VARS[r.key].d}</span>{/if}</th>
                  <td>
                    {#if s?.kind === "set"}
                      <span class="mono">{s.value === "" ? "(empty)" : s.value}</span>
                    {:else if r.value === null}
                      <span class="pill warn">differs</span>
                    {:else if r.value === undefined && r.inhVal !== undefined}
                      <span class="mono">{r.inhVal}<span class="star"> *</span></span>
                    {:else}
                      <span class="mono">{r.value === "" ? "(empty)" : r.value}{#if r.inhVal !== undefined && r.value === r.inhVal}<span class="star"> *</span>{/if}</span>
                    {/if}
                  </td>
                  {#each games as g, i (key(g))}
                    {@const v = r.vals[i]}
                    <td class="c" title={v !== undefined ? `${r.key}=${v}` : r.inh[i] ? `${r.key}=${r.inhVal} *\n${ALL_GAMES_NOTE}` : "not set"}>
                      {#if s?.kind === "remove" && v !== undefined}<span class="minus">remove</span>
                      {:else if s?.kind === "set" && v !== s.value}<span class="plus">{v === undefined ? "+ add" : "change"}</span>
                      {:else if v !== undefined && !(r.inh[i] && v === r.inhVal)}<svg role="img" aria-label="Set" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" style="color: var(--ok-dot)" stroke-width="3"><path d="M5 12l5 5L20 7" /></svg>
                      {:else if r.inh[i]}<span class="star" title={ALL_GAMES_NOTE} aria-label="On for all games">✓*</span>
                      {:else}<span class="faint">–</span>{/if}
                    </td>
                  {/each}
                  <td>
                    {#if s}
                      <button class="btn sm" onclick={() => stage(r.key, null)}>Undo</button>
                    {:else}
                      <div class="row" style="gap:6px;flex-wrap:nowrap">
                        {#if r.count < games.length || r.value === null}
                          <button class="btn sm" title="Set this value on every selected game" onclick={() => stage(r.key, { kind: "set", value: r.value ?? r.vals.find((v) => v !== undefined) ?? "1" })}>Set on all</button>
                        {/if}
                        {#if r.count}<button class="btn sm" onclick={() => stage(r.key, { kind: "remove" })}>Remove</button>{/if}
                      </div>
                    {/if}
                  </td>
                </tr>
              {:else}
                <tr><td colspan={games.length + 3} class="muted" style="height:60px">None of the selected games set any variables.</td></tr>
              {/each}
            </tbody>
          </table>
        </div>
        {#if inherited.some((m) => m.size)}<p class="small muted note">✓* {ALL_GAMES_NOTE}</p>{/if}
        <form class="card-foot" onsubmit={(e) => { e.preventDefault(); addVar(); }}>
          <label class="lab grow2">Variable
            <input class="field mono" list="var-suggestions" bind:value={newKey} placeholder="PROTON_…" autocomplete="off" spellcheck="false" />
          </label>
          <label class="lab grow1">Value
            <input class="field mono" bind:value={newVal} spellcheck="false" />
          </label>
          <button class="btn dark" type="submit" style="align-self:flex-end">Add to all {games.length}</button>
          <datalist id="var-suggestions">{#each suggestions as s (s)}<option value={s} label={VARS[s]?.d}></option>{/each}</datalist>
          <div class="small muted" style="flex-basis:100%">
            {#if newInfo}<span class="mono">{newKey.trim()}</span>: {newInfo.d}{#if newInfo.v}{" "}Typical value: <button type="button" class="vlink mono" onclick={() => (newVal = newInfo.v ?? "1")}>{newInfo.v}</button>{/if}
            {:else}Adding a variable that a game already has replaces its value.{/if}
          </div>
        </form>
      </section>

      <aside class="col side">
        {#if app.has("mangohud") || app.has("gamemode") || count((g) => g.gamescope)}
        <section class="card pad col" aria-labelledby="wr-h">
          <h2 id="wr-h">Wrappers</h2>
          {#each ([["MangoHud", (g: Game) => g.mangohud, "mangohud"], ["GameMode", (g: Game) => g.gamemode, "gamemode"]] as const).filter(([, , w]) => app.has(w)) as [label, on, which] (label)}
            {@const n = count(on)}
            <label class="opt">
              <span>{label} <span class="small muted">· {n === games.length ? "all" : n === 0 ? "none" : `${n} of ${games.length}`}</span></span>
              {#if which === "mangohud"}
                <select class="field" bind:value={mangohud}><option value="keep">No change</option><option value="on">On for all</option><option value="off">Off for all</option></select>
              {:else}
                <select class="field" bind:value={gamemode}><option value="keep">No change</option><option value="on">On for all</option><option value="off">Off for all</option></select>
              {/if}
            </label>
          {/each}
          {#if count((g) => g.gamescope)}<div class="small muted">{count((g) => g.gamescope)} use gamescope. Change its options in the launcher.</div>{/if}
          {#if app.has("mangohud") || app.has("gamemode")}<div class="small muted">{#if app.has("steam")}Steam: written as {[app.has("gamemode") && "gamemoderun", app.has("mangohud") && "mangohud"].filter(Boolean).join(" / ")} before %command%.{" "}{/if}{#if app.has("heroic")}Heroic: its own settings.{" "}{/if}Proton Manager: its own settings.</div>{/if}
        </section>
        {/if}

        {#if steamGames.length}
          <section class="card pad col" aria-labelledby="pv-h">
            <h2 id="pv-h">Steam launch options</h2>
            {#each steamGames as g (g.id)}
              {@const now = preview[g.id]}
              <div class="col" style="gap:4px">
                <div class="small"><strong>{g.name}</strong>{#if now !== undefined}<span class="pill info" style="margin-left:6px">changes</span>{/if}</div>
                {#if now !== undefined}
                  <pre class="pv old">{g.launch || "(empty)"}</pre>
                  <pre class="pv">{now || "(empty)"}</pre>
                {:else}
                  <pre class="pv">{g.launch || "(empty)"}</pre>
                {/if}
              </div>
            {/each}
            {#if app.ov?.steam_running}<div class="small" style="color:var(--warn)">Steam is running and will be restarted to save the changes.</div>{/if}
          </section>
        {/if}
      </aside>
    </div>
  {/if}
</div>

<style>
  .vdesc { display: block; font-size: 12px; color: var(--muted); max-width: 260px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font-weight: 400; }
  .vlink { background: none; border: 0; padding: 0; color: var(--accent); cursor: pointer; text-decoration: underline; }
  .presets { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding: 10px 14px; }
  .preset { display: inline-flex; align-items: center; }
  .page { max-width: 1440px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 20px; }
  .title { font-family: var(--display); font-size: 20px; font-weight: 600; }
  .split { display: flex; flex-wrap: wrap; gap: 24px; align-items: flex-start; }
  .main { flex: 999 1 640px; min-width: 0; overflow: hidden; }
  .side { flex: 1 1 300px; max-width: 380px; }
  .gcol { min-width: 110px; font-size: 11px; line-height: 1.2; }
  tr.adding { background: var(--sel); }
  tr.removing { background: var(--bad-tint); }
  .strike { text-decoration: line-through; color: var(--strike); }
  .plus { font-size: 12px; font-weight: 600; color: var(--accent); }
  .minus { font-size: 12px; font-weight: 600; color: var(--bad); }
  .faint { color: var(--faint); }
  .star { color: var(--accent); font-weight: 700; }
  .note { margin: 0; padding: 8px 16px; }
  .lab { display: flex; flex-direction: column; gap: 4px; font-size: 12px; color: var(--muted); }
  .grow2 { flex: 2 1 220px; }
  .grow1 { flex: 1 1 120px; }
  .opt { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  .opt .field { height: 30px; }
  .pv.old { text-decoration: line-through; color: var(--muted); background: transparent; padding: 0 10px; }
  .pv { margin: 0; padding: 8px 10px; border-radius: 8px; background: var(--bg); font-family: var(--mono); font-size: 12px; white-space: pre-wrap; word-break: break-all; }
</style>
