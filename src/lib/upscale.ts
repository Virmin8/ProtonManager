// What a game's upscalers mean on this PC: short labels for the Games list, and whether
// OptiScaler is worth turning on (and why).
import type { Build, Found, SystemInfo } from "./api";

/** "310.2.1.0" -> "310.2.1"; empty when unknown. */
export function shortVer(v: string | null | undefined): string {
  if (!v) return "";
  return v.replace(/(\.0)+$/, "");
}

/** DLSS 310.x and newer is DLSS 4 (the transformer model). */
function dlssName(v: string | null): string {
  const major = Number((v ?? "").split(".")[0]);
  return major >= 310 ? "DLSS 4" : major >= 3 ? "DLSS 3" : major >= 2 ? "DLSS 2" : "DLSS";
}

export interface Chip {
  text: string;
  title: string;
  kind: "dlss" | "fsr" | "xess";
  /** What an updater turned on for this game replaces it with. */
  up?: Target;
}

/** The parts of a game's upscaling that updaters can replace. */
export type Part = "dlss" | "dlss_rr" | "dlss_fg" | "fsr" | "fsr_fg" | "fsr_rr" | "xess" | "xess_fg";
export interface Target {
  to: string;
  /** The launch option doing it. */
  via: string;
}
export type Plan = Partial<Record<Part, Target>>;

/** A chip's hover text: what the game ships, then what it gets instead. */
function hover(what: string, ships: string, note: string, up: Target | undefined): string {
  return [`${what}`, `Ships: ${ships}`, up ? `Upgrades to: ${up.to} (${up.via})` : "", note].filter(Boolean).join("\n");
}
function withUp(c: Omit<Chip, "up">, ships: string, note: string, up: Target | undefined): Chip {
  return { ...c, title: hover(c.title, ships, note, up), up };
}

/**
 * What the updaters turned on for a game (its own launch options over the build's defaults) put in
 * place of what it ships. Wineland has one switch for everything the GPU can use; GE and CachyOS
 * have one per part.
 */
