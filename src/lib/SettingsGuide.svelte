<script lang="ts">
  import { untrack } from "svelte";
  import { api, type Build } from "./api";
  import { app, offValue, ALL_GAMES_NOTE } from "./state.svelte";
  import { ANY_BUILD, CATEGORIES, VARS, guessCat, recommended, type Category } from "./vars";

  let { build }: { build?: string } = $props();

  interface Col { name: string; short: string; copy: Build }
  interface Row { key: string; cat: Category; d: string | null; v: string | null; any: boolean; games: number; own: number; inh: number; from: string | null; isNew: boolean }

  /** One column per installed build (by folder name), plus system builds your games use. */
  const cols = $derived.by<Col[]>(() => {
    const out: Col[] = app.groups.map((g) => ({ name: g.name, short: shortName(g.label), copy: g.copies[0] }));
    for (const b of app.systemBuilds) if (b.used_by > 0) out.push({ name: b.name, short: shortName(b.display_name), copy: b });
    return out;
  });

  function shortName(s: string) {
    return s.replace(/^Proton[- ]?/i, "").replace(/\s*Latest$/i, "") || s;
  }

  /** Is it a real setting, rather than something the build only sets for itself? */
  const counts = (b: Build, k: string) => b.options.some((o) => o.key === k && (o.toggle || !o.assigned || VARS[k]));
  const builtinOf = (b: Build, k: string) => b.builtin.find((d) => d.key === k);

  /** Games with it set on themselves, and games that get it from All games (shown with *). */
  const gameCounts = $derived.by(() => {
    const m = new Map<string, { own: number; inh: number }>();
    const add = (k: string, own: boolean) => {
      const c = m.get(k) ?? { own: 0, inh: 0 };
      if (own) c.own++;
      else c.inh++;
      m.set(k, c);
    };
    for (const g of app.games) {
      const all = app.launchSettings(g).filter((i) => i.kind === "all").map((i) => i.key);
      for (const [k] of g.env) if (!all.includes(k)) add(k, true);
      for (const k of all) add(k, false);
    }
    return m;
  });

  const recs = $derived(recommended(app.ov?.system, app.games.some((g) => g.src === "heroic")));

  /** Found automatically for options without a written description. */
  let auto = $state<Record<string, { text: string; from: string }>>({});
  $effect(() => {
    const keys = [...keysAll].filter((k) => !VARS[k] && !(k in auto));
    if (!keys.length) return;
    api.optionNotes(cols.map((c) => c.copy.dir), keys).then((n) => (auto = { ...auto, ...n, ...Object.fromEntries(keys.filter((k) => !n[k]).map((k) => [k, { text: "", from: "" }])) }), () => {});
  });

  /** Options not seen on an earlier visit: marked New. The first visit marks nothing. */
  const seenBefore = untrack(() => {
    try {
      return new Set<string>(JSON.parse(localStorage.getItem("pm.seenOptions") ?? "null") ?? []);
    } catch {
      return new Set<string>();
    }
  });
  const firstVisit = localStorage.getItem("pm.seenOptions") === null;
  $effect(() => {
    if (keysAll.size) localStorage.setItem("pm.seenOptions", JSON.stringify([...new Set([...seenBefore, ...keysAll])]));
  });

  const keysAll = $derived.by(() => {
    const keys = new Set<string>(ANY_BUILD);
    for (const c of cols) for (const o of c.copy.options) if (counts(c.copy, o.key)) keys.add(o.key);
    for (const k of gameCounts.keys()) keys.add(k);
    // an All games option always has its row, so it can be turned off
    for (const k of Object.keys(globals)) keys.add(k);
    return keys;
  });

  const rows = $derived.by<Row[]>(() => {
    return [...keysAll].sort().map((k) => {
      const i = VARS[k];
      const a = i ? null : auto[k]?.text ? auto[k] : null;
      return { key: k, cat: i?.cat ?? guessCat(k), d: i?.d ?? a?.text ?? null, v: i?.v ?? null, any: !!i?.any, games: (gameCounts.get(k)?.own ?? 0) + (gameCounts.get(k)?.inh ?? 0), own: gameCounts.get(k)?.own ?? 0, inh: gameCounts.get(k)?.inh ?? 0, from: a?.from ?? null, isNew: !firstVisit && !seenBefore.has(k) };
    });
  });

  let q = $state("");
  const savedShow = localStorage.getItem("pm.guideShow");
  let show = $state<"all" | "used" | "rec" | "on">(savedShow === "used" || savedShow === "rec" || savedShow === "on" ? savedShow : "all");
  $effect(() => localStorage.setItem("pm.guideShow", show));
  // The page is re-created when the build changes (keyed), so the starting value is enough.
  let only = $state(untrack(() => build) ?? "");
  let cat = $state<"" | Category>("");

  const supports = (c: Col, r: Row) => r.any || counts(c.copy, r.key) || !!builtinOf(c.copy, r.key);
  const onlyCol = $derived(cols.find((c) => c.name === only));

  const shown = $derived.by(() => {
    const s = q.trim().toLowerCase();
    return rows.filter(
      (r) =>
        (!s || r.key.toLowerCase().includes(s) || (r.d ?? "").toLowerCase().includes(s)) &&
        (show === "all" || (show === "used" ? r.games > 0 : show === "on" ? !!globals[r.key] : recs.has(r.key) && cols.some((c) => supports(c, r)))) &&
        (!cat || r.cat === cat) &&
        (!onlyCol || supports(onlyCol, r)),
    );
  });
  const recCount = $derived(rows.filter((r) => recs.has(r.key) && cols.some((c) => supports(c, r))).length);
  const pcText = $derived.by(() => {
    const sys = app.ov?.system;
    if (!sys) return "";
    const gpu = sys.gpus.map((g) => ({ amd: "AMD", nvidia: "NVIDIA", intel: "Intel" })[g]).join(" + ") || "unknown";
    return `${gpu} graphics · ${sys.wayland ? "Wayland" : "X11"} session · ntsync ${sys.ntsync ? "available" : "not available"}`;
  });
  const byCat = $derived(CATEGORIES.map((c) => ({ cat: c, rows: shown.filter((r) => r.cat === c) })).filter((x) => x.rows.length));

  /** A value to set without asking: the usual one, or 1. None when it needs a real value (a path…). */
  const PLACEHOLDER = /^(path|folder|uuid|path\.sf2|Section\.Key=value|name|[a-z]+\.dll)$/;
  const plainValue = (r: Row) => (r.v && !PLACEHOLDER.test(r.v) ? r.v : r.v ? null : "1");

  function useOnSelected(r: Row) {
    app.stageVar = { key: r.key, value: plainValue(r) ?? "1" };
    app.view = { name: "launch" };
  }

  const globals = $derived(app.ov?.settings.global_options ?? {});
  const buildOf = $derived(new Map(app.builds.map((b) => [b.dir, b])));
  /** Your games that would get it: their Proton is one Proton Manager can write and it reads the option. */
  function covered(r: Row) {
    let yes = 0;
    let no = 0;
    for (const g of app.games) {
      const b = buildOf.get(g.proton_dir);
      if (b && b.location !== "system" && (r.any || counts(b, r.key) || !!builtinOf(b, r.key))) yes++;
      else no++;
    }
    return { yes, no };
  }

  /**
   * Turn an option on or off for all games. A game holding the same value itself is the same thing
   * twice: its copy is removed, so the game follows All games (and loses it when it's turned off).
   * On, only games whose Proton gets the option lose their copy; off, every game with that value does.
   * A game with a different value of its own keeps it.
   */
  async function setGlobal(r: Row, on: boolean) {
    const old = globals[r.key]?.value;
    const value = on ? (old ?? plainValue(r) ?? "1") : null;
    app.busy = true;
    let ok = false;
    try {
      const n = await api.setGlobalOption(r.key, value, r.any);
      ok = true;
      const c = covered(r);
      if (on) {
        app.note(`${r.key}=${value} on for all games: written into ${n} build${n === 1 ? "" : "s"}; ${c.yes} of your games get it from their next launch`, "ok");
        app.flash(`${r.key} on for all games (${c.yes} now, and new ones)`);
      } else {
        app.note(`${r.key} off for all games`, "ok");
        app.flash(`${r.key} off for all games`);
      }
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
    }
    await app.refresh();
    if (ok) await syncGames(r.key, on ? value : (old ?? null), on);
  }

  type G = (typeof app.games)[number];
  const has = (g: G, k: string, v?: string) => g.env.some(([gk, gv]) => gk === k && (v === undefined || gv === v));
  /** Games holding the All games value themselves too, though their build already gives it to them. */
  const copies = (k: string) => {
    const v = globals[k]?.value;
    return v === undefined ? [] : app.games.filter((g) => has(g, k, v) && app.getsFromBuild(g, k));
  };
  /** Games that set it otherwise themselves (turned off for just them, or another value). */
  const overriding = (k: string) => {
    const v = globals[k]?.value;
    return v === undefined ? [] : app.games.filter((g) => g.env.some(([gk, gv]) => gk === k && gv !== v));
  };

  /** Make every game follow an All games option again: games that set it otherwise themselves go back
   * to the All games value, and copies of that value on games whose build already gives it are tidied away. */
  async function applyToAll(k: string) {
    const gs = [...overriding(k), ...copies(k)];
    if (!gs.length) return;
    const ok = await app.confirm(
      `${k}=${globals[k].value} for all games?`,
      (overriding(k).length ? `Undoes turning it off (or setting it otherwise) for ${overriding(k).map((g) => g.name).join(", ")}.` : "") +
        (copies(k).length ? ` Removes the copy set on ${copies(k).map((g) => g.name).join(", ")} themselves: their Proton gives it to them already.` : ""),
      "Apply to all",
    );
    if (!ok) return;
    const targets = gs.map((g) => ({ src: g.src, id: g.id }));
    if (!(await app.readyToWrite(targets))) return;
    app.busy = true;
    try {
      for (const g of gs) await api.applyLaunch([{ src: g.src, id: g.id }], { ...app.followAll(g, k), mangohud: null, gamemode: null });
      app.note(`${k}=${globals[k].value} applied to all games again (${gs.length} changed)`, "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
    }
    await app.reopenLaunchers();
    await app.refresh();
  }

  /**
   * Bring the games in line with an option turned on or off for all games. Games get it through their
   * Proton build. On: a copy of the same value set on a game whose build gives it is removed, so the game
   * follows All games. Off: every game holding that value loses it, and so does a game's own "off for
   * this game" (there's nothing to override any more).
   */
  async function syncGames(k: string, value: string | null, on: boolean) {
    if (value === null) return;
    const gets = (g: G) => app.builds.find((b) => b.dir === g.proton_dir)?.global?.[k] === value;
    const drop = app.games.filter((g) => (has(g, k, value) || (!on && has(g, k, offValue(value)))) && (!on || gets(g)));
    if (!drop.length) return;
    const tg = (gs: G[]) => gs.map((g) => ({ src: g.src, id: g.id }));
    const n = (gs: G[]) => `${gs.length} game${gs.length === 1 ? "" : "s"}`;
    if (!(await app.readyToWrite(tg(drop)))) {
      app.note(on ? `${k} is still set on ${n(drop)} themselves too: “Apply to all games” in Proton options tidies that.` : `${k} is still set on ${n(drop)}: remove it on Game settings.`, "bad");
      return;
    }
    app.busy = true;
    try {
      await api.applyLaunch(tg(drop), { set: [], remove: [k], mangohud: null, gamemode: null });
      app.note(on ? `Removed ${k} set on ${n(drop)} themselves: they get it from All games now` : `Removed ${k} from ${n(drop)}`, "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
    }
    await app.reopenLaunchers();
    await app.refresh();
  }
</script>

<div class="page">
  <div class="row">
    <div>
      <h1 class="title">Proton options</h1>
      <div class="small muted">Every option your Proton builds understand, found in their own scripts, and what it does. Switch one on under <em>All games</em> and every game whose Proton reads it gets it, including games you add later; a game’s own value still wins. To change only some games, select them on the Game settings page and use Launch settings.</div>
    </div>
  </div>

  {#if show === "rec"}
    <div class="card pad small recnote">
      <strong>Your PC:</strong> {pcText}.
      Try one on a few games first (select them on the Game settings page, then press <em>Use</em>), and switch it on under <em>All games</em> once you like it. Only options at least one of your builds understands are listed.
      {#if app.ov?.system.ntsync}NTSYNC is already used by Proton 10 and newer on its own; nothing to set.{/if}
    </div>
  {/if}

  <section class="card" aria-label="Proton options">
    <div class="card-head bar">
      <div class="seg" role="group" aria-label="Show">
        <button class:on={show === "all"} aria-pressed={show === "all"} onclick={() => (show = "all")}>All <span>{rows.length}</span></button>
        <button class:on={show === "rec"} aria-pressed={show === "rec"} onclick={() => (show = "rec")}>Recommended for your PC <span>{recCount}</span></button>
        <button class:on={show === "on"} aria-pressed={show === "on"} onclick={() => (show = "on")}>On for all games <span>{Object.keys(globals).length}</span></button>
        <button class:on={show === "used"} aria-pressed={show === "used"} onclick={() => (show = "used")}>Used by your games <span>{rows.filter((r) => r.games).length}</span></button>
      </div>
      <select class="field" bind:value={only} aria-label="Build">
        <option value="">Any build</option>
        {#each cols as c (c.name)}<option value={c.name}>Works with {c.short}</option>{/each}
      </select>
      <select class="field" bind:value={cat} aria-label="Category">
        <option value="">All categories</option>
        {#each CATEGORIES as c (c)}<option value={c}>{c}</option>{/each}
      </select>
      <span class="grow"></span>
      <label class="search">
        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><circle cx="7" cy="7" r="4.5" fill="none" stroke="currentColor" stroke-width="1.5" /><path d="M10.5 10.5 14 14" stroke="currentColor" stroke-width="1.5" /></svg>
        <span class="sr">Search settings</span>
        <input type="search" bind:value={q} placeholder="Search names and descriptions" spellcheck="false" />
      </label>
    </div>

    <div class="scroll-x">
      <table class="t">
        <colgroup>
          <col style="width:250px" />
          <col />
          {#each cols as c (c.name)}<col style="width:84px" />{/each}
          <col style="width:96px" />
          <col style="width:84px" />
          <col style="width:72px" />
        </colgroup>
        <thead><tr>
          <th scope="col">Setting</th>
          <th scope="col">What it does</th>
          {#each cols as c (c.name)}<th scope="col" class="c" class:hl={c.name === only} title={c.copy.display_name}>{c.short}</th>{/each}
          <th scope="col" class="c" title="On for every game whose Proton reads it, including games you add later">All games</th>
          <th scope="col" class="c">Your games</th>
          <th scope="col"><span class="sr">Actions</span></th>
        </tr></thead>
        {#each byCat as g (g.cat)}
          <tbody>
            <tr class="cat"><th scope="rowgroup" colspan={cols.length + 5}>{g.cat} <span class="muted">{g.rows.length}</span></th></tr>
            {#each g.rows as r (r.key)}
              <tr>
                <th scope="row" class="k">
                  <span class="mono kname">{r.key}</span>
                  {#if r.isNew}<span class="pill info newb" title="A build you have started reading this since your last visit">New</span>{/if}
                  {#if r.v}<span class="small muted">= <span class="mono">{r.v}</span></span>{/if}
                </th>
                <td class="d">
                  {#if r.d}{r.d}{#if r.from}<span class="small muted"> (From {r.from}.)</span>{/if}{:else}<span class="muted">No description yet. The build's scripts read it.</span>{/if}
                  {#if r.any}<span class="small muted"> Works with any build.</span>{/if}
                  {#if recs.has(r.key)}<div class="why"><span class="pill ok">For your PC</span> {recs.get(r.key)}</div>{/if}
                </td>
                {#each cols as c (c.name)}
                  {@const bi = builtinOf(c.copy, r.key)}
                  <td class="c" class:hl={c.name === only}>
                    {#if bi}<span class="mono def" title={`${c.copy.display_name} sets it to ${bi.values.join(" or ")} unless you do`}>{bi.values[0]}{bi.values.length > 1 ? "…" : ""}</span>
                    {:else if supports(c, r)}<span class="yes" title={`${c.copy.display_name} reads it`}>✓</span>
                    {:else}<span class="no" title={`${c.copy.display_name} doesn't read it`}>—</span>{/if}
                  </td>
                {/each}
                <td class="c">
                  {#if plainValue(r) !== null || globals[r.key]}
                    {@const c = covered(r)}
                    <input class="switch sm" type="checkbox" checked={!!globals[r.key]} disabled={app.busy}
                      aria-label={`${r.key} on for all games`}
                      title={globals[r.key]
                        ? `On for all games as ${r.key}=${globals[r.key].value}: ${c.yes} of your games get it${c.no ? `; ${c.no} run a Proton that can’t take it` : ""}. A game’s own value still wins.`
                        : `Turn on for every game whose Proton reads it (${c.yes} of your games now), and games you add later`}
                      onchange={(e) => setGlobal(r, e.currentTarget.checked)} />
                    {#if globals[r.key]}
                      {@const miss = copies(r.key)}
                      {@const ovr = overriding(r.key)}
                      <div class="tiny muted">{c.yes} game{c.yes === 1 ? "" : "s"}</div>
                      {#if ovr.length}<div class="tiny warnt" title={ovr.map((g) => `${g.name}: ${r.key}=${g.env.find(([k]) => k === r.key)?.[1] || '""'}`).join("\n")}>{ovr.length} set otherwise</div>{/if}
                      {#if miss.length || ovr.length}<button class="btn sm soft addsteam" disabled={app.busy}
                        title={[miss.length ? `Set on the game too, though its Proton gives it already: ${miss.map((g) => g.name).join(", ")}` : "", ovr.length ? `Set otherwise: ${ovr.map((g) => g.name).join(", ")}` : ""].filter(Boolean).join("\n")}
                        onclick={() => applyToAll(r.key)}>Apply to {miss.length + ovr.length} game{miss.length + ovr.length === 1 ? "" : "s"}</button>{/if}
                    {/if}
                  {:else}<span class="no" title="Needs a value of its own: set it per game">—</span>{/if}
                </td>
                <td class="c">{#if r.games}<span class="pill info" title={`${r.own} set on the game itself${r.inh ? `, ${r.inh} from All games (*)` : ""}`}>{r.games}{#if r.inh}<span class="star">*</span>{/if}</span>{:else}<span class="no">—</span>{/if}</td>
                <td><button class="btn sm" disabled={!app.selected.size} title={app.selected.size ? `Add it to the ${app.selected.size} selected game${app.selected.size === 1 ? "" : "s"}` : "Select games on the Game settings page first"} onclick={() => useOnSelected(r)}>Use</button></td>
              </tr>
            {/each}
          </tbody>
        {:else}
          <tbody><tr><td colspan={cols.length + 4} class="muted" style="text-align:center;height:80px">No settings match.</td></tr></tbody>
        {/each}
      </table>
    </div>
    <div class="card-foot small muted">
      ✓ the build reads it · <span class="mono">1</span> the build sets this value itself unless you set your own · — the build ignores it.
      <span class="star">*</span> {ALL_GAMES_NOTE}
      Settings marked “works with any build” are read by DXVK, VKD3D, Wine or a Vulkan layer.
    </div>
  </section>
</div>

<style>
  .why { margin-top: 4px; font-size: 12.5px; color: inherit; }
  .why .pill { margin-right: 4px; }
  .recnote { margin-bottom: 12px; line-height: 1.5; }
  .tiny { font-size: 11px; margin-top: 2px; }
  .warnt { color: var(--warn); }
  .addsteam { margin-top: 4px; font-size: 11px; padding: 2px 6px; white-space: nowrap; }
  .star { color: var(--accent); font-weight: 700; margin-left: 1px; }
  .page { max-width: 1440px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 20px; }
  .title { font-family: var(--display); font-size: 20px; font-weight: 600; }
  .card { overflow: hidden; }
  .bar { gap: 10px; }
  .bar select.field { width: auto; }
  .search { display: inline-flex; align-items: center; gap: 6px; height: 34px; padding: 0 10px; border: 1px solid var(--field); border-radius: 8px; color: var(--muted); width: 280px; max-width: 100%; }
  .search input { border: 0; outline: 0; background: transparent; flex: 1; min-width: 0; font: inherit; color: var(--ink); }
  .search:focus-within { outline: 2px solid var(--accent); outline-offset: 1px; }
  table { table-layout: fixed; min-width: 900px; }
  .t td, .t th { height: auto; padding-top: 10px; padding-bottom: 10px; vertical-align: top; }
  .t thead th { vertical-align: middle; }
  .k { display: table-cell; }
  .kname { display: block; font-weight: 600; word-break: break-all; }
  .d { line-height: 1.45; font-size: 13px; }
  .cat th { background: #f6f7f9; font-weight: 600; font-size: 12px; letter-spacing: 0.03em; text-transform: uppercase; color: var(--muted); padding-top: 8px; padding-bottom: 8px; }
  .yes { color: var(--ok); font-weight: 600; }
  .no { color: var(--faint); }
  .def { background: var(--ok-soft); color: var(--ok); padding: 1px 6px; border-radius: 5px; }
  .hl { background: #f5f7ff; }
  .newb { margin-left: 6px; font-size: 10.5px; padding: 1px 6px; }
</style>
