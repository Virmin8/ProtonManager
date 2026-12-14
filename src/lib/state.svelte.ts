import { api, key, type Build, type Found, type Game, type InstallEvent, type LaunchChange, type Launcher, type Overview, type SyncEvent, type Target, type UpdateInfo } from "./api";

/** One Proton build, with each launcher's own copy of it (same folder name). */
export interface Group {
  name: string;
  label: string;
  copies: Build[];
}

export type View = { name: "games" } | { name: "builds" } | { name: "launch" } | { name: "build"; dir: string } | { name: "settings" } | { name: "guide"; build?: string } | { name: "install"; source?: string };

export type Wrap = "mangohud" | "gamemode" | "optiscaler" | "mlfg";
export const WRAP_NAMES: Record<Wrap, string> = { mangohud: "MangoHud", gamemode: "GameMode", optiscaler: "OptiScaler", mlfg: "ML frame generation" };
const WRAPS: Wrap[] = ["mangohud", "gamemode", "optiscaler", "mlfg"];
/** optiscaler holds the value to write (or false to take it off). */
export interface PendingWrap { target: Target; name: string; mangohud?: boolean; gamemode?: boolean; optiscaler?: string | false; mlfg?: boolean }

export interface Ask {
  title: string;
  body: string;
  confirm: string;
  resolve: (ok: boolean) => void;
}

class AppState {
  ov = $state<Overview | null>(null);
  /** A setting to add in Launch settings when it opens (from the guide). */
  stageVar = $state<{ key: string; value: string } | null>(null);
  loading = $state(true);
  view = $state<View>({ name: "games" });
  activityOpen = $state(false);
  selected = $state<Set<string>>(new Set());
  syncing = $state(false);
  /** Testing (PM_START=open): show every group of the games list opened. */
  expandAll = $state(false);
  /** While syncing: how many prefixes it set out to update, and the game being updated now. */
  syncTotal = $state(0);
  syncCurrent = $state("");
  live = $state<Record<string, string>>({});
  /** Prefix updates finished in this run, and how many it has (the list may have been slightly out of date when it started). */
  syncDone = $derived(Object.values(this.live).filter((s) => s === "updated" || s === "failed").length);
  syncOf = $derived(Math.max(this.syncTotal, Object.keys(this.live).length));
  /** What the "Working…" badge says. */
  busyText = $state("");
  /** Per-game live sync state ("updating" | "updated" | "failed"), by key(). */
  log = $state<{ at: Date; text: string; tone: "ok" | "bad" | "info" }[]>([]);
  toast = $state<{ text: string; tone: "ok" | "bad" } | null>(null);
  ask = $state<Ask | null>(null);
  busy = $state(false);
  /** Running or finished installs, newest first. */
  installs = $state<InstallEvent[]>([]);
  updates = $state<UpdateInfo[]>([]);
  /** The build the uninstall dialog is open for. */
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
      `It isn't installed for ${this.launcherApps(launcher)} yet. Proton Manager copies it into that launcher's own folder (${this.launchers.find((l) => l.id === launcher)?.dir}).`,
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

  async refresh() {
    try {
      this.ov = await api.overview();
      // builds may have changed (installed, copied, removed, switched variant): re-check which need updating,
      // from the cached release lists (GitHub is asked at most every 20 minutes)
      void this.checkUpdates(false, true);
      const keys = new Set(this.games.map(key));
      this.selected = new Set([...this.selected].filter((k) => keys.has(k)));
    } catch (e) {
      this.fail(e);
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

  /** Before writing launcher files: Steam must be closed for Steam games, Heroic for Heroic games. */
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
      this.note(`Couldn't look for upscalers: ${e}`, "bad");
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
  /** The game's Proton reads this option. */
  buildReads(g: Game, k: string): boolean {
    return !!this.builds.find((b) => b.dir === g.proton_dir)?.options.some((o) => o.key === k);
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
    const running = g.src === "steam" ? this.ov?.steam_running : this.ov?.heroic_running;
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
      this.note(`Applied ${n} game setting change${n === 1 ? "" : "s"}: ${items.map((p) => p.name).join(", ")}`, "ok");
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
      `${who} ${steam && heroic ? "have" : "has"} to be closed while ${steam && heroic ? "their" : "its"} settings change, or ${steam && heroic ? "they write their" : "it writes its"} own copy back. Proton Manager closes ${steam && heroic ? "them" : "it"}, saves the change, then starts ${steam && heroic ? "them" : "it"} again.` +
        (heroic ? " Closing Heroic's window isn't enough on its own: it keeps running in the tray." : ""),
      `Restart ${who} and apply`,
    );
    if (!ok) return false;
    this.busy = true;
    try {
      if (heroic) {
        this.busyText = "Closing Heroic…";
        if (!(await api.closeHeroic())) {
          this.flash("Heroic didn't quit within 20 seconds. Quit it from its tray icon and try again.", "bad");
          return false;
        }
        this.toReopen.add("heroic");
      }
      if (steam) {
        this.busyText = "Closing Steam…";
        if (!(await api.closeSteam())) {
          this.flash("Steam didn't close within 40 seconds. Close it and try again.", "bad");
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
        this.note(`Started ${name} again`, "ok");
      } catch (e) {
        this.note(`Couldn't start ${name} again: ${e}`, "bad");
        this.flash(`Couldn't start ${name} again. Start it yourself.`, "bad");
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
      this.fail(`Installing ${name} failed: ${e.error}`);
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
      this.updates = r.updates;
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
