<!--
  The open list of every <select> in the app, drawn in the app's theme. WebKitGTK draws a select's
  list with the GTK theme, which ignores ours, so this stops that list from opening and shows its own
  instead. The <select> stays the real control: picking an item sets its value and sends the usual
  input and change events, so bind:value and onchange work as before, and the arrow keys still
  change a closed select directly. Mounted once, in the root layout.
-->
<script lang="ts">
  import { onMount, tick } from "svelte";

  type Item = { value: string; label: string; disabled: boolean; group: string };

  let sel = $state<HTMLSelectElement | null>(null);
  let items = $state<Item[]>([]);
  let active = $state(-1);
  let pop = $state<HTMLDivElement>();
  let place = $state("");
  let typed = "";
  let typedAt = 0;

  const usable = (s: EventTarget | null): s is HTMLSelectElement =>
    s instanceof HTMLSelectElement && !s.disabled && !s.multiple && s.size <= 1;

  async function open(s: HTMLSelectElement) {
    sel = s;
    items = [...s.options].map((o) => {
      const g = o.parentElement instanceof HTMLOptGroupElement ? o.parentElement : null;
      return { value: o.value, label: o.label || o.text, disabled: o.disabled || !!g?.disabled, group: g?.label ?? "" };
    });
    active = s.selectedIndex;
    const r = s.getBoundingClientRect();
    const below = window.innerHeight - r.bottom - 8;
    const above = r.top - 8;
    const up = below < 220 && above > below;
    const maxH = Math.max(120, Math.min(360, up ? above : below));
    const width = Math.max(r.width, 160);
    const left = Math.min(r.left, window.innerWidth - width - 8);
    place = `left:${Math.max(8, left)}px;min-width:${width}px;max-width:${Math.max(width, 480)}px;max-height:${maxH}px;` + (up ? `bottom:${window.innerHeight - r.top + 4}px;` : `top:${r.bottom + 4}px;`);
    // inside a modal <dialog> the list must live in the dialog, or the dialog makes it unclickable
    const host = s.closest("dialog[open]") ?? document.body;
    if (pop && pop.parentElement !== host) host.appendChild(pop);
    await tick();
    pop?.showPopover();
    pop?.focus();
    pop?.querySelector(".on")?.scrollIntoView({ block: "nearest" });
  }

  function close(refocus = true) {
    if (pop?.matches(":popover-open")) pop.hidePopover();
    const s = sel;
    sel = null;
    if (refocus) s?.focus({ preventScroll: true });
  }

  function choose(i: number) {
    const s = sel;
    const it = items[i];
    if (!s || !it || it.disabled) return;
    if (s.selectedIndex !== i) {
      s.selectedIndex = i;
      s.dispatchEvent(new Event("input", { bubbles: true }));
      s.dispatchEvent(new Event("change", { bubbles: true }));
    }
    close();
  }

  function step(from: number, by: number) {
    for (let i = from + by; i >= 0 && i < items.length; i += by) if (!items[i].disabled) return i;
    return from;
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "ArrowDown") active = step(active, 1);
    else if (e.key === "ArrowUp") active = step(active, -1);
    else if (e.key === "Home") active = step(-1, 1);
    else if (e.key === "End") active = step(items.length, -1);
    else if (e.key === "PageDown") for (let n = 0; n < 8; n++) active = step(active, 1);
    else if (e.key === "PageUp") for (let n = 0; n < 8; n++) active = step(active, -1);
    else if (e.key === "Enter" || e.key === " ") choose(active);
    else if (e.key === "Escape") close();
    else if (e.key === "Tab") { close(); return; }
    else if (e.key.length === 1 && !e.ctrlKey && !e.altKey && !e.metaKey) {
      // type to jump to an item
      const now = Date.now();
      typed = (now - typedAt < 700 ? typed : "") + e.key.toLowerCase();
      typedAt = now;
      const i = items.findIndex((it) => !it.disabled && it.label.toLowerCase().startsWith(typed));
      if (i >= 0) active = i;
    } else return;
    e.preventDefault();
    e.stopPropagation();
    tick().then(() => pop?.querySelector(".act")?.scrollIntoView({ block: "nearest" }));
  }

  onMount(() => {
    const down = (e: MouseEvent) => {
      if (e.button !== 0) return;
      const t = e.target;
      if (usable(t)) {
        e.preventDefault();
        if (sel === t) close();
        else {
          t.focus({ preventScroll: true });
          void open(t);
        }
      } else if (sel && pop && !pop.contains(t as Node)) close(false);
    };
    const key = (e: KeyboardEvent) => {
      const t = e.target;
      if (!usable(t) || sel) return;
      if (e.key === " " || e.key === "Enter" || e.key === "F4" || (e.altKey && (e.key === "ArrowDown" || e.key === "ArrowUp"))) {
        e.preventDefault();
        void open(t);
      }
    };
    const away = () => sel && close(false);
    const scrolled = (e: Event) => sel && pop && !pop.contains(e.target as Node) && close(false);
    document.addEventListener("mousedown", down, true);
    document.addEventListener("keydown", key, true);
    window.addEventListener("resize", away);
    window.addEventListener("blur", away);
    document.addEventListener("scroll", scrolled, true);
    return () => {
      document.removeEventListener("mousedown", down, true);
      document.removeEventListener("keydown", key, true);
      window.removeEventListener("resize", away);
      window.removeEventListener("blur", away);
      document.removeEventListener("scroll", scrolled, true);
    };
  });
</script>

<div bind:this={pop} popover="manual" class="menu" role="listbox" tabindex="-1" aria-label={sel?.getAttribute("aria-label") ?? undefined} style={place} onkeydown={onKey}>
  {#if sel}
    {#each items as it, i (i)}
      {#if it.group && it.group !== items[i - 1]?.group}<div class="grp" role="presentation">{it.group}</div>{/if}
      <div
        class="opt"
        class:on={i === sel.selectedIndex}
        class:act={i === active}
        class:dis={it.disabled}
        role="option"
        aria-selected={i === sel.selectedIndex}
        aria-disabled={it.disabled}
        tabindex="-1"
        onmouseenter={() => !it.disabled && (active = i)}
        onclick={() => choose(i)}
        onkeydown={() => {}}
      >
        <span class="lbl">{it.label}</span>
        {#if i === sel.selectedIndex}<svg class="tick" viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5" /></svg>{/if}
      </div>
    {/each}
  {/if}
</div>

<style>
  .menu {
    position: fixed; inset: auto; margin: 0; padding: 4px; overflow-y: auto; box-sizing: border-box;
    background: var(--panel); color: var(--ink); border: 1px solid var(--line); border-radius: var(--r-field);
    box-shadow: var(--elev-2); font: inherit; font-size: 13px; outline: none;
  }
  .opt { display: flex; align-items: center; gap: 10px; min-height: 30px; padding: 4px 8px 4px 10px; border-radius: calc(var(--r-field) - 3px); cursor: pointer; white-space: nowrap; }
  .opt.act { background: var(--nav-hover); }
  .opt.on { color: var(--accent-ink); font-weight: 500; }
  .opt.on.act { background: var(--sel-hover); }
  .opt.dis { color: var(--faint); cursor: default; }
  .lbl { flex: 1; overflow: hidden; text-overflow: ellipsis; }
  .tick { width: 15px; height: 15px; flex: none; fill: none; stroke: var(--accent); stroke-width: 2.4; stroke-linecap: round; stroke-linejoin: round; }
  .grp { padding: 8px 10px 4px; font-size: 11px; font-weight: 600; letter-spacing: 0.04em; text-transform: uppercase; color: var(--muted); }
</style>
