import { open as openFile } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { bytes } from "./format";
import { type BackupProgress, type InstallerExit, api, key, type LibraryInfo, type Rating, type GameExit, type ProtonSuspect, type RolledBack, type ScsStatus, type ScsWindow, type StorageItem, type PrefixEvent, type Build, type Found, type Game, type InstallEvent, type LaunchChange, type Launcher, type Overview, type SyncEvent, type Target, type UpdateInfo } from "./api";
import { capLabel, FPS_VAR, withCap } from "./fpscap";

/** One Proton build, with each launcher's own copy of it (same folder name). */
export interface Group {
  name: string;
  label: string;
  copies: Build[];
}

export type View = { name: "library" } | { name: "games" } | { name: "builds" } | { name: "launch" } | { name: "build"; dir: string } | { name: "settings" } | { name: "guide"; build?: string } | { name: "install"; source?: string };

export type Wrap = "mangohud" | "gamemode" | "optiscaler" | "mlfg";
/** What the * after a launch setting means, wherever it shows. */
export const ALL_GAMES_NOTE = "Set for all games in Proton options. A value set for this game takes precedence.";
/** One of a game's launch settings: its own variable, a wrapper, Steam's other launch text, or an option on for all games. */
/** own: set on the game; all: from All games (*); override: the game's own value of an All games
 * option (e.g. turned off for just this game); wrap/extra: the rest of Steam's launch options. */
export interface LaunchItem { key: string; text: string; kind: "own" | "wrap" | "extra" | "all" | "override" }
/** The value that turns an All games option off for one game: 0 for a switch, else empty. A game's own
 * value always wins over Proton's files, so the game no longer gets it. */
export const offValue = (v: string) => (v === "1" ? "0" : "");
export const WRAP_NAMES: Record<Wrap, string> = { mangohud: "MangoHud", gamemode: "GameMode", optiscaler: "OptiScaler", mlfg: "ML frame generation" };
const WRAPS: Wrap[] = ["mangohud", "gamemode", "optiscaler", "mlfg"];
/** optiscaler holds the value to write (or false to take it off). */
export interface PendingWrap { target: Target; name: string; mangohud?: boolean; gamemode?: boolean; optiscaler?: string | false; mlfg?: boolean }

/** A checkbox in a confirm dialog (see choose()). */
export interface AskOption {
  id: string;
  label: string;
  hint?: string;
  checked: boolean;
  disabled?: boolean;
}

export interface Ask {
  title: string;
  body: string;
  confirm: string;
  options?: AskOption[];
  resolve: (ok: boolean) => void;
}

/** Did a refresh bring anything new? Unchanged answers are not assigned, so screens don't redraw
 *  and effects don't run again for nothing (the cause of panels jumping while you scroll). */
export const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

class AppState {
  ov = $state<Overview | null>(null);
  /** A setting to add in Launch settings when it opens (from the guide). */
  stageVar = $state<{ key: string; value: string } | null>(null);
  loading = $state(true);
  view = $state<View>({ name: "library" });
  /** Proton Manager's own library, its import candidates and what's running. */
  lib = $state<LibraryInfo | null>(null);
  running = $derived(new Set(this.lib?.running ?? []));
  /** The library as covers or a list (remembered). */
  libView = $state<"grid" | "list">(localStorage.getItem("pm.libView") === "list" ? "list" : "grid");
  /** The game whose settings are open beside the library. */
  libOpen = $state<string | null>(null);
  /** Library games whose new prefix is being created. */
  creating = $state<Set<string>>(new Set());
  activityOpen = $state(false);
  selected = $state<Set<string>>(new Set());
  syncing = $state(false);
  /** Testing (PM_START=open): show every group of the games list opened. */
  expandAll = $state(false);
  /** While syncing: how many prefixes it set out to update, and the game being updated now. */
  syncTotal = $state(0);
  syncCurrent = $state("");
  /** Per-game live sync state ("updating" | "updated" | "failed"), by key(). */
  live = $state<Record<string, string>>({});
  /** Prefix updates finished in this run, and how many it has (the list may have been slightly out of date when it started). */
  syncDone = $derived(Object.values(this.live).filter((s) => s === "updated" || s === "failed").length);
  syncOf = $derived(Math.max(this.syncTotal, Object.keys(this.live).length));
  /** What the "Working…" badge says. */
  busyText = $state("");
  log = $state<{ at: Date; text: string; tone: "ok" | "bad" | "info" }[]>([]);
  toast = $state<{ text: string; tone: "ok" | "bad" } | null>(null);
  ask = $state<Ask | null>(null);
  busy = $state(false);
  /** Running or finished installs, newest first. */
  installs = $state<InstallEvent[]>([]);
  updates = $state<UpdateInfo[]>([]);
  /** The build (all its copies, or one) the uninstall dialog is open for. */
  removing = $state<Build[] | null>(null);

