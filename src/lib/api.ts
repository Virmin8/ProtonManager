import { invoke as rawInvoke, type InvokeArgs } from "@tauri-apps/api/core";

/** Commands that only read. Every other one changes something, and every screen is brought up to
 * date after it (see onChanged), wherever it was made from. */
const READS = new Set([
  "get_overview", "library_info", "start_view", "app_update", "open_link", "catalog", "releases", "check_updates",
  "prefix_backups", "backups_for_new", "removal_info", "backup_settings", "changes_stamp", "cover_options", "steam_search", "launch_preview",
  "option_notes", "upscalers", "protondb_ratings", "service_status", "scskiller_status", "storage_scan", "launch_seen", "backup_snapshot",
]);
let changed: (() => void) | null = null;
/** Called after every command that changes something (done or failed: it may have done part). */
export function onChanged(f: () => void) {
  changed = f;
}
async function invoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  try {
    return await rawInvoke<T>(cmd, args);
  } finally {
    if (!READS.has(cmd)) changed?.();
  }
}

import { listen, type UnlistenFn } from "@tauri-apps/api/event";

/** pm: Proton Manager's own (started by Proton Manager through umu-run). */
export type Src = "steam" | "heroic" | "pm";

export function launcherName(src: Src): string {
  return src === "steam" ? "Steam" : src === "heroic" ? "Heroic" : "Proton Manager";
}

export interface LibPrefs {
  prefix_root: string;
  /** keep | move | copy | fresh */
  import_default: string;
  setup_done: boolean;
  default_proton: string;
  /** Started at login: minimized, or in the tray only. */
  start_minimized: boolean;
  start_in_tray: boolean;
  /** Show a tray icon; with it, closing the window keeps Proton Manager running there. */
  tray: boolean;
  close_to_tray: boolean;
  /** off | daily | weekly | monthly (set through setBackupSettings) */
  backup_schedule: string;
  backup_keep: number;
  backup_location: string;
}

/** Launchers Proton Manager can import games from. */
export const LAUNCHER_NAMES: Record<string, string> = { steam: "Steam", heroic: "Heroic", lutris: "Lutris", faugus: "Faugus" };

export interface LibGame {
  id: string;
  name: string;
  exe: string;
  args: string;
  dir: string;
  prefix: string;
  proton: string;
  env: [string, string][];
  mangohud: boolean;
  gamemode: boolean;
  icon: string;
  cover: string;
  from: { launcher: string; id: string } | null;
  /** Its Steam app ("" not looked up yet, "-" not on Steam) and its name on Steam. */
  steam_appid: string;
  steam_name: string;
  added: number;
  last_played: number;
  playtime: number;
}

/** A game to add by hand: exe is its program. */
export interface NewGame {
  name: string;
  exe: string;
  args?: string;
  proton?: string;
  prefix?: string;
  /** A backup to make its new prefix from: one of a game by this name, or a file of yours. */
  restore?: string;
  /** With a backup: also bring back the settings and cover kept beside it. */
  restore_settings?: boolean;
}
/** An installer you ran has closed. */
export interface InstallerExit { file: string; code: number | null }

export interface Candidate {
  launcher: string;
  id: string;
  name: string;
  exe: string;
  args: string;
  dir: string;
  prefix: string;
  prefix_exists: boolean;
  shared_with: string[];
  proton_dir: string;
  tool: string;
  mangohud: boolean;
  gamemode: boolean;
  icon: string;
  cover: string;
  imported: boolean;
  /** Seconds played there, and when last played (Unix seconds; 0 when unknown): carried over. */
  playtime: number;
  last_played: number;
}

/** A backup of a game's prefix. */
export interface Backup {
  file: string;
  size: number;
  /** Unix seconds. */
  made: number;
  /** Made by the schedule or Back up all (kept in the backup location, the newest few). */
  scheduled: boolean;
  /** Offered for a game being added: the game it's a backup of, and how it matched. */
  game?: string;
  why?: string;
  /** The game's settings when it was made (none in backups from before they were kept). */
  settings?: GameSnapshot;
}

