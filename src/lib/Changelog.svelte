<script lang="ts">
  // A release's notes in a dialog in the app, rendered from GitHub's markdown.
  import type { ReleaseInfo } from "./api";
  import { markdown } from "./markdown";

  let { release, title, onclose }: { release: ReleaseInfo | null; title: string; onclose: () => void } = $props();
  let dialog = $state<HTMLDialogElement>();
  const html = $derived(release?.notes.trim() ? markdown(release.notes) : "");

  $effect(() => {
    if (release && dialog && !dialog.open) dialog.showModal();
    if (!release && dialog?.open) dialog.close();
  });

  const date = (s: string) => (s ? new Date(s).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" }) : "");
</script>

<dialog bind:this={dialog} oncancel={(e) => { e.preventDefault(); onclose(); }} onclose={onclose} aria-labelledby="cl-h">
  {#if release}
    <header>
      <div class="col" style="gap:2px">
        <h2 id="cl-h">{release.tag}</h2>
        <span class="small muted">{[title, release.name && !release.name.includes(release.tag) ? release.name : "", date(release.published)].filter(Boolean).join(" · ")}</span>
      </div>
      <button class="btn sm" onclick={onclose} aria-label="Close">✕</button>
    </header>
    <div class="notes">
      {#if html}{@html html}{:else}<p class="muted">This release has no notes.</p>{/if}
    </div>
    <footer>
      <button class="btn primary" onclick={onclose}>Close</button>
    </footer>
  {/if}
</dialog>

<style>
  dialog { border: 1px solid var(--line); border-radius: var(--r-card); padding: 0; width: min(760px, 92vw); max-height: 84vh; box-shadow: var(--elev-3); }
  dialog[open] { display: flex; flex-direction: column; }
  header { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; padding: 18px 22px 12px; border-bottom: 1px solid var(--line-soft); }
  h2 { margin: 0; font-size: 17px; }
  footer { display: flex; justify-content: flex-end; gap: 8px; padding: 12px 22px; border-top: 1px solid var(--line-soft); }
  .notes { overflow-y: auto; padding: 6px 22px 16px; line-height: 1.5; font-size: 13.5px; overflow-wrap: anywhere; }
  .notes :global(h3) { font-size: 15px; margin: 16px 0 6px; }
  .notes :global(h4), .notes :global(h5), .notes :global(h6) { font-size: 14px; margin: 14px 0 4px; }
  .notes :global(ul), .notes :global(ol) { margin: 4px 0 8px; padding-left: 22px; }
  .notes :global(li) { margin: 2px 0; }
  .notes :global(li.sub) { margin-left: 20px; }
  .notes :global(p) { margin: 6px 0; }
  .notes :global(code) { font-family: var(--mono, monospace); font-size: 12px; background: var(--code); border-radius: 4px; padding: 1px 4px; }
  .notes :global(pre) { font-family: var(--mono, monospace); font-size: 12px; background: var(--code); border-radius: 8px; padding: 10px 12px; overflow-x: auto; white-space: pre; }
  .notes :global(blockquote) { margin: 8px 0; padding: 4px 12px; border-left: 3px solid var(--line); color: var(--muted, #667); }
  .notes :global(blockquote.alert) { border-radius: 0 8px 8px 0; color: inherit; }
  .notes :global(blockquote.alert > strong) { display: block; margin-top: 4px; font-size: 12.5px; }
  .notes :global(blockquote.note), .notes :global(blockquote.tip) { border-left-color: var(--note-line); background: var(--note-soft); }
  .notes :global(blockquote.important) { border-left-color: var(--imp-line); background: var(--imp-soft); }
  .notes :global(blockquote.important > strong) { color: var(--imp-ink); }
  .notes :global(blockquote.warning), .notes :global(blockquote.caution) { border-left-color: var(--caut-line); background: var(--caut-soft); }
  .notes :global(blockquote.warning > strong), .notes :global(blockquote.caution > strong) { color: var(--caut-ink); }
  .notes :global(hr) { border: 0; border-top: 1px solid var(--line-soft); margin: 12px 0; }
  .notes :global(.ref) { font-weight: 500; }
</style>