  games = $derived<Game[]>(this.ov?.games ?? []);
  builds = $derived<Build[]>(this.ov?.builds ?? []);
  selectedGames = $derived<Game[]>(this.games.filter((g) => this.selected.has(key(g))));
  selectedTargets = $derived<Target[]>(this.selectedGames.map((g) => ({ src: g.src, id: g.id })));
  launchers = $derived<Launcher[]>(this.ov?.launchers ?? []);
  /** Installed builds grouped by folder name, Steam's copy first. */
  groups = $derived.by<Group[]>(() => {
    const m = new Map<string, Build[]>();
    for (const b of this.builds) {
      if (b.location === "system") continue;
      m.set(b.name, [...(m.get(b.name) ?? []), b]);
    }
    return [...m.entries()].map(([name, copies]) => {
      copies.sort((a, b) => (a.location === "steam" ? -1 : b.location === "steam" ? 1 : 0));
      return { name, label: copies[0].display_name, copies };
    });
  });
  systemBuilds = $derived<Build[]>(this.builds.filter((b) => b.location === "system"));

  launcherApps(id: string) {
    return this.launchers.find((l) => l.id === id)?.apps.join(" · ") ?? id;
  }

  /** The copy a launcher's games run: Steam's folder for Steam, Heroic's own folder for Heroic. */
  copyFor(g: Group, launcher: string): Build | undefined {
    return g.copies.find((c) => c.location === launcher);
  }

  /** Make sure a launcher has its own copy of a build, offering to add one. */
  async ensureCopy(g: Group, launcher: string): Promise<Build | undefined> {
    const have = this.copyFor(g, launcher);
    if (have) return have;
    const ok = await this.confirm(
      `Add ${g.label} for ${this.launcherApps(launcher)}?`,
      `It will be copied to ${this.launchers.find((l) => l.id === launcher)?.dir}.`,
      "Add it",
    );
    if (!ok) return undefined;
    await this.addCopy(g, launcher);
    return this.groups.find((x) => x.name === g.name) && this.copyFor(this.groups.find((x) => x.name === g.name)!, launcher);
  }

  async addCopy(g: Group, launcher: string) {
    try {
      this.busy = true;
      const dir = await api.addToLauncher(g.copies[0].dir, launcher);
      this.note(`Added ${g.label} for ${this.launcherApps(launcher)} (${dir})`, "ok");
      this.flash(`${g.label} added for ${this.launcherApps(launcher)}`);
    } catch (e) {
      this.fail(e);
    } finally {
      this.busy = false;
      await this.refresh();
    }
  }