export function upgradePlan(f: Found | undefined, build: Build | undefined, env: Record<string, string>, sys: SystemInfo | undefined): Plan {
  const cat = build?.upgrades;
  if (!f || !cat) return {};
  const parts = cat.parts;
  const plan: Plan = {};
  const set = (k: Part, to: string | undefined, via: string) => {
    if (to) plan[k] = { to, via };
  };
  // a version the updater installs, unless the game already ships it
  const newer = (v: string | undefined, shipped: string | null | undefined) => (v && shortVer(v) !== shortVer(shipped) ? shortVer(v) : undefined);
  const on = (k: string) => env[k] !== undefined && env[k] !== "" && env[k] !== "0";
  const opti = on("PROTON_USE_OPTISCALER");
  const mlfg = on("PROTON_MLFG_UPGRADE");
  const amd = !!sys?.gpus.includes("amd");
  const nvidia = !!sys?.gpus.includes("nvidia");
  const fsrFile = f.fsr?.file ?? "";
  const fsr4 = parts.fsr4 ? `FSR 4 (${parts.fsr4})` : "FSR 4";
  if (cat.kind === "all") {
    const all = env.PROTON_UPSCALER_UPGRADE === "1";
    if (!all && !opti) return {};
    const via = all ? "PROTON_UPSCALER_UPGRADE" : "PROTON_USE_OPTISCALER";
    // AMD's FSR 4 provider: needed by both the upgrade and OptiScaler
    if (amd) {
      if (opti) {
        const t = `${fsr4} through OptiScaler`;
        if (f.fsr) set("fsr", t, "PROTON_USE_OPTISCALER");
        if (f.dlss !== null) set("dlss", t, "PROTON_USE_OPTISCALER");
        if (f.xess !== null) set("xess", t, "PROTON_USE_OPTISCALER");
      } else if (f.fsr?.upgradable) {
        const dll = newer(fsrFile === "amd_fidelityfx_dx12.dll" ? parts.ffx_dx12 : fsrFile.startsWith("amd_fidelityfx_upscaler") ? parts.ffx_upscaler : undefined, f.fsr.version);
        // frame generation inside the same DLL has no chip of its own
        const ml = mlfg && !f.fsr_fg ? " and ML frame generation" : "";
        set("fsr", `${fsr4}${dll ? `, FidelityFX DLL ${dll}` : ""}${ml}`, ml ? `${via} + PROTON_MLFG_UPGRADE` : via);
      }
      if (!opti && (f.fsr_fg_version || f.fsr?.upgradable)) {
        if (mlfg) set("fsr_fg", "ML frame generation", "PROTON_MLFG_UPGRADE");
        else if (newer(parts.ffx_fg, f.fsr_fg_version)) set("fsr_fg", `FidelityFX ${newer(parts.ffx_fg, f.fsr_fg_version)}`, via);
      }
      if (opti && mlfg && (f.fsr_fg || f.dlss_fg || f.xess_fg)) set("fsr_fg", "ML frame generation through OptiScaler", "PROTON_MLFG_UPGRADE");
      if (!opti && f.fsr_rr && newer(parts.ffx_rr, f.fsr_rr)) set("fsr_rr", `FidelityFX ${newer(parts.ffx_rr, f.fsr_rr)}`, via);
    }
    // With OptiScaler on, Wineland only sets up the FSR 4 provider
    if (all && !opti) {
      if (f.xess !== null) set("xess", newer(parts.xess, f.xess), via);
      if (f.xess_fg) set("xess_fg", newer(parts.xess_fg, f.xess_fg_version), via);
      if (nvidia) {
        if (f.dlss !== null) set("dlss", newer(parts.dlss, f.dlss), via);
        if (f.dlss_rr) set("dlss_rr", newer(parts.dlss_rr, f.dlss_rr_version), via);
        if (f.dlss_fg) set("dlss_fg", newer(parts.dlss_fg, f.dlss_fg_version), via);
      }
    }
    return plan;
  }
  // GE / CachyOS: a switch per part; OptiScaler turns on the DLSS, XeSS, FSR 4 and FFX 3 ones. A
  // value other than 1 asks for that version.
  const ask = (k: string, part: string | undefined): [string | undefined, string] | null => {
    if (on(k)) return [env[k] !== "1" ? env[k] : part, k];
    if (opti && ["PROTON_DLSS_UPGRADE", "PROTON_XESS_UPGRADE", "PROTON_FSR4_UPGRADE", "PROTON_FFX3_UPGRADE"].includes(k)) return [part, "PROTON_USE_OPTISCALER"];
    return null;
  };
  const put = (k: Part, a: [string | undefined, string] | null, shipped: string | null | undefined, fmt = (v: string) => v) => {
    const v = newer(a?.[0], shipped);
    if (a && v) set(k, fmt(v), a[1]);
  };
  if (f.dlss !== null) put("dlss", ask("PROTON_DLSS_UPGRADE", parts.dlss), f.dlss);
  if (f.dlss_rr) put("dlss_rr", ask("PROTON_DLSS_UPGRADE", parts.dlss_rr), f.dlss_rr_version);
  if (f.dlss_fg) put("dlss_fg", ask("PROTON_DLSS_UPGRADE", parts.dlss_fg), f.dlss_fg_version);
  if (f.xess !== null) put("xess", ask("PROTON_XESS_UPGRADE", parts.xess), f.xess);
  if (f.xess_fg) put("xess_fg", ask("PROTON_XESS_UPGRADE", parts.xess_fg), f.xess_fg_version);
  if (f.fsr) {
    const four = f.fsr.upgradable && amd ? ask("PROTON_FSR4_UPGRADE", parts.fsr4) : null;
    const ml = mlfg && !f.fsr_fg ? " and ML frame generation" : "";
    if (four) set("fsr", `FSR 4 (driver component ${four[0] ? shortVer(four[0]) : "newest"})${ml}`, ml ? `${four[1]} + PROTON_MLFG_UPGRADE` : four[1]);
    else if (fsrFile === "amd_fidelityfx_dx12.dll") put("fsr", ask("PROTON_FFX3_UPGRADE", parts.ffx_dx12), f.fsr.version, (v) => `FidelityFX ${v}`);
    else if (fsrFile.startsWith("amd_fidelityfx_upscaler")) put("fsr", ask("PROTON_FFX4_UPGRADE", parts.ffx_upscaler), f.fsr.version, (v) => `FidelityFX ${v}`);
  }
  if (f.fsr_fg) {
    if (mlfg && amd && plan.fsr?.to.startsWith("FSR 4")) set("fsr_fg", "ML frame generation", "PROTON_MLFG_UPGRADE");
    else if (f.fsr_fg_version) put("fsr_fg", ask("PROTON_FFX4_UPGRADE", parts.ffx_fg), f.fsr_fg_version, (v) => `FidelityFX ${v}`);
  }
  return plan;
}

const unknown = (v: string | null | undefined) => shortVer(v) || "version unknown";

export function chips(f: Found | undefined, plan: Plan = {}): Chip[] {
  if (!f) return [];
  const out: Chip[] = [];
  if (f.dlss !== null) out.push(withUp({ kind: "dlss", text: dlssName(f.dlss), title: "NVIDIA DLSS Super Resolution" }, unknown(f.dlss), "", plan.dlss));
  if (f.fsr)
    out.push(
      withUp(
        { kind: "fsr", text: f.fsr.label.replace(" Vulkan", ""), title: `AMD ${f.fsr.label}` },
        `${f.fsr.version ? `FidelityFX ${shortVer(f.fsr.version)}` : "version unknown"}${f.fsr.file ? ` (${f.fsr.file})` : ""}`,
        f.fsr.upgradable ? "" : "Too old for the FSR 4 upgrade to replace.",
        plan.fsr,
      ),
    );
  if (f.xess !== null)
    out.push(withUp({ kind: "xess", text: `XeSS ${shortVer(f.xess).split(".")[0]}`.trim(), title: "Intel XeSS Super Resolution" }, unknown(f.xess), "", plan.xess));
  return out;
}

