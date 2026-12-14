<script lang="ts">
  import { untrack } from "svelte";
  import type { Build } from "./api";
  import { app } from "./state.svelte";
  import { ANY_BUILD, CATEGORIES, VARS, guessCat, recommended, type Category } from "./vars";

  let { build }: { build?: string } = $props();

  interface Col { name: string; short: string; copy: Build }
  interface Row { key: string; cat: Category; d: string | null; v: string | null; any: boolean; games: number }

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

  const gameCounts = $derived.by(() => {
    const m = new Map<string, number>();
    for (const g of app.games) for (const [k] of g.env) m.set(k, (m.get(k) ?? 0) + 1);
    return m;
  });

  const recs = $derived(recommended(app.ov?.system, app.games.some((g) => g.src === "heroic")));

  const rows = $derived.by<Row[]>(() => {
    const keys = new Set<string>(ANY_BUILD);
    for (const c of cols) for (const o of c.copy.options) if (counts(c.copy, o.key)) keys.add(o.key);
    for (const k of gameCounts.keys()) keys.add(k);
    return [...keys].sort().map((k) => {
      const i = VARS[k];
      return { key: k, cat: i?.cat ?? guessCat(k), d: i?.d ?? null, v: i?.v ?? null, any: !!i?.any, games: gameCounts.get(k) ?? 0 };
    });
  });

  let q = $state("");
  const savedShow = localStorage.getItem("pm.guideShow");
  let show = $state<"all" | "used" | "rec">(savedShow === "used" || savedShow === "rec" ? savedShow : "all");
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
        (show === "all" || (show === "used" ? r.games > 0 : recs.has(r.key) && cols.some((c) => supports(c, r)))) &&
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

  function useOnSelected(r: Row) {
    app.stageVar = { key: r.key, value: r.v && !/^(path|folder|uuid|path\.sf2)$/.test(r.v) ? r.v : "1" };
    app.view = { name: "launch" };
  }
</script>

<div class="page">
  <div class="row">
    <div>
      <h1 class="title">Proton options</h1>
      <div class="small muted">Every option your Proton builds understand, found in their own scripts, and what it does. Set them per game with Launch settings on the Games page, or for a whole build in its defaults.</div>
    </div>
  </div>

  {#if show === "rec"}
    <div class="card pad small recnote">
      <strong>Your PC:</strong> {pcText}.
      These are worth trying per game, not turning on everywhere: select the games on the Games page, then press <em>Use</em>. Only options at least one of your builds understands are listed.
      {#if app.ov?.system.ntsync}NTSYNC is already used by Proton 10 and newer on its own; nothing to set.{/if}
    </div>
  {/if}

  <section class="card" aria-label="Proton options">
    <div class="card-head bar">
      <div class="seg" role="group" aria-label="Show">
        <button class:on={show === "all"} aria-pressed={show === "all"} onclick={() => (show = "all")}>All <span>{rows.length}</span></button>
        <button class:on={show === "rec"} aria-pressed={show === "rec"} onclick={() => (show = "rec")}>Recommended for your PC <span>{recCount}</span></button>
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
          <col style="width:300px" />
          <col />
          {#each cols as c (c.name)}<col style="width:84px" />{/each}
          <col style="width:84px" />
          <col style="width:96px" />
        </colgroup>
        <thead><tr>
          <th scope="col">Setting</th>
          <th scope="col">What it does</th>
          {#each cols as c (c.name)}<th scope="col" class="c" class:hl={c.name === only} title={c.copy.display_name}>{c.short}</th>{/each}
          <th scope="col" class="c">Your games</th>
          <th scope="col"><span class="sr">Actions</span></th>
        </tr></thead>
        {#each byCat as g (g.cat)}
          <tbody>
            <tr class="cat"><th scope="rowgroup" colspan={cols.length + 4}>{g.cat} <span class="muted">{g.rows.length}</span></th></tr>
            {#each g.rows as r (r.key)}
              <tr>
                <th scope="row" class="k">
                  <span class="mono kname">{r.key}</span>
                  {#if r.v}<span class="small muted">= <span class="mono">{r.v}</span></span>{/if}
                </th>
                <td class="d">
                  {#if r.d}{r.d}{:else}<span class="muted">No description yet. The build's scripts read it.</span>{/if}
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
                <td class="c">{#if r.games}<span class="pill info">{r.games}</span>{:else}<span class="no">—</span>{/if}</td>
                <td><button class="btn sm" disabled={!app.selected.size} title={app.selected.size ? `Add it to the ${app.selected.size} selected game${app.selected.size === 1 ? "" : "s"}` : "Select games on the Games page first"} onclick={() => useOnSelected(r)}>Use</button></td>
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
      Settings marked “works with any build” are read by DXVK, VKD3D, Wine or a Vulkan layer.
    </div>
  </section>
</div>

<style>
  .why { margin-top: 4px; font-size: 12.5px; color: inherit; }
  .why .pill { margin-right: 4px; }
  .recnote { margin-bottom: 12px; line-height: 1.5; }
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
</style>
