<script lang="ts">
  // A game's ProtonDB rating as a small coloured tag, with the details on hover.
  import type { Rating } from "./api";

  let { rating, overlay = false }: { rating?: Rating; overlay?: boolean } = $props();

  const NAMES: Record<string, string> = { platinum: "Platinum", gold: "Gold", silver: "Silver", bronze: "Bronze", borked: "Borked", pending: "Pending" };
  const name = (t: string) => NAMES[t] ?? t.charAt(0).toUpperCase() + t.slice(1);
  const tip = $derived.by(() => {
    if (!rating) return "";
    if (!rating.tier) return rating.appid ? "No ProtonDB reports for this game yet" : "Not listed on ProtonDB, which covers only games sold on Steam";
    let s = `ProtonDB: ${name(rating.tier)}`;
    if (rating.trending && rating.trending !== rating.tier) s += `, trending ${name(rating.trending)}`;
    if (rating.total) s += ` (${rating.total} report${rating.total === 1 ? "" : "s"}${rating.confidence ? `, ${rating.confidence} confidence` : ""})`;
    return s;
  });
</script>

{#if rating?.tier}
  <span class="pdb {rating.tier}" class:overlay title={tip} aria-label={tip}>{name(rating.tier)}</span>
{:else if rating}
  <span class="pdb none" class:overlay title={tip} aria-label={tip}>No rating</span>
{/if}

<style>
  .pdb { display: inline-block; font-size: 10.5px; font-weight: 600; padding: 2px 7px; border-radius: 6px; white-space: nowrap; background: #6b7280; color: #fff; }
  .overlay { position: absolute; right: 8px; top: 8px; }
  .platinum { background: #b4c7dc; color: #1d2633; }
  .gold { background: #cfb53b; color: #2b2410; }
  .silver { background: #a6a6a6; color: #1f1f1f; }
  .bronze { background: #cd7f32; color: #fff; }
  .none { background: rgba(23, 26, 33, 0.55); color: #fff; }
  .borked { background: #d93a3a; color: #fff; }
</style>
