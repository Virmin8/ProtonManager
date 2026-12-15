import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Src = "steam" | "heroic";
export interface Target { src: Src; id: string }

export interface Game {
  src: Src;
  id: string;
  name: string;
  tool: string;
  tool_label: string;
  own_setting: boolean;
  proton_dir: string;
  optiscaler: boolean;
  mlfg: boolean;
  icon: string;
  dir: string;
  compat: string;
  pfx: string;
  env: [string, string][];
  mangohud: boolean;
  gamemode: boolean;
  gamescope: boolean;
  extra: string;
  /** Steam: launch options as stored. */
  launch: string;
  /** ok | update | running | unpacking | no-prefix | not-custom (+ updating | failed while syncing) */
  state: string;
}

export interface BuiltinDefault { key: string; values: string[]; debug: boolean }

/** A variable the build's scripts read. toggle: a switch ("1" turns it on); assigned: the build also sets it itself. */
export interface BuildOption { key: string; toggle: boolean; assigned: boolean }

export interface Build {
  name: string;
  dir: string;
  location: "steam" | "heroic" | "system";
  version: string;
  steam_name: string | null;
  display_name: string;
  used_by: number;
  builtin: BuiltinDefault[];
  options: BuildOption[];
  user: Record<string, string> | null;
  saved: Record<string, string> | null;
  /** Options on for every game that this build gets. */
  global: Record<string, string>;
  optiscaler_nightly: boolean;
  upgrades: { kind: "all" | "each"; parts: Record<string, string> } | null;
  installed: Installed;
  steam_default: boolean;
}

export interface Installed { source: string | null; latest: boolean; /** "" when unknown */ variant: string; tag: string; /** For families with several variants: its name, or "variant unknown" */ variant_label: string | null }

export interface Settings {
  hide_wineboot: boolean;
  notify: boolean;
  patch_wineland: boolean;
  settle: number;
  build_defaults: Record<string, Record<string, string>>;
  global_options: Record<string, { value: string; any: boolean }>;
  presets: Record<string, LaunchChange>;
  /** Default variant per Proton family */
  variants: Record<string, string>;
}

export interface Launcher {
  /** "steam" | "heroic": matches Build.location */
  id: string;
  dir: string;
  /** Apps that read this folder, e.g. Steam, Lutris, Faugus */
  apps: string[];
}

export interface Overview {
  launchers: Launcher[];
  games: Game[];
  builds: Build[];
  steam_running: boolean;
  heroic_running: boolean;
  settings: Settings;
  xvfb: boolean;
  sync_running: boolean;
  installing: boolean;
  /** MangoHud is on for every game (~/.config/environment.d, Goverlay's Global Enable). */
  mangohud_global: boolean;
  system: SystemInfo;
  heroic_default: string | null;
}

export interface LaunchChange {
  set: [string, string][];
  remove: string[];
  mangohud: boolean | null;
  gamemode: boolean | null;
}

export type SyncEvent =
  | { kind: "log"; line: string }
  | { kind: "updating"; src: Src; id: string; name: string }
  | { kind: "updated"; src: Src; id: string; name: string; secs: number }
  | { kind: "failed"; src: Src; id: string; name: string; secs: number; error: string };

export interface SyncResult { done: string[]; failed: string[]; skipped: string[]; would: string[] }

export const key = (t: Target) => `${t.src}:${t.id}`;

export const api = {
  overview: () => invoke<Overview>("get_overview"),
  startView: () => invoke<string | null>("start_view"),
  setProton: (targets: Target[], buildDir: string | null) => invoke<number>("set_proton", { targets, buildDir }),
  launchPreview: (targets: Target[], change: LaunchChange) => invoke<Record<string, string>>("launch_preview", { targets, change }),
  applyLaunch: (targets: Target[], change: LaunchChange) => invoke<number>("apply_launch", { targets, change }),
  closeSteam: () => invoke<boolean>("close_steam"),
  closeHeroic: () => invoke<boolean>("close_heroic"),
  startSteam: () => invoke<void>("start_steam"),
  startHeroic: () => invoke<void>("start_heroic"),
  disableGlobalMangohud: () => invoke<number>("disable_global_mangohud"),
  appUpdate: (force = false) => invoke<AppUpdate>("app_update", { force }),
  restartApp: () => invoke<void>("restart_app"),
  setBuildDefaults: (name: string, dir: string, vars: Record<string, string>) => invoke<void>("set_build_defaults", { name, dir, vars }),
  saveSettings: (patch: Partial<Omit<Settings, "build_defaults" | "presets" | "global_options">>) => invoke<Settings>("save_settings", { patch }),
  syncNow: (only: Target[] | null) => invoke<void>("sync_now", { only }),
  onSyncEvent: (f: (e: SyncEvent) => void): Promise<UnlistenFn> => listen<SyncEvent>("sync-event", (e) => f(e.payload)),
  onSyncDone: (f: (r: SyncResult | null) => void): Promise<UnlistenFn> => listen<SyncResult | null>("sync-done", (e) => f(e.payload)),
  setSteamDefault: (buildDir: string) => invoke<void>("set_steam_default", { buildDir }),
  setHeroicDefault: (buildDir: string) => invoke<void>("set_heroic_default", { buildDir }),
  setGlobalOption: (key: string, value: string | null, any: boolean) => invoke<number>("set_global_option", { key, value, any }),
  /** Descriptions found in release notes or script comments, for options without one. */
  optionNotes: (dirs: string[], keys: string[]) => invoke<Record<string, { text: string; from: string }>>("option_notes", { dirs, keys }),
  upscalers: (force: boolean) => invoke<Record<string, Found>>("upscalers", { force }),
  savePreset: (name: string, change: LaunchChange) => invoke<void>("save_preset", { name, change }),
  deletePreset: (name: string) => invoke<void>("delete_preset", { name }),
  catalog: () => invoke<CatalogSource[]>("catalog"),
  releases: (source: string, force: boolean) => invoke<ReleaseInfo[]>("releases", { source, force }),
  installBuild: (req: InstallRequest) => invoke<number>("install_build", { req }),
  onInstall: (f: (e: InstallEvent) => void): Promise<UnlistenFn> => listen<InstallEvent>("install-progress", (e) => f(e.payload)),
  checkUpdates: (force: boolean) => invoke<{ updates: UpdateInfo[]; errors: string[] }>("check_updates", { force }),
  setDefaultVariant: (source: string, variant: string | null) => invoke<void>("set_default_variant", { source, variant }),
  addToLauncher: (dir: string, launcher: string) => invoke<string>("add_to_launcher", { dir, launcher }),
  uninstallBuild: (dir: string) => invoke<void>("uninstall_build", { dir }),
  serviceStatus: () => invoke<ServiceStatus>("service_status"),
  setupServices: (disableProtonplus: boolean) => invoke<string[]>("setup_services", { disableProtonplus }),
  setUnit: (unit: string, on: boolean) => invoke<void>("set_unit", { unit, on }),
};