/** A game's settings kept beside a backup of its prefix. */
export interface GameSnapshot { env: [string, string][]; mangohud: boolean; gamemode: boolean; args: string; proton: string; cover: string }

/** What removing a game could also delete. */
export interface RemovalInfo {
  prefix_exists: boolean;
  /** Who else uses its prefix: then it can't be deleted with it. */
  prefix_users: string[];
  /** The game is installed inside its prefix. */
  game_inside: boolean;
  backups: number;
  backups_size: number;
  /** The game's own folder, when it can be deleted. */
  files_dir: string;
  files_size: number;
  /** Why its folder can't be deleted ("" when it can, or there is none). */
  files_blocked: string;
  /** Its shader caches, bytes. */
  shaders_size: number;
}

/** What backing up every game did. */
export interface BackupRun {
  at: number;
  made: number;
  size: number;
  unchanged: number;
  skipped: string[];
  failed: string[];
  cancelled: boolean;
  error: string;
}

export interface BackupSettings {
  schedule: string;
  keep: number;
  location: string;
  /** Where scheduled backups go now. */
  folder: string;
  next_run: string;
  last_run: BackupRun | null;
}

export interface BackupProgress {
  done: number;
  total: number;
  name: string;
}

export interface LibraryInfo {
  prefs: LibPrefs;
  prefix_root: string;
  default_proton: string;
  games: LibGame[];
  candidates: Candidate[];
  running: string[];
  autostart: boolean;
  steamgriddb_key: boolean;
  tray_supported: boolean;
}

export interface ImportRequest { launcher: string; id: string; prefix: string }
export interface Imported { id: string; name: string; prefix: string; fresh: boolean; note: string }
export interface PrefixEvent { id: string; name: string; ok: boolean; error: string | null }
export interface GameExit { id: string; seconds: number; code: number | null }
/** A game ended right after starting on a build updated since it last ran. */
export interface ProtonSuspect { id: string; name: string; dir: string; tag: string; /** "" not known */ back_to: string }
export interface RolledBack { ok: boolean; text: string }
/** SCSKiller's verdict on a game. */
/** What a game had when it last started from Proton Manager, read from its own program. */
export interface LaunchSeen { at: number; process: string; expected: Record<string, string>; got: Record<string, string>; gamemode: boolean | null; radv: string }
/** One of a game's shader caches: a driver's Mesa set, Proton's, or the game's own. */
export interface ShaderCache {
  kind: "driver" | "proton" | "game";
  label: string;
  place: string;
  /** a driver set compiled for the driver installed now */
  current: boolean;
  size: number;
  /** last written, Unix seconds */
  used: number;
  paths: string[];
}

export interface ScsStatus { state: "compiled" | "ready" | "compiling" | "recording" | "unsupported"; reason: string; compiled_at: string; key: string }
/** SCSKiller's window, and whether it runs with Proton Manager's add-on (which lets compiles be asked for). */
export interface ScsWindow {
  installed: boolean;
  running: boolean;
  connected: boolean;
  version: string;
  /** SCSKiller starts by itself at sign-in, so without the add-on. */
  autostarts: boolean;
  has_hook: boolean;
  /** SCSKiller's compile queue (its Queue page), read through the add-on. */
  queue: { running: boolean; items: { id: string; stage: string; done: number; total: number; failed: number }[] } | null;
}
export interface StorageItem {
  kind: "game" | "leftover" | "build" | "installers" | "backups" | "shared" | "steamtools";
  name: string;
  /** Games: their launcher. */
  launcher: Src | "";
  paths: string[];
  prefix: number;
  shaders: number;
  /** Shaders compiled for an older graphics driver. */
  old_shaders: number;
  backups: number;
  /** The game's own folder (0 when the prefix or another row counts it). */
  install: number;
  /** All of it, each byte counted once. */
  bytes: number;
  /** The game whose row counts the prefix this one shares. */
  shared_with: string;
  removable: boolean;
  used_by: number;
}
/** What clearing a column of the disk space table did. */
export interface Cleared { freed: number; games: number; skipped: string[] }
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
  /** Box art for the library grid ("" when none). */
  cover: string;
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