/** Ray reconstruction (denoising) the game ships. */
export function rrChips(f: Found | undefined, plan: Plan = {}): Chip[] {
  if (!f) return [];
  const out: Chip[] = [];
  if (f.dlss_rr) out.push(withUp({ kind: "dlss", text: "DLSS RR", title: "NVIDIA DLSS Ray Reconstruction" }, unknown(f.dlss_rr_version), "", plan.dlss_rr));
  if (f.fsr_rr) out.push(withUp({ kind: "fsr", text: "FSR RR", title: "AMD FSR Ray Regeneration" }, `FidelityFX ${unknown(f.fsr_rr)}`, "", plan.fsr_rr));
  return out;
}

/**
 * Should OptiScaler be on for this game, on this PC? A reason when yes. OptiScaler takes the
 * upscaler a game has and feeds it to another: worth it when the game lacks the one your GPU does
 * best, or only has a version too old to upgrade.
 */
export function optiscalerReason(f: Found | undefined, sys: SystemInfo | undefined): string | null {
  if (!f || !sys) return null;
  const amd = sys.gpus.includes("amd");
  const nvidia = sys.gpus.includes("nvidia");
  const intel = sys.gpus.includes("intel");
  const has = [f.dlss !== null && "DLSS", f.fsr && f.fsr.label, f.xess !== null && "XeSS"].filter(Boolean) as string[];
  if (!has.length) return null; // nothing found to work with
  if (amd) {
    if (f.fsr?.upgradable) return null; // FSR 3.1+: the FSR 4 upgrade does it, no OptiScaler needed
    if (f.fsr) return `It only has ${f.fsr.label}, which the FSR 4 upgrade can't replace. OptiScaler can put FSR 4 in its place${f.dlss !== null ? " (through the game's DLSS option)" : ""}.`;
    return `It has ${has.join(" and ")} but no FSR 3.1. OptiScaler lets your AMD card run FSR 4 through the game's ${has[0]} option.`;
  }
  if (nvidia) {
    if (f.dlss !== null) return null;
    return `It has no DLSS. OptiScaler lets your NVIDIA card use DLSS through the game's ${has[0]} option.`;
  }
  if (intel) {
    if (f.xess !== null) return null;
    return `It has no XeSS. OptiScaler lets your Intel card use XeSS through the game's ${has[0]} option.`;
  }
  return null;
}

/** Frame generation the game ships, as tags like the upscalers. */
export function fgChips(f: Found | undefined, plan: Plan = {}): Chip[] {
  if (!f) return [];
  const out: Chip[] = [];
  if (f.dlss_fg) out.push(withUp({ kind: "dlss", text: "DLSS FG", title: "NVIDIA DLSS Frame Generation" }, unknown(f.dlss_fg_version), "", plan.dlss_fg));
  if (f.fsr_fg) {
    const legacy = f.fsr_fg_legacy && !f.fsr_fg_version;
    out.push(
      withUp(
        { kind: "fsr", text: legacy ? "FSR 3 FG" : "FSR FG", title: legacy ? "AMD FSR 3.0 frame interpolation" : "AMD FSR frame generation" },
        f.fsr_fg_version ? `FidelityFX ${shortVer(f.fsr_fg_version)}` : f.fsr?.upgradable ? `inside FidelityFX ${unknown(f.fsr.version)}` : "version unknown",
        legacy ? "Too old for ML frame generation to replace." : "",
        plan.fsr_fg,
      ),
    );
  }
  if (f.xess_fg) out.push(withUp({ kind: "xess", text: "XeSS FG", title: "Intel XeSS Frame Generation" }, unknown(f.xess_fg_version), "", plan.xess_fg));
  return out;
}

/**
 * Can ML frame generation act on this game? It replaces the game's FSR frame generation from
 * FSR 3.1 on, or what OptiScaler provides. null: yes; otherwise why not.
 */
export function mlfgBlocker(f: Found | undefined, optiscaler: boolean): string | null {
  if (optiscaler) return null;
  if (!f) return "Its upscalers haven't been read yet";
  if (f.fsr_fg_version) return null; // its own FSR frame generation DLL
  if (f.fsr?.upgradable) return null; // FSR 3.1+ carries frame generation in the same DLL
  if (f.fsr_fg_legacy) return "It only has FSR 3.0 frame interpolation, too old to replace. Turn on OptiScaler to use ML frame generation here.";
  return "No FSR 3.1 frame generation found. Turn on OptiScaler to use ML frame generation here.";
}