export interface CatalogSource {
  id: string;
  title: string;
  description: string;
  repo: string;
  latest_name: string;
  variants: { id: string; label: string }[];
}

export interface ReleaseInfo {
  tag: string;
  name: string;
  prerelease: boolean;
  /** Marked broken by its maker: Latest builds never get it. */
  bad: boolean;
  published: string;
  url: string;
  /** Release notes, GitHub markdown */
  notes: string;
  /** variant id → download size in bytes */
  variants: Record<string, number>;
}

export interface InstallRequest {
  source: string;
  tag: string;
  variant: string;
  latest: boolean;
  /** Launchers to install it for; each gets its own copy. */
  launchers: string[];
  dest: string | null;
  folder: string | null;
}

export interface Progress { phase: string; done: number; total: number }

export interface InstallEvent {
  job: number;
  source: string;
  tag: string;
  progress: Progress | null;
  done: boolean;
  error: string | null;
  dir: string | null;
}

export interface UpdateInfo { dir: string; source: string; current: string; newest: string; newest_name: string; rollback: boolean; variant: string; variant_change: boolean }

export interface ServiceStatus {
  installed: boolean;
  packaged: boolean;
  service_uses_app: boolean;
  menu_entry: boolean;
  units: { name: string; enabled: string; active: string }[];
  protonplus_timer: boolean;
}

export const mib = (n: number) => `${(n / 1048576).toFixed(n < 10485760 ? 1 : 0)} MB`;

/** Well-known variables offered as suggestions, besides every variable already used in your games and builds. */
export const KNOWN_VARS = [
  "PROTON_LOG",
  "PROTON_USE_WINED3D",
  "PROTON_NO_ESYNC",
  "PROTON_NO_FSYNC",
  "PROTON_ENABLE_NVAPI",
  "PROTON_ENABLE_WAYLAND",
  "DXVK_HUD",
  "VKD3D_CONFIG",
  "WINEDLLOVERRIDES",
  "MANGOHUD",
];

export interface AppUpdate {
  current: string;
  /** Newest release on GitHub */
  latest: string | null;
  /** Version pacman has installed (when installed from the package) */
  installed: string | null;
  packaged: boolean;
  url: string;
}

/** Is a newer than b (dotted numbers)? */
export function newer(a: string, b: string): boolean {
  const p = (v: string) => v.replace(/^v/, "").split("-")[0].split(".").map((x) => parseInt(x) || 0);
  const [x, y] = [p(a), p(b)];
  for (let i = 0; i < Math.max(x.length, y.length); i++) if ((x[i] ?? 0) !== (y[i] ?? 0)) return (x[i] ?? 0) > (y[i] ?? 0);
  return false;
}

/** What this PC has, for recommending Proton options. */
export interface SystemInfo {
  gpus: ("amd" | "nvidia" | "intel")[];
  wayland: boolean;
  ntsync: boolean;
  /** Graphics IP major of the AMD GPU: 11 = RDNA 3, 12 = RDNA 4. */
  amd_gfx: number | null;
}

/** The build's own defaults: saved ones, or a hand-made user_settings.py (without the options on for all games). */
export function ownDefaults(b: Build): Record<string, string> {
  if (b.saved) return b.saved;
  return Object.fromEntries(Object.entries(b.user ?? {}).filter(([k]) => !(k in b.global)));
}

/** Upscalers a game ships, from the DLLs in its folder. */
export interface Found {
  dlss: string | null;
  dlss_fg: boolean;
  dlss_fg_version: string | null;
  dlss_rr: boolean;
  dlss_rr_version: string | null;
  fsr_rr: string | null;
  fsr: { label: string; version: string | null; file: string; upgradable: boolean } | null;
  fsr_fg: boolean;
  fsr_fg_version: string | null;
  fsr_fg_legacy: boolean;
  xess: string | null;
  xess_fg: boolean;
  xess_fg_version: string | null;
  optiscaler_files: boolean;
}