export interface AudioCard {
  name: string;
  description: string;
  /** The profile in use now */
  active: string;
  profiles: { name: string; description: string; available: boolean }[];
}

export interface Settings {
  hide_wineboot: boolean;
  notify: boolean;
  settle: number;
  /** Each game of Proton Manager's keeps its own Mesa shader cache */
  own_shader_cache: boolean;
  /** Remove shaders compiled for an older graphics driver from Proton Manager's games */
  tidy_shader_caches: boolean;
  scskiller_compile: boolean;
  start_scskiller: boolean;
  /** Sound device and profile while a game runs; null: off */
  game_audio: { card: string; profile: string } | null;
  build_defaults: Record<string, Record<string, string>>;
  global_options: Record<string, { value: string; any: boolean }>;
  presets: Record<string, LaunchChange>;
  /** Default variant per Proton family */
  variants: Record<string, string>;
  /** Releases auto-updates leave out ("source:tag"): a game stopped working on them. */
  skipped: string[];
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
  installing: boolean;
  /** MangoHud is on for every game (~/.config/environment.d, Goverlay's Global Enable). */
  mangohud_global: boolean;
  /** fps_limit in MangoHud.conf (0: none); null when there is no MangoHud.conf. */
  mangohud_fps_limit: number | null;
  system: SystemInfo;
  heroic_default: string | null;
  /** Launchers installed here (steam, heroic, lutris, faugus): only these are mentioned. */
  installed: string[];
  /** Damaged files of Proton Manager's own, shown at the top of the window. */
  problems: string[];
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

/** Box art to choose from: a web address or a file on this computer. */
/** A game's ProtonDB rating; tier is "" when the game isn't on ProtonDB. */
export type Rating = { tier: string; trending: string; total: number; confidence: string; appid: string; name: string; checked: number };
export type SteamApp = { id: string; name: string };

export type CoverOption = { label: string; src: string; preview: string };

export const key = (t: Target) => `${t.src}:${t.id}`;

export const api = {
  overview: () => invoke<Overview>("get_overview"),
  startView: () => invoke<string | null>("start_view"),
  startTheme: () => invoke<string | null>("start_theme"),
  setProton: (targets: Target[], buildDir: string | null) => invoke<number>("set_proton", { targets, buildDir }),
  launchPreview: (targets: Target[], change: LaunchChange) => invoke<Record<string, string>>("launch_preview", { targets, change }),
  applyLaunch: (targets: Target[], change: LaunchChange) => invoke<number>("apply_launch", { targets, change }),
  closeSteam: () => invoke<boolean>("close_steam"),
  closeHeroic: () => invoke<boolean>("close_heroic"),
  startSteam: () => invoke<void>("start_steam"),
  startHeroic: () => invoke<void>("start_heroic"),
  disableGlobalMangohud: () => invoke<number>("disable_global_mangohud"),
  setMangohudFpsLimit: (limit: number) => invoke<void>("set_mangohud_fps_limit", { limit }),
  audioCards: () => invoke<AudioCard[]>("audio_cards"),
  setGameAudio: (card: string, profile: string) => invoke<Settings>("set_game_audio", { card, profile }),
  appUpdate: (force = false) => invoke<AppUpdate>("app_update", { force }),
  restartApp: () => invoke<void>("restart_app"),
  openLink: (url: string) => invoke<void>("open_link", { url }),
  setBuildDefaults: (name: string, dir: string, vars: Record<string, string>) => invoke<void>("set_build_defaults", { name, dir, vars }),
  saveSettings: (patch: Partial<Omit<Settings, "build_defaults" | "presets" | "global_options">>) => invoke<Settings>("save_settings", { patch }),
  syncNow: (only: Target[] | null) => invoke<void>("sync_now", { only }),
  onSyncEvent: (f: (e: SyncEvent) => void): Promise<UnlistenFn> => listen<SyncEvent>("sync-event", (e) => f(e.payload)),
  onSyncDone: (f: (r: SyncResult | null) => void): Promise<UnlistenFn> => listen<SyncResult | null>("sync-done", (e) => f(e.payload)),
  /** Something the screens show changed on disk (see watch.rs). */
  onDiskChanged: (f: () => void): Promise<UnlistenFn> => listen("disk-changed", () => f()),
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
  libraryInfo: () => invoke<LibraryInfo>("library_info"),
  importGames: (reqs: ImportRequest[]) => invoke<Imported[]>("import_games", { reqs }),
  setLibraryPrefs: (prefs: LibPrefs) => invoke<void>("set_library_prefs", { prefs }),
  play: (src: Src, id: string) => invoke<void>("play", { src, id }),
  editLibraryGame: (id: string, edit: { name?: string; exe?: string; args?: string; cover?: string }) => invoke<void>("edit_library_game", { id, edit }),
  removeLibraryGame: (id: string, del: { prefix: boolean; backups: boolean; files: boolean; shaders: boolean }) => invoke<string[]>("remove_library_game", { id, delete: del }),
  removalInfo: (id: string) => invoke<RemovalInfo>("removal_info", { id }),
  changesStamp: () => invoke<number>("changes_stamp"),
  createGamePrefix: (id: string) => invoke<void>("create_game_prefix", { id }),
  setAutostart: (on: boolean) => invoke<void>("set_autostart", { on }),
  stopGame: (id: string) => invoke<void>("stop_game", { id }),
  addGame: (game: NewGame) => invoke<string>("add_game", { game }),
  /** Run an installer of yours, and nothing more: the game is added afterwards. */
  runInstaller: (file: string) => invoke<void>("run_installer", { file }),
  openSteamStore: (appid: string) => invoke<void>("open_steam_store", { appid }),
  shaderCaches: (target: Target) => invoke<ShaderCache[]>("shader_caches", { target }),
  removeShaderCache: (target: Target, paths: string[]) => invoke<number>("remove_shader_cache", { target, paths }),
  prefixBackups: (id: string) => invoke<Backup[]>("prefix_backups", { id }),
  /** Backups of removed games that match one being added (by program, folder, Steam game or name), best first. */
  backupsForNew: (name: string, exe: string) => invoke<Backup[]>("backups_for_new", { name, exe }),
  backupAll: () => invoke<BackupRun>("backup_all"),
  cancelBackups: () => invoke<void>("cancel_backups"),
  backupSettings: () => invoke<BackupSettings>("backup_settings"),
  setBackupSettings: (schedule: string, keep: number, location: string) => invoke<void>("set_backup_settings", { schedule, keep, location }),
  onBackupProgress: (f: (p: BackupProgress) => void): Promise<UnlistenFn> => listen<BackupProgress>("backup-progress", (e) => f(e.payload)),
  backupPrefix: (id: string) => invoke<Backup>("backup_prefix", { id }),
  backupSnapshot: (file: string) => invoke<GameSnapshot | null>("backup_snapshot", { file }),
  restorePrefix: (id: string, file: string, settings: boolean) => invoke<void>("restore_prefix", { id, file, settings }),
  deleteBackup: (id: string, file: string) => invoke<void>("delete_backup", { id, file }),
  onInstallerExit: (f: (e: InstallerExit) => void): Promise<UnlistenFn> => listen<InstallerExit>("installer-exit", (e) => f(e.payload)),
  onTrayError: (f: (msg: string) => void): Promise<UnlistenFn> => listen<string>("tray-error", (e) => f(e.payload)),
  coverOptions: (id: string) => invoke<CoverOption[]>("cover_options", { id }),
  protondbRatings: (games: { key: string; name: string; appid?: string }[]) => invoke<Record<string, Rating>>("protondb_ratings", { games }),
  steamSearch: (term: string) => invoke<SteamApp[]>("steam_search", { term }),
  setSteamMatch: (id: string, appid: string, name: string) => invoke<void>("set_steam_match", { id, appid, name }),
  setSteamgriddbKey: (key: string) => invoke<void>("set_steamgriddb_key", { key }),
  setCover: (id: string, src: string) => invoke<string>("set_cover", { id, src }),
  onGameStarted: (f: (id: string) => void): Promise<UnlistenFn> => listen<string>("game-started", (e) => f(e.payload)),
  onGameExit: (f: (e: GameExit) => void): Promise<UnlistenFn> => listen<GameExit>("game-exit", (e) => f(e.payload)),
  onProtonSuspect: (f: (e: ProtonSuspect) => void): Promise<UnlistenFn> => listen<ProtonSuspect>("proton-suspect", (e) => f(e.payload)),
  onRolledBack: (f: (e: RolledBack) => void): Promise<UnlistenFn> => listen<RolledBack>("rolled-back", (e) => f(e.payload)),
  rollBackBuild: (dir: string, to: string) => invoke<string>("roll_back_build", { dir, to }),
  stopSkipping: (source: string) => invoke<void>("stop_skipping", { source }),
  scskillerStatus: () => invoke<Record<string, ScsStatus>>("scskiller_status"),
  launchSeen: (key: string) => invoke<LaunchSeen | null>("launch_seen", { key }),
  /** Ask SCSKiller's window to compile: these games if they need it; with none given, every game, compiled or not. */
  scsCompile: (targets?: Target[]) => invoke<number>("scs_compile", { targets: targets ?? null }),
  scskillerWindow: () => invoke<ScsWindow>("scskiller_window"),
  /** Start SCSKiller with the add-on (restarting it if it runs without). */
  scskillerStart: () => invoke<void>("scskiller_start"),
  /** Stop SCSKiller's compile queue, as its Stop button does. */
  scskillerStop: () => invoke<void>("scskiller_stop"),
  onLaunchSeen: (f: (key: string) => void): Promise<UnlistenFn> => listen<string>("launch-seen", (e) => f(e.payload)),
  storageScan: () => invoke<StorageItem[]>("storage_scan"),
  storageRemove: (path: string) => invoke<void>("storage_remove", { path }),
  storageClear: (what: "prefix" | "shaders" | "backups") => invoke<Cleared>("storage_clear", { what }),
  onPrefixCreated: (f: (e: PrefixEvent) => void): Promise<UnlistenFn> => listen<PrefixEvent>("prefix-created", (e) => f(e.payload)),
  checkUpdates: (force: boolean) => invoke<{ updates: UpdateInfo[]; errors: string[] }>("check_updates", { force }),
  setDefaultVariant: (source: string, variant: string | null) => invoke<void>("set_default_variant", { source, variant }),
  addToLauncher: (dir: string, launcher: string) => invoke<string>("add_to_launcher", { dir, launcher }),
  uninstallBuild: (dir: string) => invoke<void>("uninstall_build", { dir }),
  serviceStatus: () => invoke<ServiceStatus>("service_status"),
  setupServices: () => invoke<string[]>("setup_services"),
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
  set_up: boolean;
  units: { name: string; enabled: string; active: string; every: string }[];
}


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
  /** Runs from an AppImage: a new version is downloaded by hand */
  app_image: boolean;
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

/** Upscalers a game ships, from the DLLs in its folder (fsr.file is empty when FSR 2 is built into the game). */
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
