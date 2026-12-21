// A game's own MangoHud frame rate limit, kept in its MANGOHUD_CONFIG variable. MangoHud reads
// only that variable once it is set, unless its first option is read_cfg: then MangoHud.conf (the
// Goverlay settings, with the global limit) is read first and the variable's options win over it.

export const FPS_VAR = "MANGOHUD_CONFIG";

function items(v: string): string[] {
  return v.split(",").map((s) => s.trim()).filter(Boolean);
}

/** The game's own limit (0: unlimited), or null when it follows MangoHud.conf. */
export function capOf(env: [string, string][]): number | null {
  const v = env.find(([k]) => k === FPS_VAR)?.[1];
  if (v === undefined) return null;
  const it = items(v).find((s) => /^fps_limit\s*=/.test(s));
  if (!it) return null;
  const n = Number(it.split("=")[1].trim());
  return Number.isFinite(n) && n >= 0 ? Math.round(n) : null;
}

/** The variable's new value with `cap` set (null: the game's own limit removed), or null to remove
 * the variable. Other MangoHud options a game sets are kept. */
export function withCap(current: string | undefined, cap: number | null): string | null {
  const rest = items(current ?? "").filter((s) => !/^fps_limit\s*=/.test(s));
  const fresh = current === undefined;
  if (cap !== null) rest.push(`fps_limit=${cap}`);
  if (fresh && cap !== null) rest.unshift("read_cfg");
  // only what this app added (read_cfg) is left: the variable goes
  if (!rest.length || (rest.length === 1 && rest[0] === "read_cfg")) return null;
  return rest.join(",");
}

/** How a limit reads in the table. */
export function capLabel(n: number): string {
  return n === 0 ? "Unlimited" : String(n);
}