  #libSeq = 0;
  /** ratings: also read ProtonDB ratings (refresh reads them itself, once the games are in). */
  async loadLibrary(ratings = true) {
    // Loads can overlap: only the newest one's answer is used, so an older one can't undo a change.
    const seq = ++this.#libSeq;
    try {
      const lib = await api.libraryInfo();
      if (seq === this.#libSeq && !same(this.lib, lib)) this.lib = lib;
    } catch (e) {
      if (seq === this.#libSeq) this.fail(e);
    }
    if (ratings) void this.loadRatings();
  }

  /** ProtonDB ratings for the library's games, by key (cached on disk for a few days). */
  ratings = $state<Record<string, Rating>>({});
  /** SCSKiller's verdict per game ("src:id"); empty when it isn't installed. */
  scs = $state<Record<string, ScsStatus>>({});
  /** SCSKiller's window: running, and with Proton Manager's add-on (then compiles can be asked for). */
  scsWin = $state<ScsWindow | null>(null);
  scsStarting = $state(false);
  /** Compiling through SCSKiller is switched on in Settings and SCSKiller is installed. */
  get scsOn() {
    return !!this.ov?.settings.scskiller_compile && !!this.scsWin?.installed;
  }

  async loadScsWindow() {
    try {
      const w = await api.scskillerWindow();
      if (!same(this.scsWin, w)) this.scsWin = w;
    } catch {
      // only a check
    }
    // while SCSKiller compiles, follow its queue every 2 seconds
    if (this.scsOn && this.scsQueue && !this.#scsPoll) {
      this.#scsPoll = setInterval(() => void this.loadScsWindow(), 2000);
    } else if ((!this.scsOn || !this.scsQueue) && this.#scsPoll) {
      clearInterval(this.#scsPoll);
      this.#scsPoll = null;
      void this.loadScs();
    }
  }
  #scsPoll: ReturnType<typeof setInterval> | null = null;

  async loadScs() {
    try {
      const s = await api.scskillerStatus();
      if (!same(this.scs, s)) this.scs = s;
    } catch {
      // only a check
    }
  }

  /** SCSKiller's queue while it has games left: how far it is, and the game compiling now. */
  get scsQueue() {
    const items = this.scsWin?.queue?.items ?? [];
    const finished = (s: string) => s === "Done" || s === "Failed" || s === "Stopped";
    if (!items.some((i) => !finished(i.stage))) return null;
    const now = items.find((i) => !finished(i.stage) && i.stage !== "Waiting") ?? null;
    const name = (id: string) => {
      const k = Object.entries(this.scs).find(([, s]) => s.key === id)?.[0];
      return this.games.find((g) => key(g) === k)?.name ?? id;
    };
    return {
      running: !!this.scsWin?.queue?.running,
      total: items.length,
      finished: items.filter((i) => finished(i.stage)).length,
      current: now ? name(now.id) : "",
      stage: now?.stage ?? "Waiting",
      percent: now && now.total > 0 ? Math.floor((now.done / now.total) * 100) : null,
    };
  }

  async stopScsQueue() {
    try {
      await api.scskillerStop();
      this.note("Stopping SCSKiller's compile queue", "info");
      void this.loadScsWindow();
    } catch (e) {
      this.fail(e);
    }
  }

  /** Start SCSKiller with the add-on, or restart it when it runs without; then wait for it to answer. */
  async startScskiller() {
    this.scsStarting = true;
    try {
      await api.scskillerStart();
      for (let i = 0; i < 40; i++) {
        await new Promise((r) => setTimeout(r, 1500));
        await this.loadScsWindow();
        if (this.scsWin?.connected) break;
      }
      if (!this.scsWin?.connected) this.fail("SCSKiller started, but the add-on is not responding. See ~/.cache/proton-manager/scskiller-hook.log");
    } catch (e) {
      this.fail(e);
    } finally {
      this.scsStarting = false;
    }
  }

  /** Have SCSKiller compile one game's shaders (only offered when it needs it). */
  async compile(g: Game) {
    try {
      await api.scsCompile([{ src: g.src, id: g.id }]);
      this.note(`Added ${g.name} to SCSKiller's compile queue`, "ok");
      void this.loadScsWindow();
    } catch (e) {
      this.fail(e);
    }
  }

  /** Have SCSKiller compile every game's shaders, already compiled ones too. */
  async compileAll() {
    const n = Object.values(this.scs).filter((s) => s.state !== "unsupported").length;
    const ok = await this.confirm(
      `Compile shaders for all ${n} games?`,
      `All games are added to SCSKiller's compile queue, including games already compiled. This may take a long time.`,
      "Compile all",
    );
    if (!ok) return;
    try {
      const sent = await api.scsCompile();
      this.note(`Added ${sent} games to SCSKiller's compile queue`, "ok");
      void this.loadScsWindow();
    } catch (e) {
      this.fail(e);
    }
  }
  /** A build is being put back on an earlier release. */
  rollingBack = $state("");
  /** Settings › Disk space: the last measurement (kept while the app runs) and when it was taken. */
  storage = $state<StorageItem[] | null>(null);
  storageAt = 0;
  #rating = false;
  async loadRatings() {
    if (this.#rating) return;
    const games = this.games.filter((g) => g.src === "steam" || g.src === "pm");
    if (!games.length) return;
    this.#rating = true;
    try {
      const appid = (g: Game) => (g.src === "steam" ? g.id : this.lib?.games.find((x) => x.id === g.id)?.steam_appid || undefined);
      const r = await api.protondbRatings(games.map((g) => ({ key: key(g), name: g.name, appid: appid(g) })));
      if (!same(this.ratings, r)) this.ratings = r;
      // Steam matches found just now were saved with the game: pick them up.
      if (this.lib?.games.some((x) => !x.steam_appid && this.ratings[`pm:${x.id}`]?.appid)) void this.loadLibrary(false);
    } catch {
      // Ratings are a nicety; no network just means no tags.
    } finally {
      this.#rating = false;
    }
  }

  /** Start a game: Steam's through Steam, Proton Manager's through umu-run. */
  async play(g: Game) {
    try {
      await api.play(g.src, g.id);
      this.flash(g.src === "steam" ? `Starting ${g.name} through Steam…` : `Starting ${g.name}…`);
      this.note(`Started ${g.name}${g.src === "steam" ? " (through Steam)" : ""}`, "ok");
      if (g.src === "pm" && this.lib) this.lib = { ...this.lib, running: [...this.lib.running, g.id] };
    } catch (e) {
      this.fail(e);
    }
  }

  /** Stop a game Proton Manager started (and everything it started). */
  async stop(g: { id: string; name: string }) {
    try {
      await api.stopGame(g.id);
      this.note(`Stopped ${g.name}`, "ok");
    } catch (e) {
      this.fail(e);
    }
    void this.loadLibrary();
  }

  /** " (sudo pacman -S …)" where that is how programs are installed */
  howToInstall(pkg: string): string {
    return this.has("pacman") ? ` (sudo pacman -S ${pkg})` : "";
  }

  /** Is this launcher (steam, heroic, lutris, faugus) or tool (mangohud, gamemode, umu, notify, pacman) installed? */
  has(launcher: string): boolean {
    return this.ov?.installed?.includes(launcher) ?? false;
  }

  /** A prefix backup or restore under way (it carries on when its panel closes): the game, and the backup restored ("" while backing up). */
  prefixJob = $state<{ id: string; file: string } | null>(null);

  /** For testing (PM_START): a library dialog to open: import, add or install. */
  libDialog = $state("");

  /** Pick an installer of yours (setup.exe, .msi) and run it, and nothing more: you install the
   *  game wherever you like, then add it as a game you have. */
  async runInstaller() {
    const last = localStorage.getItem("pm.installerDir") ?? undefined;
    const file = await openFile({ title: "Run an installer", defaultPath: last, filters: [{ name: "Installers", extensions: ["exe", "msi"] }, { name: "All files", extensions: ["*"] }] });
    if (typeof file !== "string") return;
    localStorage.setItem("pm.installerDir", file.slice(0, file.lastIndexOf("/")) || "/");
    try {
      await api.runInstaller(file);
      this.note(`Running ${file.split("/").pop()}. Once installed, add the game with Add a game.`, "ok");
      this.flash("Installer started");
    } catch (e) {
      this.fail(e);
    }
  }

  onInstallerExit(e: InstallerExit) {
    this.note(`${e.file.split("/").pop()} has closed. To play the installed game, add it with Add a game.`, "ok");
  }

  onGameExit(e: GameExit) {
    const name = this.lib?.games.find((g) => g.id === e.id)?.name ?? e.id;
    const mins = Math.round(e.seconds / 60);
    this.note(`${name} closed after ${mins < 1 ? "less than a minute" : `${mins} min`}${e.code ? ` (exit code ${e.code})` : ""}`, e.code ? "bad" : "info");
    void this.loadLibrary();
  }

  /** A game closed right after starting on a build updated since it last ran: offer to go back. */
  async onProtonSuspect(e: ProtonSuspect) {
    const build = this.builds.find((b) => b.dir === e.dir)?.display_name ?? e.dir.split("/").pop();
    const to = e.back_to || "the release before";
    const ok = await this.confirm(
      `${e.name} closed right after starting`,
      `${build} was updated to ${e.tag} since ${e.name} last ran successfully. Roll back to ${to}? This applies to every game using ${build} until a newer release is available.`,
      `Roll back to ${to}`,
    );
    if (!ok) return;
    try {
      const back = await api.rollBackBuild(e.dir, e.back_to);
      this.rollingBack = back;
      this.note(`Rolling ${build} back to ${back}…`, "info");
    } catch (err) {
      this.fail(err);
    }
  }

  onRolledBack(e: RolledBack) {
    this.rollingBack = "";
    if (e.ok) this.note(e.text, "ok");
    else this.fail(e.text);
    if (e.ok) this.flash(e.text);
    void this.refresh();
  }

  onPrefixCreated(e: PrefixEvent) {
    const s = new Set(this.creating);
    s.delete(e.id);
    this.creating = s;
    if (e.ok) this.note(`Created the prefix for ${e.name}`, "ok");
    else this.fail(`Could not create the prefix for ${e.name}: ${e.error}`);
    void this.refresh();
  }

  /** The folder of a build for Proton Manager's games: any copy works, so the first there is. */
  dirForLibrary(g: Group): string | undefined {
    return (this.copyFor(g, "steam") ?? this.copyFor(g, "heroic") ?? g.copies[0])?.dir;
  }

  /** What changes_stamp said at the last refresh: when it moves, something changed on disk. */
  stamp = $state(0);
  #seq = 0;
  #soon: ReturnType<typeof setTimeout> | null = null;

  /** Refresh shortly (changes made one after another are picked up together). */
  refreshSoon() {
    if (this.#soon) clearTimeout(this.#soon);
    this.#soon = setTimeout(() => {
      this.#soon = null;
      void this.refresh();
    }, 250);
  }

  /** Check whether anything changed on disk since the last refresh, and refresh if so. */
  async checkChanged() {
    try {
      const s = await api.changesStamp();
      if (s !== this.stamp) await this.refresh();
    } catch {
      // only a check
    }
  }

  /** Read SCSKiller's status again: a compile starting or finishing, a driver update. */
  checkScs() {
    void this.loadScs();
    void this.loadScsWindow();
  }

  async refresh() {
    if (this.#soon) {
      clearTimeout(this.#soon);
      this.#soon = null;
    }
    const seq = ++this.#seq;
    const lib = this.loadLibrary(false);
    try {
      // Taken first: anything changing while this reads is seen by the next check.
      const stamp = await api.changesStamp().catch(() => 0);
      const ov = await api.overview();
      // An older refresh finishing after a newer one mustn't put its older picture back.
      if (seq !== this.#seq) return;
      this.stamp = stamp;
      if (!same(this.ov, ov)) this.ov = ov;
      void lib.then(() => this.loadRatings());
      void this.loadScs();
      void this.loadScsWindow();
      // builds may have changed (installed, copied, removed, switched variant): re-check which need updating,
      // from the cached release lists (GitHub is asked at most every 20 minutes)
      void this.checkUpdates(false, true);
      const keys = new Set(this.games.map(key));
      const kept = [...this.selected].filter((k) => keys.has(k));
      if (kept.length !== this.selected.size) this.selected = new Set(kept);
    } catch (e) {
      if (seq === this.#seq) this.fail(e);
    } finally {
      this.loading = false;
    }
  }

  toggle(k: string, on?: boolean) {
    const s = new Set(this.selected);
    if (on ?? !s.has(k)) s.add(k);
    else s.delete(k);
    this.selected = s;
  }

  setSelection(keys: string[]) {
    this.selected = new Set(keys);
  }

  /** Open a web page in the browser. */
  openLink(url: string) {
    api.openLink(url).catch(() => this.fail(`Could not open ${url}. Check that a web browser is set as the default.`));
  }

  /** Show a file or folder in the file manager. */
  showInFolder(path: string) {
    revealItemInDir(path).catch(() => this.fail(`Could not show ${path}. It may have been moved, or no file manager is set as the default.`));
  }

  note(text: string, tone: "ok" | "bad" | "info" = "info") {
    this.log = [{ at: new Date(), text, tone }, ...this.log].slice(0, 200);
  }

  flash(text: string, tone: "ok" | "bad" = "ok") {
    this.toast = { text, tone };
    const mine = this.toast;
    setTimeout(() => {
      if (this.toast === mine) this.toast = null;
    }, tone === "bad" ? 9000 : 4000);
  }

  fail(e: unknown) {
    const text = typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
    this.flash(text, "bad");
    this.note(text, "bad");
  }

  confirm(title: string, body: string, confirm: string): Promise<boolean> {
    return new Promise((resolve) => {
      this.ask = { title, body, confirm, resolve };
    });
  }

  /** A confirm dialog with checkboxes: which were ticked (by id), or null if cancelled. */
  choose(title: string, body: string, confirm: string, options: AskOption[]): Promise<Record<string, boolean> | null> {
    return new Promise((resolve) => {
      this.ask = {
        title,
        body,
        confirm,
        options,
        resolve: (ok) => resolve(ok ? Object.fromEntries((this.ask?.options ?? options).map((o) => [o.id, o.checked && !o.disabled])) : null),
      };
    });
  }

  /** Back up all under way: how far along (null when none is). */
  backupProgress = $state<BackupProgress | null>(null);
  /** Moves on whenever backups were made, restored or deleted, so lists of them reload. */
  backupsChanged = $state(0);

  /** Back up every game's prefix now, as the schedule does. */
  async backupAllNow() {
    if (this.backupProgress) return;
    this.backupProgress = { done: 0, total: 0, name: "" };
    try {
      const r = await api.backupAll();
      if (r.error) this.fail(r.error);
      else {
        const parts = [`${r.made} backed up${r.made ? ` (${bytes(r.size)})` : ""}`];
        if (r.unchanged) parts.push(`${r.unchanged} unchanged since their last backup`);
        if (r.failed.length) parts.push(`${r.failed.length} failed`);
        if (r.skipped.length) parts.push(`${r.skipped.length} skipped`);
        const text = `${r.cancelled ? "Backups cancelled" : "Prefix backups"}: ${parts.join(", ")}`;
        this.flash(text, r.failed.length ? "bad" : "ok");
        this.note(text, r.failed.length ? "bad" : "ok");
        for (const f of r.failed) this.note(`Backup failed: ${f}`, "bad");
        for (const s of r.skipped) this.note(`Not backed up: ${s}`);
      }
    } catch (e) {
      this.fail(e);
    } finally {
      this.backupProgress = null;
      this.backupsChanged++;
    }
  }

  onBackupProgress(p: BackupProgress) {
    if (this.backupProgress) this.backupProgress = p;
  }

  /** MangoHud / GameMode toggles waiting for Steam or Heroic to close, by game key. */
  pendingWraps = $state<Record<string, PendingWrap>>({});
  pendingWrapCount = $derived(Object.values(this.pendingWraps).reduce((n, p) => n + WRAPS.filter((w) => p[w] !== undefined).length, 0));

  /** DLSS, FSR and XeSS each game ships, by game key (scanned in the background). */
  upscalers = $state<Record<string, Found>>({});
  upscalersLoaded = $state(false);
  async loadUpscalers(force = false) {
    try {
      this.upscalers = await api.upscalers(force);
    } catch (e) {
      this.note(`Could not scan for upscalers: ${e}`, "bad");
    } finally {
      this.upscalersLoaded = true;
    }
  }

  /** The value OptiScaler is turned on with: nightly where the game's Proton can fetch nightlies, else 1. */
  optiscalerValue(g: Game): string {
    return this.builds.find((b) => b.dir === g.proton_dir)?.optiscaler_nightly ? "nightly" : "1";
  }
  /** The game's Proton reads PROTON_USE_OPTISCALER. */
  optiscalerWorks(g: Game): boolean {
    return this.buildReads(g, "PROTON_USE_OPTISCALER");
  }
  /** The installed Proton builds that read this option, by name ("GE-Proton, Proton-CachyOS"). */
  buildsWith(k: string): string {
    return this.groups.filter((gr) => gr.copies.some((c) => this.builds.find((b) => b.dir === c.dir)?.options.some((o) => o.key === k))).map((gr) => gr.label).join(", ");
  }
  /** The game's Proton reads this option. */
  buildReads(g: Game, k: string): boolean {
    return !!this.builds.find((b) => b.dir === g.proton_dir)?.options.some((o) => o.key === k);
  }
  /** A game's launch settings, as Game settings counts them and the game's panel lists them: its own
   * variables, a gamescope wrapper, the rest of Steam's launch options, and options on for all games
   * that it gets from its build (its own value wins). Variables with a switch of their own (MangoHud,
   * OptiScaler, and ML frame generation where the GPU runs it) are left out: the switch shows them. */
  launchSettings(g: Game): LaunchItem[] {
    const switched = ["MANGOHUD", "PROTON_USE_OPTISCALER", ...(this.mlfgGpu ? ["PROTON_MLFG_UPGRADE"] : [])];
    const show = (k: string, v: string) => `${k}=${v}`;
    const own = g.env.filter(([k]) => !switched.includes(k));
    const global = Object.entries(this.builds.find((b) => b.dir === g.proton_dir)?.global ?? {}).filter(([k]) => !switched.includes(k) && !g.env.some(([gk]) => gk === k));
    const on = this.ov?.settings.global_options ?? {};
    return [
      ...own.map(([k, v]) => ({ key: k, text: show(k, v), kind: on[k] && on[k].value !== v ? ("override" as const) : ("own" as const) })),
      ...(g.gamescope ? [{ key: "gamescope", text: "gamescope", kind: "wrap" as const }] : []),
      ...(g.extra ? [{ key: "", text: g.extra, kind: "extra" as const }] : []),
      ...global.map(([k, v]) => ({ key: k, text: show(k, v), kind: "all" as const })),
    ];
  }

  /** Does the game get this All games option through its Proton build (rather than only its own launch options)? */
  getsFromBuild(g: Game, k: string): boolean {
    const v = this.ov?.settings.global_options[k]?.value;
    return v !== undefined && this.builds.find((b) => b.dir === g.proton_dir)?.global?.[k] === v;
  }

  /** The change that makes a game follow an All games option again: its own value goes when its build
   * gives it the option, else (a Proton that doesn't read Proton Manager's files) it's set on the game. */
  followAll(g: Game, k: string): { set: [string, string][]; remove: string[] } {
    const v = this.ov?.settings.global_options[k]?.value ?? "1";
    return this.getsFromBuild(g, k) ? { set: [], remove: [k] } : { set: [[k, v]], remove: [] };
  }

  /** An AMD GPU that can run ML frame generation (RDNA 3 emulated, RDNA 4 native). */
  get mlfgGpu(): number | null {
    const gfx = this.ov?.system.amd_gfx ?? null;
    return gfx !== null && gfx >= 11 ? gfx : null;
  }

  /** What the toggle shows: the waiting change if there is one, else what the game has now. */
  wrapOn(g: Game, w: Wrap): boolean {
    const p = this.pendingWraps[key(g)]?.[w];
    return p === undefined ? g[w] : p !== false;
  }

  /** The launch change for one toggle. */
  private wrapChange(g: Game, w: Wrap, on: boolean): LaunchChange {
    const ch: LaunchChange = { set: [], remove: [], mangohud: null, gamemode: null };
    if (w === "optiscaler") {
      if (on) ch.set.push(["PROTON_USE_OPTISCALER", this.optiscalerValue(g)]);
      else ch.remove.push("PROTON_USE_OPTISCALER");
    } else if (w === "mlfg") {
      if (on) ch.set.push(["PROTON_MLFG_UPGRADE", "1"]);
      else ch.remove.push("PROTON_MLFG_UPGRADE");
    } else ch[w] = on;
    return ch;
  }

  private queueWrap(g: Game, w: Wrap, on: boolean) {
    const k = key(g);
    const p: PendingWrap = { ...(this.pendingWraps[k] ?? { target: { src: g.src, id: g.id }, name: g.name }) };
    if (on === g[w]) delete p[w];
    else if (w === "optiscaler") p.optiscaler = on ? this.optiscalerValue(g) : false;
    else p[w] = on;
    const n = { ...this.pendingWraps };
    if (WRAPS.every((x) => p[x] === undefined)) delete n[k];
    else n[k] = p;
    this.pendingWraps = n;
  }

  /** Flip MangoHud or GameMode for one game: at once if its launcher is closed, otherwise queued. */
  async toggleWrap(g: Game, w: Wrap) {
    const on = !this.wrapOn(g, w);
    // Proton Manager's own games are written straight away: no launcher to close
    const running = g.src === "steam" ? this.ov?.steam_running : g.src === "heroic" ? this.ov?.heroic_running : false;
    if (running || this.pendingWraps[key(g)]) {
      this.queueWrap(g, w, on);
      return;
    }
    try {
      await api.applyLaunch([{ src: g.src, id: g.id }], this.wrapChange(g, w, on));
      this.note(`${WRAP_NAMES[w]} ${on ? "on" : "off"} for ${g.name}${w === "optiscaler" && on ? ` (PROTON_USE_OPTISCALER=${this.optiscalerValue(g)})` : ""}`, "ok");
    } catch (e) {
      // The launcher started since the last refresh: keep the change for later.
      if (/running/i.test(String(e))) this.queueWrap(g, w, on);
      else this.fail(e);
    }
    await this.refresh();
  }

  /** Whether a switch's program is installed. MangoHud and GameMode are only mentioned when they are. */
  toolOk(w: Wrap): boolean {
    return w === "mangohud" || w === "gamemode" ? this.has(w) : true;
  }

  /** Steam and Heroic games that still start MangoHud or GameMode although it is not installed:
   * their launcher cannot start them. (Proton Manager's own games run without it.) */
  stranded(w: "mangohud" | "gamemode"): Game[] {
    if (!this.ov || this.toolOk(w)) return [];
    return this.games.filter((g) => g.src !== "pm" && g[w]);
  }

  /** Turn a missing tool off for the games that still use it. */
  async turnOffMissing(w: "mangohud" | "gamemode") {
    const targets = this.stranded(w).map((g) => ({ src: g.src, id: g.id }));
    if (!targets.length || !(await this.readyToWrite(targets))) return;
    this.busy = true;
    try {
      await api.applyLaunch(targets, { set: [], remove: [], mangohud: w === "mangohud" ? false : null, gamemode: w === "gamemode" ? false : null });
      this.note(`${WRAP_NAMES[w]} turned off for ${targets.length} game${targets.length === 1 ? "" : "s"}`, "ok");
    } catch (e) {
      this.fail(e);
    } finally {
      this.busy = false;
    }
    await this.reopenLaunchers();
    await this.refresh();
  }

  /** Set a game's own MangoHud frame rate limit (0: unlimited), or null to follow MangoHud.conf. */
  async setFpsCap(g: Game, cap: number | null) {
    const target = { src: g.src, id: g.id };
    const value = withCap(g.env.find(([k]) => k === FPS_VAR)?.[1], cap);
    const ch: LaunchChange = { set: value === null ? [] : [[FPS_VAR, value]], remove: value === null ? [FPS_VAR] : [], mangohud: null, gamemode: null };
    if (!(await this.readyToWrite([target]))) return;
    this.busy = true;
    try {
      await api.applyLaunch([target], ch);
      this.note(cap === null ? `${g.name} uses the global frame rate limit` : `Frame rate limit for ${g.name}: ${capLabel(cap)}`, "ok");
    } catch (e) {
      this.fail(e);
    } finally {
      this.busy = false;
    }
    await this.reopenLaunchers();
    await this.refresh();
  }

  /** Write every waiting toggle (restarting Steam or Heroic around it, after asking). */
  async applyWraps() {
    const items = Object.values(this.pendingWraps);
    if (!items.length || !(await this.readyToWrite(items.map((p) => p.target)))) return;
    // applyLaunch takes one change for many games: group games wanting the same change.
    const byChange = new Map<string, { ch: LaunchChange; targets: Target[] }>();
    for (const p of items) {
      const ch: LaunchChange = { set: [], remove: [], mangohud: p.mangohud ?? null, gamemode: p.gamemode ?? null };
      if (typeof p.optiscaler === "string") ch.set.push(["PROTON_USE_OPTISCALER", p.optiscaler]);
      else if (p.optiscaler === false) ch.remove.push("PROTON_USE_OPTISCALER");
      if (p.mlfg === true) ch.set.push(["PROTON_MLFG_UPGRADE", "1"]);
      else if (p.mlfg === false) ch.remove.push("PROTON_MLFG_UPGRADE");
      const k = JSON.stringify(ch);
      if (!byChange.has(k)) byChange.set(k, { ch, targets: [] });
      byChange.get(k)!.targets.push(p.target);
    }
    this.busy = true;
    try {
      for (const { ch, targets } of byChange.values()) await api.applyLaunch(targets, ch);
      const n = this.pendingWrapCount;
      this.note(`Applied ${n} change${n === 1 ? "" : "s"}: ${items.map((p) => p.name).join(", ")}`, "ok");
      this.flash(`Applied ${n} change${n === 1 ? "" : "s"}`);
      this.pendingWraps = {};
    } catch (e) {
      this.fail(e);
    } finally {
      this.busy = false;
    }
    await this.reopenLaunchers();
    await this.refresh();
  }

  discardWraps() {
    this.pendingWraps = {};
  }

  /** Launchers closed for a change, to start again once it's written. */
  private toReopen = new Set<"steam" | "heroic">();

  /**
   * Steam and Heroic write their own copy of their settings back, so they must be closed while
   * games' settings change. If one is running, ask, close it, and remember to start it again:
   * call reopenLaunchers() once the change is written (or failed).
   */
  async readyToWrite(targets: Target[]): Promise<boolean> {
    await this.refresh();
    const ov = this.ov;
    if (!ov) return false;
    const heroic = targets.some((t) => t.src === "heroic") && ov.heroic_running;
    const steam = targets.some((t) => t.src === "steam") && ov.steam_running;
    if (!heroic && !steam) return true;
    const who = [steam && "Steam", heroic && "Heroic"].filter(Boolean).join(" and ");
    const ok = await this.confirm(
      `Restart ${who}?`,
      `${who} must be closed to apply this change. Proton Manager will close ${steam && heroic ? "them" : "it"}, apply the change and restart ${steam && heroic ? "them" : "it"}.`,
      `Restart ${who} and apply`,
    );
    if (!ok) return false;
    this.busy = true;
    try {
      if (heroic) {
        this.busyText = "Closing Heroic…";
        if (!(await api.closeHeroic())) {
          this.flash("Heroic did not close. Quit it from its tray icon and try again.", "bad");
          return false;
        }
        this.toReopen.add("heroic");
      }
      if (steam) {
        this.busyText = "Closing Steam…";
        if (!(await api.closeSteam())) {
          this.flash("Steam did not close. Close it and try again.", "bad");
          await this.reopenLaunchers();
          return false;
        }
        this.toReopen.add("steam");
      }
      return true;
    } finally {
      this.busy = false;
      this.busyText = "";
    }
  }

  /** Start again whatever readyToWrite closed. */
  async reopenLaunchers() {
    const which = [...this.toReopen];
    this.toReopen.clear();
    for (const l of which) {
      const name = l === "steam" ? "Steam" : "Heroic";
      try {
        await (l === "steam" ? api.startSteam() : api.startHeroic());
        this.note(`Restarted ${name}`, "ok");
      } catch (e) {
        this.note(`Could not restart ${name}: ${e}`, "bad");
        this.flash(`Could not restart ${name}. Start it manually.`, "bad");
      }
    }
    if (which.length) setTimeout(() => this.refresh(), 4000);
  }


  async sync(only: Target[] | null) {
    if (this.syncing) return;
    try {
      this.syncing = true;
      this.live = {};
      this.syncCurrent = "";
      const keys = only ? new Set(only.map(key)) : null;
      this.syncTotal = this.games.filter((g) => g.state === "update" && (!keys || keys.has(key(g)))).length;
      await api.syncNow(only);
    } catch (e) {
      this.syncing = false;
      this.fail(e);
    }
  }

  installing = $derived(this.installs.some((i) => !i.done));

  onInstall(e: InstallEvent) {
    const rest = this.installs.filter((i) => i.job !== e.job);
    this.installs = [e, ...rest].slice(0, 8);
    if (!e.done) return;
    const name = `${e.source} ${e.tag}`;
    if (e.error) {
      this.fail(`Could not install ${name}: ${e.error}`);
    } else {
      this.note(`Installed ${name} in ${e.dir}`, "ok");
      this.flash(`Installed ${e.dir?.split("/").pop()}`);
    }
    this.refresh();
  }

  /** quiet: for background re-checks, don't report errors (offline etc.). */
  async checkUpdates(force: boolean, quiet = false) {
    try {
      const r = await api.checkUpdates(force);
      if (!same(this.updates, r.updates)) this.updates = r.updates;
      if (!quiet) for (const e of r.errors) this.note(e, "bad");
      return r;
    } catch (e) {
      if (!quiet) this.fail(e);
    }
  }

  async install(req: Parameters<typeof api.installBuild>[0]) {
    try {
      const job = await api.installBuild(req);
      this.installs = [{ job, source: req.source, tag: req.tag, progress: { phase: "starting", done: 0, total: 0 }, done: false, error: null, dir: null }, ...this.installs];
      this.note(`Installing ${req.source} ${req.tag}${req.latest ? " as Latest" : ""}…`);
    } catch (e) {
      this.fail(e);
    }
  }

  onSyncEvent(e: SyncEvent) {
    if (e.kind === "log") {
      if (!e.line.startsWith("updated") && !e.line.startsWith("FAILED")) this.note(e.line);
      return;
    }
    const k = `${e.src}:${e.id}`;
    this.live = { ...this.live, [k]: e.kind };
    if (e.kind === "updating") this.syncCurrent = e.name;
    if (e.kind === "updated") this.note(`${e.name}: prefix updated (${e.secs}s)`, "ok");
    if (e.kind === "failed") this.note(`${e.name}: prefix update failed. ${e.error.split("\n").slice(-2).join(" ")}`, "bad");
  }
}

export const app = new AppState();
