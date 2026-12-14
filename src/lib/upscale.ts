// What a game's upscalers mean on this PC: short labels for the Games list, and whether
// OptiScaler is worth turning on (and why).
import type { Found, SystemInfo } from "./api";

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
}

export function chips(f: Found | undefined): Chip[] {
  if (!f) return [];
  const out: Chip[] = [];
  if (f.dlss !== null) {
    const extras = [f.dlss_fg && "Frame Generation", f.dlss_rr && "Ray Reconstruction"].filter(Boolean).join(" and ");
    out.push({
      kind: "dlss",
      text: dlssName(f.dlss),
      title: `NVIDIA DLSS ${shortVer(f.dlss) || "(version unknown)"}${extras ? `, with ${extras}` : ""}`,
    });
  }
  if (f.fsr) {
    out.push({
      kind: "fsr",
      text: f.fsr.label.replace(" Vulkan", ""),
      title:
        `AMD ${f.fsr.label}${f.fsr.version ? ` (FidelityFX ${shortVer(f.fsr.version)})` : ""}${f.fsr_fg ? ", with frame generation" : ""}. ` +
        (f.fsr.upgradable ? "The FSR 4 upgrade can replace it." : "Too old for the FSR 4 upgrade to replace."),
    });
  }
  if (f.xess !== null) {
    out.push({
      kind: "xess",
      text: `XeSS ${shortVer(f.xess).split(".")[0]}`.trim(),
      title: `Intel XeSS ${shortVer(f.xess) || "(version unknown)"}${f.xess_fg ? ", with frame generation" : ""}`,
    });
  }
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
