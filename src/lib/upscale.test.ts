import { describe, expect, it } from "vitest";
import type { Build, Found, SystemInfo } from "./api";
import { chips, mlfgBlocker, optiscalerReason, shortVer, upgradePlan } from "./upscale";

const found = (f: Partial<Found> = {}): Found => ({
  dlss: null,
  dlss_fg: false,
  dlss_fg_version: null,
  dlss_rr: false,
  dlss_rr_version: null,
  fsr_rr: null,
  fsr: null,
  fsr_fg: false,
  fsr_fg_version: null,
  fsr_fg_legacy: false,
  xess: null,
  xess_fg: false,
  xess_fg_version: null,
  optiscaler_files: false,
  ...f,
});
const sys = (gpu: "amd" | "nvidia" | "intel"): SystemInfo => ({ gpus: [gpu], wayland: true, ntsync: true, amd_gfx: gpu === "amd" ? 12 : null });
const build = (kind: "all" | "each", parts: Record<string, string>) => ({ upgrades: { kind, parts } }) as unknown as Build;
const fsr31 = { label: "FSR 3.1", version: "3.1.4.0", file: "amd_fidelityfx_dx12.dll", upgradable: true };

describe("shortVer", () => {
  it("drops trailing zeros", () => {
    expect(shortVer("310.2.1.0")).toBe("310.2.1");
    expect(shortVer(null)).toBe("");
  });
});

describe("chips", () => {
  it("names DLSS 4 from version 310", () => {
    expect(chips(found({ dlss: "310.2.1.0" }))[0].text).toBe("DLSS 4");
    expect(chips(found({ dlss: "3.7.10.0" }))[0].text).toBe("DLSS 3");
  });
  it("adds what an updater replaces it with to the hover text", () => {
    const [c] = chips(found({ dlss: "3.7.10.0" }), { dlss: { to: "310.4.0", via: "PROTON_DLSS_UPGRADE" } });
    expect(c.title).toContain("Upgrades to: 310.4.0 (PROTON_DLSS_UPGRADE)");
  });
});

describe("upgradePlan", () => {
  it("is empty without an updater turned on", () => {
    expect(upgradePlan(found({ dlss: "3.7.10" }), build("each", { dlss: "310.4.0" }), {}, sys("nvidia"))).toEqual({});
  });
  it("GE and CachyOS: one switch per part, a version only when newer", () => {
    const env = { PROTON_DLSS_UPGRADE: "1" };
    expect(upgradePlan(found({ dlss: "3.7.10" }), build("each", { dlss: "310.4.0" }), env, sys("nvidia")).dlss?.to).toBe("310.4");
    expect(upgradePlan(found({ dlss: "310.4.0" }), build("each", { dlss: "310.4.0" }), env, sys("nvidia")).dlss).toBeUndefined();
  });
  it("FSR 4 only on AMD and only for FSR 3.1 or newer", () => {
    const env = { PROTON_FSR4_UPGRADE: "1" };
    expect(upgradePlan(found({ fsr: fsr31 }), build("each", {}), env, sys("amd")).fsr?.to).toMatch(/^FSR 4/);
    expect(upgradePlan(found({ fsr: fsr31 }), build("each", {}), env, sys("nvidia")).fsr).toBeUndefined();
    expect(upgradePlan(found({ fsr: { ...fsr31, label: "FSR 2", upgradable: false } }), build("each", {}), env, sys("amd")).fsr).toBeUndefined();
  });
  it("Wineland: one switch for everything the GPU can use", () => {
    const env = { PROTON_UPSCALER_UPGRADE: "1" };
    const plan = upgradePlan(found({ fsr: fsr31, dlss: "3.7.10" }), build("all", { fsr4: "4.0.2", dlss: "310.4.0" }), env, sys("amd"));
    expect(plan.fsr?.to).toContain("FSR 4 (4.0.2)");
    expect(plan.dlss).toBeUndefined();
  });
});

describe("optiscalerReason", () => {
  it("shows FSR 2 built into the game", () => {
    const c = chips(found({ fsr: { label: "FSR 2", version: null, file: "", upgradable: false } }));
    expect(c[0].text).toBe("FSR 2");
    expect(c[0].title).toContain("Ships: built into the game");
  });
  it("suggests OptiScaler only when the GPU's own upscaler is missing", () => {
    expect(optiscalerReason(found({ dlss: "3.7" }), sys("nvidia"))).toBeNull();
    expect(optiscalerReason(found({ fsr: fsr31 }), sys("nvidia"))).toContain("No DLSS");
    expect(optiscalerReason(found({ fsr: fsr31 }), sys("amd"))).toBeNull();
    expect(optiscalerReason(found(), sys("amd"))).toBeNull();
  });
});

describe("mlfgBlocker", () => {
  it("allows FSR 3.1 frame generation or OptiScaler", () => {
    expect(mlfgBlocker(found({ fsr_fg: true, fsr_fg_version: "3.1.4" }), false)).toBeNull();
    expect(mlfgBlocker(found(), true)).toBeNull();
    expect(mlfgBlocker(found({ fsr_fg: true, fsr_fg_legacy: true }), false)).toContain("too old");
  });
});
