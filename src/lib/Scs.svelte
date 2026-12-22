<script lang="ts">
  // SCSKiller's verdict on a game as a small tag, with its reason on hover; `full` adds the reason
  // as text (the game's settings).
  import type { ScsStatus } from "./api";

  let { status, overlay = false, full = false }: { status?: ScsStatus; overlay?: boolean; full?: boolean } = $props();

  const LABELS = { compiled: "Shaders compiled", ready: "Shaders to compile", compiling: "Compiling shaders", recording: "Needs recording", unsupported: "Not supported by SCSKiller" } as const;
  const when = $derived.by(() => {
    if (!status?.compiled_at) return "";
    const d = new Date(status.compiled_at);
    return isNaN(d.getTime()) ? "" : d.toLocaleDateString(undefined, { day: "numeric", month: "short" });
  });
  const reason = $derived(status ? status.reason.charAt(0).toUpperCase() + status.reason.slice(1) : "");
  const tip = $derived.by(() => {
    if (!status) return "";
    const head =
      status.state === "compiled"
        ? `SCSKiller compiled this game's shaders${when ? ` on ${when}` : ""}`
        : status.state === "ready"
          ? "SCSKiller is ready to compile this game's shaders"
          : status.state === "compiling"
            ? "SCSKiller is compiling this game's shaders now"
          : status.state === "recording"
            ? "SCSKiller needs a recording of this game first"
            : "SCSKiller cannot compile this game's shaders";
    return reason ? `${head}. ${reason}.` : `${head}.`;
  });
</script>

{#if status}
  {#if full}
    <p class="small"><span class="scs {status.state}">{LABELS[status.state]}</span> <span class="muted">{tip}</span></p>
  {:else}
    <span class="scs {status.state}" class:overlay title={tip} aria-label={tip}>{status.state === "compiled" ? "Shaders ✓" : LABELS[status.state]}</span>
  {/if}
{/if}

<style>
  .scs { display: inline-block; font-size: 10.5px; font-weight: 600; padding: 2px 7px; border-radius: 6px; white-space: nowrap; }
  .overlay { position: absolute; right: 8px; top: 32px; }
  .compiled { background: rgba(29, 107, 72, 0.9); color: #fff; }
  .ready { background: #2f6fb3; color: #fff; }
  .compiling { background: #6a4fb3; color: #fff; }
  .recording { background: #c98a10; color: #fff; }
  .unsupported { background: rgba(23, 26, 33, 0.55); color: #fff; }
</style>
