<script lang="ts">
  import { onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api, type AudioCard, type LibPrefs, type ServiceStatus } from "./api";
  import { app } from "./state.svelte";
  import BackupSettings from "./BackupSettings.svelte";
  import Storage from "./Storage.svelte";
  import { theme, type Look, type Mode } from "./theme.svelte";
  const LOOK_NAMES: [Look, string][] = [["classic", "Classic"], ["flat", "Flat"]];
  const MODE_NAMES: [Mode, string][] = [["system", "System"], ["light", "Light"], ["dark", "Dark"]];

  let st = $state<ServiceStatus | null>(null);
  let disablePP = $state(true);
  let log = $state<string[]>([]);

  const LABELS: Record<string, [string, string]> = {
    "proton-prefix-sync.path": ["Sync after changes", "Updates prefixes when a Proton build or a game's Proton setting changes."],
    "proton-prefix-sync.timer": ["Sync every 6 hours", "Catches any change that was missed."],
    "proton-manager-update.timer": ["Keep Latest builds updated", "Checks every hour, updates the Latest folders in place, then updates prefixes."],
  };

  // Sound while playing: a device and profile games get, put back when the last game closes
  let cards = $state<AudioCard[]>([]);
  const gameAudio = $derived(app.ov?.settings.game_audio ?? null);
  let audioCard = $state("");
  $effect(() => {
    audioCard = gameAudio?.card ?? "";
  });
  const chosenCard = $derived(cards.find((c) => c.name === audioCard));
  async function setGameAudio(card: string, profile: string) {
    try {
      await api.setGameAudio(card, profile);
      const c = cards.find((x) => x.name === card);
      app.note(card ? `While a game runs: ${c?.description ?? card}, ${c?.profiles.find((p) => p.name === profile)?.description ?? profile}` : "Sound device switching for games turned off", "ok");
    } catch (e) {
      app.fail(e);
    }
    await app.refresh();
  }
  function pickCard(card: string) {
    audioCard = card;
    if (!card) return setGameAudio("", "");
    // keep the profile when it exists on the new device, else wait for one to be chosen
    const c = cards.find((x) => x.name === card);
    const p = c?.profiles.find((x) => x.name === gameAudio?.profile);
    if (p) setGameAudio(card, p.name);
  }

  async function load() {
    api.audioCards().then((c) => (cards = c)).catch(() => (cards = []));
    try {
      st = await api.serviceStatus();
    } catch (e) {
      app.fail(e);
    }
  }
  onMount(load);

  const ready = $derived(st && st.installed && st.service_uses_app && st.menu_entry);

  // --- startup and library ---
  let rootDraft = $state<string | null>(null);
  async function setPrefs(ch: Partial<LibPrefs>) {
    if (!app.lib) return;
    try {
      await api.setLibraryPrefs({ ...app.lib.prefs, ...ch });
      await app.loadLibrary();
    } catch (e) {
      app.fail(e);
    }
  }
  // MangoHud frame rate limit for every game with MangoHud on (fps_limit in MangoHud.conf)
  const fpsLimit = $derived(app.ov?.mangohud_fps_limit ?? null);
  let fpsDraft = $state<string | null>(null);
  async function saveFps() {
    const v = (fpsDraft ?? "").trim();
    fpsDraft = null;
    const n = v === "" ? 0 : Math.round(Number(v));
    if (!Number.isFinite(n) || n < 0) return app.flash("Enter a whole number of frames per second, or 0 for unlimited.", "bad");
    if (n === fpsLimit) return;
    try {
      await api.setMangohudFpsLimit(n);
      app.note(n ? `Global frame rate limit: ${n} FPS` : "Global frame rate limit removed", "ok");
    } catch (e) {
      app.fail(e);
    }
    await app.refresh();
  }
  let keyDraft = $state("");
  let keyBusy = $state(false);
  async function saveKey(k: string) {
    keyBusy = true;
    try {
      await api.setSteamgriddbKey(k);
      keyDraft = "";
      await app.loadLibrary();
      app.note(k ? "SteamGridDB key saved. Find cover art now shows covers from SteamGridDB." : "SteamGridDB key removed", "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      keyBusy = false;
    }
  }
  async function setStartup(on: boolean) {
    try {
      await api.setAutostart(on);
      await app.loadLibrary();
      app.note(on ? "Proton Manager starts when you log in" : "Proton Manager no longer starts when you log in", "ok");
    } catch (e) {
      app.fail(e);
    }
  }
  /** How it opens at login: the window, minimized, or only its tray icon (which turns the tray on). */
  const startMode = $derived(app.lib?.prefs.start_in_tray && app.lib.prefs.tray ? "tray" : app.lib?.prefs.start_minimized ? "min" : "window");
  function setStartMode(m: string) {
    void setPrefs(m === "tray" ? { start_in_tray: true, start_minimized: false, tray: true } : { start_in_tray: false, start_minimized: m === "min" });
  }
  const defaultGroup = $derived(app.groups.find((g) => g.copies.some((c) => c.dir === app.lib?.default_proton))?.name ?? "");

  async function setup() {
    try {
      app.busy = true;
      log = await api.setupServices(disablePP);
      log.forEach((l) => app.note(l, "ok"));
      app.flash("Background services set up");
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
      await load();
    }
  }

  const needUpdate = $derived(app.games.filter((g) => g.state === "update").length);
  const doneNow = $derived(Object.values(app.live).filter((s) => s === "updated" || s === "failed").length);
  const failedNow = $derived(Object.values(app.live).filter((s) => s === "failed").length);
  // the list may have been slightly out of date when the run started
  const total = $derived(Math.max(app.syncTotal, Object.keys(app.live).length));
  const position = $derived(Math.min(doneNow + 1, total));

  async function setOption(k: "hide_wineboot" | "notify" | "own_shader_cache" | "tidy_shader_caches" | "scskiller_compile" | "start_scskiller", v: boolean) {
    try {
      await api.saveSettings({ [k]: v });
      await app.refresh();
      // switched on: start SCSKiller with the add-on, unless it is open already (the sidebar restarts it)
      if (k === "scskiller_compile" && v && app.ov?.settings.start_scskiller && app.scsWin && !app.scsWin.running) await app.startScskiller();
    } catch (e) {
      app.fail(e);
    }
  }

  async function toggle(unit: string, on: boolean) {
    try {
      app.busy = true;
      await api.setUnit(unit, on);
      app.note(`${unit} ${on ? "enabled" : "disabled"}`, "ok");
    } catch (e) {
      app.fail(e);
    } finally {
      app.busy = false;
      await load();
    }
  }
</script>

<div class="page">
  <div class="row">
    <h1 class="title">Settings</h1>
  </div>

  <section class="card" aria-labelledby="look-h">
    <header class="sec-head"><div class="col" style="gap:4px"><h2 id="look-h">Appearance</h2><p class="small muted">How Proton Manager looks. Saved on this computer.</p></div></header>
    <div class="sec-row">
      <span class="txt"><span class="lbl">Look</span><span class="small muted">Classic is the original design. Flat is quieter, with thin lines instead of shadows.</span></span>
      <div class="looks" role="radiogroup" aria-label="Look">
        {#each LOOK_NAMES as [id, name] (id)}
          <button class="lookbtn" role="radio" aria-checked={theme.look === id} class:on={theme.look === id} onclick={() => theme.set(id, theme.mode)}>
            <span class="swatch {id}" class:dark={theme.isDark} aria-hidden="true"><span></span><span></span><span></span></span>
            {name}
          </button>
        {/each}
      </div>
    </div>
    <div class="sec-row">
      <span class="txt"><span class="lbl">Mode</span><span class="small muted">{theme.mode === "system" ? `Follows the desktop setting (currently ${theme.systemDark ? "dark" : "light"})` : "Always light or always dark, regardless of the desktop setting"}</span></span>
      <div class="seg" role="radiogroup" aria-label="Mode">
        {#each MODE_NAMES as [id, name] (id)}
          <button role="radio" aria-checked={theme.mode === id} class:on={theme.mode === id} onclick={() => theme.set(theme.look, id)}>{name}</button>
        {/each}
      </div>
    </div>
  </section>

  {#if app.lib}
    {@const lib = app.lib}
    <section class="card" aria-labelledby="start-h">
      <header class="sec-head"><div class="col" style="gap:4px"><h2 id="start-h">Startup and games</h2><p class="small muted">How Proton Manager starts, and where the games it runs keep their prefixes.</p></div></header>
      <label class="sec-row">
        <span class="txt"><span class="lbl">Start when I log in</span><span class="small muted">Adds Proton Manager to the desktop's autostart programs</span></span>
        <input class="switch" type="checkbox" checked={lib.autostart} onchange={(e) => setStartup(e.currentTarget.checked)} />
      </label>
      <label class="sec-row" class:dim={!lib.autostart}>
        <span class="txt"><span class="lbl">When it starts at login</span><span class="small muted">Opening Proton Manager manually always shows the window</span></span>
        <select class="field" value={startMode} onchange={(e) => setStartMode(e.currentTarget.value)}>
          <option value="window">Open the window</option>
          <option value="min">Open minimized</option>
          <option value="tray" disabled={!lib.tray_supported}>Only in the system tray</option>
        </select>
      </label>
      <label class="sec-row" class:dim={!lib.tray_supported}>
        <span class="txt"><span class="lbl">Show in the system tray</span><span class="small muted">{lib.tray_supported ? "An icon for opening Proton Manager, playing recent games, stopping a running game, or quitting. GNOME requires the AppIndicator extension. Opening Proton Manager again always restores its window." : "Requires libayatana-appindicator (sudo pacman -S libayatana-appindicator)"}</span></span>
        <input class="switch" type="checkbox" checked={lib.prefs.tray && lib.tray_supported} disabled={!lib.tray_supported} onchange={(e) => setPrefs(e.currentTarget.checked ? { tray: true } : { tray: false, start_in_tray: false })} />
      </label>
      <label class="sec-row" class:dim={!lib.prefs.tray || !lib.tray_supported}>
        <span class="txt"><span class="lbl">Closing the window keeps it in the tray</span><span class="small muted">Games keep running either way. Use the tray icon to quit.</span></span>
        <input class="switch" type="checkbox" checked={lib.prefs.close_to_tray} disabled={!lib.prefs.tray || !lib.tray_supported} onchange={(e) => setPrefs({ close_to_tray: e.currentTarget.checked })} />
      </label>
      <div class="sec-row">
        <span class="txt"><span class="lbl">Prefix folder</span><span class="small muted">Each game's prefix is created in a folder named after the game. Existing prefixes are not moved.</span></span>
        <input class="field mono rootin" value={rootDraft ?? lib.prefs.prefix_root} placeholder={lib.prefix_root} oninput={(e) => (rootDraft = e.currentTarget.value)} onchange={() => { void setPrefs({ prefix_root: (rootDraft ?? "").trim() }); rootDraft = null; }} />
      </div>
      <label class="sec-row">
        <span class="txt"><span class="lbl">When importing games</span><span class="small muted">The default action for a game's existing prefix</span></span>
        <select class="field" value={lib.prefs.import_default} onchange={(e) => setPrefs({ import_default: e.currentTarget.value })}>
          <option value="keep">Keep in place (recommended)</option>
          <option value="move">Move into the prefix folder</option>
          <option value="copy">Copy into the prefix folder</option>
          <option value="fresh">Start with a new prefix</option>
        </select>
      </label>
      <label class="sec-row">
        <span class="txt"><span class="lbl">Proton for new games</span><span class="small muted">Used by games added without a Proton build</span></span>
        <select class="field" value={defaultGroup} onchange={(e) => { const g = app.groups.find((x) => x.name === e.currentTarget.value); const d = g ? app.dirForLibrary(g) : ""; void setPrefs({ default_proton: d ?? "" }); }}>
          {#if !defaultGroup}<option value="">{app.has("heroic") ? "Heroic's default" : "Not set"}</option>{/if}
          {#each app.groups as g (g.name)}<option value={g.name}>{g.label}</option>{/each}
        </select>
      </label>
      {#if app.has("mangohud")}<div class="sec-row">
        <span class="txt"><span class="lbl">Frame rate limit (MangoHud)</span><span class="small muted">{fpsLimit === null ? "MangoHud.conf was not found. Open Goverlay once to create it." : "Applies to every game with MangoHud on. Stored in MangoHud.conf, so Goverlay shows the same value. A game can have its own limit on the Game settings page. 0 or empty means unlimited."}</span></span>
        <span class="row fpsrow">
          <input class="field mono fpsin" type="text" inputmode="numeric" disabled={fpsLimit === null} aria-label="Global frame rate limit"
            value={fpsDraft ?? (fpsLimit ? String(fpsLimit) : "")} placeholder="Unlimited"
            oninput={(e) => (fpsDraft = e.currentTarget.value)} onkeydown={(e) => e.key === "Enter" && saveFps()} onchange={saveFps} />
          <span class="small muted">FPS</span>
        </span>
      </div>{/if}
      <div class="sec-row">
        <span class="txt"><span class="lbl">SteamGridDB key</span><span class="small muted">{lib.steamgriddb_key ? "Saved. Find cover art includes covers from SteamGridDB." : "Optional and free. With a key, Find cover art offers many more covers. Sign in at steamgriddb.com and copy the key from Preferences › API."}</span></span>
        {#if lib.steamgriddb_key}
          <button class="btn sm" disabled={keyBusy} onclick={() => saveKey("")}>Remove key</button>
        {:else}
          <span class="keyrow">
            <button class="btn sm ghost" onclick={() => openUrl("https://www.steamgriddb.com/profile/preferences/api")}>Get a key</button>
            <input class="field mono keyin" type="password" autocomplete="off" placeholder="API key" bind:value={keyDraft} onkeydown={(e) => e.key === "Enter" && keyDraft.trim() && saveKey(keyDraft)} aria-label="SteamGridDB API key" />
            <button class="btn sm primary" disabled={keyBusy || !keyDraft.trim()} onclick={() => saveKey(keyDraft)}>{keyBusy ? "Checking…" : "Save"}</button>
          </span>
        {/if}
      </div>
    </section>
  {/if}

  {#if cards.length}
    <section class="card" aria-labelledby="snd-h">
      <header class="sec-head"><div class="col" style="gap:4px"><h2 id="snd-h">Sound while playing</h2><p class="small muted">While any game runs, from any launcher, sound goes to this device on this profile. When the last game closes, the previous device and profile are restored. Proton Manager must be running, for example in the tray.</p></div></header>
      <label class="sec-row">
        <span class="txt"><span class="lbl">Device</span><span class="small muted">Off leaves the sound as it is</span></span>
        <select class="field sndsel" value={audioCard} onchange={(e) => pickCard(e.currentTarget.value)}>
          <option value="">Off</option>
          {#each cards as c (c.name)}<option value={c.name}>{c.description}</option>{/each}
        </select>
      </label>
      {#if chosenCard}
        <label class="sec-row">
          <span class="txt"><span class="lbl">Profile</span><span class="small muted">{gameAudio?.card === chosenCard.name ? `In use now: ${chosenCard.profiles.find((p) => p.name === chosenCard.active)?.description ?? chosenCard.active}` : "Choose the profile games get, for example Digital Surround 5.1"}</span></span>
          <select class="field sndsel" value={gameAudio?.card === chosenCard.name ? gameAudio.profile : ""} onchange={(e) => setGameAudio(chosenCard.name, e.currentTarget.value)}>
            {#if gameAudio?.card !== chosenCard.name}<option value="" disabled>Choose a profile</option>{/if}
            {#each chosenCard.profiles as p (p.name)}<option value={p.name}>{p.description}{p.available ? "" : " (not connected)"}</option>{/each}
          </select>
        </label>
      {/if}
    </section>
  {/if}

  {#if app.lib?.games.length}<BackupSettings />{/if}

  <Storage />

  <section class="card" aria-labelledby="pfx-h">
    <header class="sec-head">
      <div class="col" style="gap:4px">
        <h2 id="pfx-h">Prefix updates</h2>
        <p class="small muted">When a Proton build changes, each game's prefix is updated (wineboot) so the game starts without delay. This runs automatically in the background.</p>
      </div>
      {#if app.syncing}
        <span class="pill info"><span class="dot"></span>{total ? `Updating ${position} of ${total}` : "Updating…"}</span>
      {:else if needUpdate}
        <span class="pill warn"><span class="dot"></span>{needUpdate} need{needUpdate === 1 ? "s" : ""} updating</span>
      {:else}
        <span class="pill ok"><span class="dot"></span>All prefixes are up to date</span>
      {/if}
    </header>
    <div class="sec-row">
      <div class="txt">
        <span class="lbl">Update now</span>
        <span class="small muted">
          {#if app.syncing}{app.syncCurrent ? `Now: ${app.syncCurrent}` : "Starting…"}{doneNow ? ` · ${doneNow - failedNow} done` : ""}{failedNow ? ` · ${failedNow} failed` : ""}
          {:else}Update every prefix that needs it, at once. Running games are skipped.{/if}
        </span>
      </div>
      <button class="btn primary" disabled={app.syncing} onclick={() => app.sync(null)}>{app.syncing ? "Updating…" : "Update prefixes now"}</button>
    </div>
    {#if app.ov}
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Hide the wineboot window</span>
          <span class="small muted">Runs wineboot on a hidden display</span>
          {#if app.ov.settings.hide_wineboot && !app.ov.xvfb}<span class="small warnt">Requires xvfb-run (sudo pacman -S xorg-server-xvfb)</span>{/if}
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.hide_wineboot} onchange={(e) => setOption("hide_wineboot", e.currentTarget.checked)} />
      </label>
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Notify per game</span>
          <span class="small muted">Shows a desktop notification for each prefix that is updated or fails</span>
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.notify} onchange={(e) => setOption("notify", e.currentTarget.checked)} />
      </label>
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Separate shader cache for each game</span>
          <span class="small muted">Each game stores its shaders in its own folder with no size limit, so a large game cannot evict another game's shaders. SCSKiller compiles into the same folder. A game that sets MESA_SHADER_CACHE_DIR itself keeps its own setting. Games recompile their shaders once after this is turned on or off.</span>
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.own_shader_cache} onchange={(e) => setOption("own_shader_cache", e.currentTarget.checked)} />
      </label>
      <label class="sec-row">
        <span class="txt">
          <span class="lbl">Clear shader caches after a graphics driver update</span>
          <span class="small muted">For Proton Manager's games: the in-game caches go, so each game compiles its shaders again for the new driver, on its compile screen if it has one, instead of stuttering while playing. Shaders compiled for the old driver (by SCSKiller or the game) go once the game has shaders for the new one. Steam does this for its own games. Checked every hour. Game settings lists each game's shader caches to remove by hand.</span>
        </span>
        <input class="switch" type="checkbox" checked={app.ov.settings.tidy_shader_caches} onchange={(e) => setOption("tidy_shader_caches", e.currentTarget.checked)} />
      </label>
      {#if app.scsWin?.installed}
        <label class="sec-row">
          <span class="txt">
            <span class="lbl">Compile shaders through SCSKiller</span>
            <span class="small muted">Adds a Compile button to games that need their shaders compiled, and "Compile all shaders" to the sidebar, which compiles every game again whatever its state. The games go into SCSKiller's own compile queue, and the sidebar shows its progress. Needs SCSKiller running with Proton Manager's add-on: the sidebar shows whether it is and can restart it that way.</span>
          </span>
          <input class="switch" type="checkbox" checked={app.ov.settings.scskiller_compile} onchange={(e) => setOption("scskiller_compile", e.currentTarget.checked)} />
        </label>
      {/if}
      {#if app.scsOn && app.scsWin}
        <label class="sec-row">
          <span class="txt">
            <span class="lbl">Start SCSKiller with Proton Manager</span>
            <span class="small muted">Starts SCSKiller in the tray with Proton Manager's add-on, so the Compile buttons can put games in its compile queue. Without it running that way, the buttons are hidden.{#if app.scsWin.autostarts} SCSKiller also starts by itself at sign-in, without the add-on: turn off its "Start at sign-in" setting so Proton Manager starts it instead.{/if}</span>
          </span>
          <input class="switch" type="checkbox" checked={app.ov.settings.start_scskiller} onchange={(e) => setOption("start_scskiller", e.currentTarget.checked)} />
        </label>
      {/if}
    {/if}
  </section>

  {#if st}
    <section class="card" aria-labelledby="units-h">
      <header class="sec-head">
        <div class="col" style="gap:4px">
          <h2 id="units-h">Timers and triggers</h2>
          <p class="small muted">Tasks that run automatically while Proton Manager is closed (systemd user units).</p>
        </div>
      </header>
      {#each st.units as u (u.name)}
        <label class="sec-row">
          <span class="txt">
            <span class="lbl">{LABELS[u.name]?.[0] ?? u.name}</span>
            <span class="small muted">{LABELS[u.name]?.[1]}</span>
            <span class="small muted"><span class="mono">{u.name}</span> · {u.enabled || "not installed"}{u.active ? `, ${u.active}` : ""}</span>
          </span>
          <input class="switch" type="checkbox" checked={u.enabled === "enabled"} disabled={app.busy || u.enabled === "not-found" || !u.enabled} onchange={(e) => toggle(u.name, e.currentTarget.checked)} />
        </label>
      {/each}
      {#if st.protonplus_timer}
        <label class="sec-row">
          <span class="txt">
            <span class="lbl">ProtonPlus update timer</span>
            <span class="small muted">Proton Manager updates builds itself. Turn this off before uninstalling ProtonPlus.</span>
            <span class="small muted"><span class="mono">protonplus.timer</span></span>
          </span>
          <input class="switch" type="checkbox" checked={st.protonplus_timer} disabled={app.busy} onchange={(e) => toggle("protonplus.timer", e.currentTarget.checked)} />
        </label>
      {/if}
    </section>
  {/if}

  <section class="card" aria-labelledby="svc-h">
    <header class="sec-head">
      <div class="col" style="gap:4px">
        <h2 id="svc-h">Background services</h2>
        <p class="small muted">{st?.packaged ? "Points the systemd user units to the installed app and enables them." : "Installs Proton Manager to ~/.local/bin, adds it to the application menu and points the systemd user units to it."} Existing unit files are backed up first.</p>
      </div>
      {#if st}
        {#if ready}<span class="pill ok"><span class="dot"></span>Set up</span>{:else}<span class="pill warn"><span class="dot"></span>Not set up</span>{/if}
      {/if}
    </header>
    {#if st}
      {#each [[st.installed, st.packaged ? "Installed from the package" : "Installed in ~/.local/bin", st.packaged ? "/usr/bin/proton-manager, updated with system updates" : "The copy used by the background services"], [st.menu_entry, "In the application menu", "Opens like any other application"], [st.service_uses_app, "The prefix sync service uses Proton Manager", st.service_uses_app ? "Instead of the old Python script" : "It still uses the old script"]] as [ok, lbl, sub] (lbl)}
        <div class="sec-row">
          <span class="txt"><span class="lbl">{lbl}</span><span class="small muted">{sub}</span></span>
          {#if ok}<span class="pill ok"><span class="dot"></span>Done</span>{:else}<span class="pill warn"><span class="dot"></span>Missing</span>{/if}
        </div>
      {/each}
      {#if st.protonplus_timer}
        <label class="sec-row">
          <span class="txt"><span class="lbl">Also turn off ProtonPlus's update timer</span><span class="small muted">When setting up</span></span>
          <input class="switch" type="checkbox" bind:checked={disablePP} />
        </label>
      {/if}
      <div class="sec-row">
        <span class="txt">
          <span class="lbl">{ready ? "Set up again" : "Set up"}</span>
          <span class="small muted">{ready ? "Copies in the new version after Proton Manager is rebuilt" : "Install the background services now"}</span>
        </span>
        <button class="btn primary" disabled={app.busy} onclick={setup}>{ready ? "Set up again" : "Set up background services"}</button>
      </div>
      {#if log.length}<pre class="mono small out">{log.join("\n")}</pre>{/if}
    {/if}
  </section>
</div>

<style>
  .sec-row.dim .txt { opacity: 0.6; }
  .page { max-width: 860px; margin: 0 auto; padding: 24px 28px 32px; display: flex; flex-direction: column; gap: 20px; }
  .title { font-family: var(--display); font-size: 20px; font-weight: 600; }
  p { margin: 0; line-height: 1.5; }
  .sec-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; padding: 16px 20px; border-bottom: 1px solid var(--line-soft); }
  .sec-row { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 10px 16px; min-height: 64px; padding: 12px 20px; border-bottom: 1px solid var(--line-soft); }
  .sec-row:last-child { border-bottom: 0; }
  label.sec-row { cursor: pointer; }
  .txt { display: flex; flex-direction: column; gap: 2px; min-width: 0; flex: 1 1 260px; }
  .looks { display: flex; gap: 8px; }
  .lookbtn { display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 8px 10px 6px; border: 1px solid var(--line); border-radius: var(--r-btn); background: var(--panel); color: var(--ink); cursor: pointer; font-size: 13px; }
  .lookbtn:hover { border-color: var(--field-hover); }
  .lookbtn.on { border-color: var(--accent); box-shadow: 0 0 0 1px var(--accent); font-weight: 500; }
  .lookbtn:focus-visible { outline: 2px solid var(--accent); outline-offset: 2px; }
  /* a tiny picture of each look: its page, card and accent */
  .swatch { width: 72px; height: 44px; display: grid; grid-template-columns: 18px 1fr; grid-template-rows: 1fr 8px; gap: 4px; padding: 5px; }
  .swatch span:nth-child(1) { grid-row: 1 / 3; }
  .swatch.classic { background: #f4f5f7; border-radius: 7px; }
  .swatch.classic span:nth-child(1) { background: #ffffff; border-radius: 3px; box-shadow: 0 1px 2px rgba(20, 24, 40, 0.15); }
  .swatch.classic span:nth-child(2) { background: #ffffff; border-radius: 4px; box-shadow: 0 1px 2px rgba(20, 24, 40, 0.15); }
  .swatch.classic span:nth-child(3) { background: #3b5bdb; border-radius: 4px; }
  .swatch.classic.dark { background: #111318; }
  .swatch.classic.dark span:nth-child(1), .swatch.classic.dark span:nth-child(2) { background: #1a1d24; }
  .swatch.classic.dark span:nth-child(3) { background: #4f6ef0; }
  .swatch.flat { background: #f6f6f7; border-radius: 5px; }
  .swatch.flat span:nth-child(1) { background: transparent; }
  .swatch.flat span:nth-child(2) { background: #ffffff; border-radius: 2px; box-shadow: 0 0 0 1px #e7e7ea; }
  .swatch.flat span:nth-child(3) { background: #6d4aff; border-radius: 2px; }
  .swatch.flat.dark { background: #0e0e10; }
  .swatch.flat.dark span:nth-child(2) { background: #161618; box-shadow: 0 0 0 1px #27272b; }
  .swatch.flat.dark span:nth-child(3) { background: #7353ff; }
  .lbl { font-weight: 500; }
  .warnt { color: var(--warn); }
  .out { margin: 0 20px 16px; padding: 10px; background: var(--tint); border-radius: 8px; white-space: pre-wrap; }
  .rootin { width: min(320px, 100%); }
  .keyrow { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  .keyin { width: min(230px, 100%); }
  .sndsel { width: min(340px, 100%); }
  .fpsrow { gap: 8px; align-items: center; }
  .fpsin { width: 96px; text-align: center; }
</style>
