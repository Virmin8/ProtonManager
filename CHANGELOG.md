# Changelog

## [1.10.0] - 2026-12-30 — An AppImage for every distribution

- **AppImage**: Proton Manager now also comes as one file that runs on most Linux distributions
  (Ubuntu 22.04, Fedora 36, Debian 12 or newer), without installing anything. Keep it in a folder such as
  `~/Applications`: its background services and *Start at login* run that file, and follow it
  when you move or replace it and open it again.
- The app tells you when a new version is out; for the AppImage, download it from the release page.
- On Arch and CachyOS the pacman package stays the best choice, because it updates with the system.

## [1.9.3] - 2026-12-28 — New options in Proton-GE and Wineland

- **Proton options** now lists settings that only a build's compiled Wine files read. Before, only
  settings in the build's scripts were found. Each one shows only for the builds that have it.
  - Proton-GE: `PROTON_DUALSENSE_SPEAKER`, `PROTON_XINPUT_ASYNC_POLL`,
    `PROTON_XINPUT_PERSISTENT_PLAYER1`, `WAYLANDDRV_COMPOSITE_OWNED_WINDOWS` and
    `WINE_AVOID_UNSYNCED_TSC_CPUS`.
  - Proton-Wineland: `WINE_PIPEWIRE_VIRTUAL_SURROUND` and `PROTON_WAYLAND_CURSOR_SCALE`.
- **Descriptions** for these, and for `PROTON_USE_CNC_DDRAW`, `PROTON_DOSBOX_WINDOWED` and `DXVK_CONFIG`.
- `proton-manager --options DIR` also prints the other setting names in the compiled files.

## [1.9.2] - 2026-12-25 — FSR 2 built into games

- **FSR 2 built into a game** is now detected, such as in Alan Wake 2. Before, only games with separate
  FSR files showed it.

## [1.9.1] - 2026-12-25 — Sound switches only for games

- **Sound while playing** switches only for your games: the ones in Proton Manager's library, installed
  Steam and Heroic games, and games in Lutris and Faugus. Installers, updates, Steam's install scripts
  and other Windows programs leave the sound unchanged.

## [1.9.0] - 2026-12-23 — Remove options, instant updates, safer settings

- **Removing a game** can also delete its game files and its shader cache. Folders that hold other
  games or launcher libraries are never deleted.
- **Disk space** has a Game files column.
- **Screens update straight away** when something changes in Steam, Heroic, the tray or the background
  service, and stay still when nothing changed.
- **Safer settings:** the app, the tray and the background service no longer overwrite each other's
  changes. A damaged settings or library file is kept beside the new one and reported, and Proton build
  options are left unchanged while settings cannot be read.
- Settings are kept in `~/.config/proton-manager`, and the background services are named
  `proton-manager-sync`, `proton-manager-update` and `proton-manager-backup`. Existing settings and
  services move over on first start.
- **Missing programs are reported:** Games says when umu-launcher is not installed, and Settings when
  notifications need libnotify. The package now requires `tar` and `python`, and suggests `zstd` and
  `libpulse`.
- Settings: Background services is one section with a single Repair button.
- Sizes, dates and play times read the same on every screen; a play time never shows "60 min".
- Wording across the app is shorter and clearer. The game panel no longer scrolls the page behind it.

## [1.8.9] - 2026-12-23 — Compile shaders through SCSKiller

- **Compile shaders through SCSKiller** (Settings, off by default, shown when SCSKiller is installed).
  Adds a Compile button to games whose shaders need compiling, and "Compile all shaders" to the
  sidebar, which compiles every game again whatever its state. The games go into SCSKiller's own
  compile queue, shown in its window.
- While SCSKiller compiles, the sidebar button shows the progress ("Compiling 3/12 · 45%") with the
  game being compiled under it; clicking it stops the queue after the current game's step.
- This works through a small add-on (a .NET startup hook) that Proton Manager loads into SCSKiller
  when it starts it. The sidebar shows whether SCSKiller is running with it, and "Restart SCSKiller
  with add-on" starts it that way. "Start SCSKiller with Proton Manager" starts it in the tray.

## [1.8.8] - 2026-12-23 — Clear all, Wineland patch removed

- **Disk space:** "Clear all" above the Prefix, Shader cache and Backups columns clears that column for
  every game, after a confirmation that says what is lost. Running games, and games installed inside
  their own prefix, are skipped. Proton Manager's games get a new prefix at once; Steam and Heroic make
  one when the game next starts. What was freed and skipped is shown under the heading.
- **Removed: Patch Wineland for SCSKiller.** SCSKiller 1.5 reads Proton-Wineland's script as it is.
  Scripts patched before keep working the same way until Wineland's next update.
- Confirmation dialogs keep their paragraph breaks.

## [1.8.7] - 2026-12-22 — Disk space per game

- **Disk space** (Settings) is now a table with one row per game, whatever its launcher: its prefix,
  shader cache, backups and total, sortable by any column. Shaders compiled for an older graphics
  driver are shown under the shader cache size. Shader caches inside a prefix are counted once.
  Uninstalled Steam games' leftovers are in the same table, with Remove and "Remove uninstalled".
- Proton builds, the installers' prefix, backups of games no longer in the library and the shared
  shader cache (desktop and other programs) are listed in a second table.
- Disk space is measured when Settings opens (kept for five minutes); "Measure again" refreshes it.

## [1.8.6] - 2026-12-22 — Shader caches

- **Shader cache in Game settings** (Proton Manager's and Steam's games). Lists the game's compiled
  shaders for each graphics driver, named by Mesa version and marked "Current driver" or "Older
  driver". Also lists Proton's caches and, in one "In-game caches" row, the caches the game makes
  itself (Unreal's .ushaderprecache, vkd3d-proton.cache, …). Each can be removed with one click;
  "Remove older drivers' shaders" removes every older set. Only listed files can be removed, so a save
  never can.
- **Clear shader caches after a graphics driver update** (Settings, off by default). For Proton
  Manager's games, in-game caches from before the update are removed, so each game compiles its
  shaders again for the new driver on its compile screen instead of stuttering while playing. Shaders
  compiled for the old driver are removed once the game has shaders for the new one. Checked every hour.
- **SCSKiller badge:** a game SCSKiller lists as compiled but whose shaders were removed now shows
  "Shaders to compile", because SCSKiller doesn't notice the removal.
- **Store page** button for games matched to a Steam game: opens the page in the Steam app.
- **Launch check:** WINEDLLOVERRIDES no longer shows as failed when Proton adds its own overrides to
  the game's.

## [1.8.5] - 2026-12-22 — SCSKiller status after a driver update

- **Shaders after a driver update.** A game whose shaders SCSKiller compiled on an older graphics driver
  showed "Shaders ✓". It now shows "Shaders to compile", with SCSKiller's reason (for example "driver
  changed: 26.3.2 -> 26.3.3"). Proton Manager now reads SCSKiller's own verdict on each game, and falls
  back to its own check, which now compares the driver, for games SCSKiller has not listed yet.
- **Compiling shaders.** A game SCSKiller is compiling now shows "Compiling shaders".
- The SCSKiller badges update every 10 seconds while the window is open.

## [1.8.4] - 2026-12-22 — Sound device for games

- **Sound while playing** (Settings). Choose a sound device and one of its profiles, for example
  HDMI with Digital Surround 5.1. While any game runs (Steam, Proton Manager, or Heroic, Lutris and
  Faugus games started through umu), sound goes to that device on that profile. When the last game
  closes, the previous device and profile are restored, for example stereo for videos. Proton
  Manager must be running, for example in the tray. A switch interrupted by a crash is undone at the
  next start. Shown only when pactl is installed.

## [1.8.3] - 2026-12-21 — MangoHud and GameMode only when installed

- **MangoHud and GameMode are only shown when they are installed**, like the launcher
  integrations. Without MangoHud, its switch, the FPS limit column, the Settings row and its
  notices are hidden; without GameMode, its switch, column and launch check line are hidden.
  Launch presets skip a switch whose program is missing.
- **Games left using a missing tool.** Steam and Heroic cannot start a game whose MangoHud or
  GameMode wrapper is not installed. Game settings then lists those games, with a button that
  turns the tool off for them.

## [1.8.2] - 2026-12-21 — MangoHud frame rate limit

- **Global frame rate limit** (Settings). Sets `fps_limit` in MangoHud.conf, the file Goverlay
  uses, so both show the same value. It applies to every game with MangoHud on.
- **Per-game frame rate limit** (Game settings). A new FPS limit column next to MangoHud shows
  the global limit for each game; click it to give a game its own limit, or 0 for unlimited. The
  game's limit is stored as `MANGOHUD_CONFIG=read_cfg,fps_limit=N`, so the Goverlay settings still
  load. Works for Steam, Heroic and Proton Manager games.
- Proton Manager's own games are labelled "Proton Manager" instead of "In-house".

## [1.8.1] - 2026-12-18 — Unreal Engine games in Amethyst Mod Manager

- **Amethyst Mod Manager finds more of Proton Manager's games.** Amethyst detects installed games
  through the hidden Faugus entries Proton Manager keeps for SCSKiller. For Unreal Engine games
  started through a small launcher stub (for example Final Fantasy VII Rebirth, Final Fantasy VII
  Remake Intergrade and Stellar Blade), those entries now name the real game executable in
  `<Project>/Binaries/Win64`, which is the executable Amethyst's game handlers look for. Games
  launched from Proton Manager still start through the stub.
- The entries are now also kept while Amethyst is installed, not only SCSKiller.

## [1.8.0] - 2026-12-18 — Themes, dark mode and clearer wording

- **Appearance settings.** Choose between the Classic look and Flat, a flatter, Graphite-style look
  with thin lines instead of shadows. Each look has light and dark modes, or follows the desktop
  setting. The window title bar follows the chosen mode.
- **Themed menus and controls.** Drop-down lists, buttons, checkboxes, switches and progress bars are
  drawn in the app's own theme instead of the GTK theme, with full keyboard support in drop-downs.
- **Narrow windows.** Below 1100 px the sidebar becomes an icon rail. Search boxes, tables and
  settings rows adapt to the window width.
- **Clearer wording.** All text, messages and errors have been reviewed for a consistent, plain and
  professional tone.

## [1.7.2] - 2026-12-17 — A shader cache for each game

- **Own shader cache for each game** (Settings). Each of your games keeps its Mesa shaders in a
  folder of its own, `~/.cache/proton-manager/shadercache/<game>`, in Mesa's single-file form, which
  has no size limit, so a 10 GB game no longer pushes another game's shaders out of the shared cache.
  SCSKiller is given the same folder and compiles into it. The folders are outside the prefixes, so
  backups don't carry them. A game that sets `MESA_SHADER_CACHE_DIR` itself keeps its own. After
  turning it on, compile your games again in SCSKiller: the shaders compiled before are in the shared
  cache. The launch check shows the cache variables reaching the game.
- **`MESA_SHADER_CACHE_MAX_SIZE` in Proton options.** Games launched outside Steam share one Mesa
  shader cache (`~/.cache/mesa_shader_cache`), 1 GB by default: past it Mesa deletes the oldest
  shaders, so compiling or playing one big game can push out another game's. Turn it on for All
  games (12G) to raise the limit. Because Proton applies it, it also reaches SCSKiller's compiles,
  which drop the limit set for your session, so a compiled game's shaders are no longer deleted by
  the next game's compile.
- **Every All games option has a row in Proton options**, so one set outside the list can always be
  seen and turned off.

## [1.7.1] - 2026-12-17 — GameMode reaches the game

- **GameMode now really reaches Proton Manager's games.** gamemoderun's library can't reach
  GameMode from inside the runtime container the game runs in, so only the launcher outside it was
  in GameMode, and every game process logged `libgamemode.so: cannot open shared object file`.
  Proton Manager now puts the game in GameMode itself (umu-run as it starts, then the game's own
  program), and the launch check asks GameMode whether it has the game, instead of guessing.
  gamemoderun is only used where GameMode can't be asked directly.

## [1.7.0] - 2026-12-17 — All games options that really apply, per-game overrides, backups that keep settings

- **Options on for All games now really reach every game.** Proton-Wineland reads some options,
  such as `PROTON_RADV`, as soon as it starts, before the file Proton Manager put them in. They
  are now also written into Proton's own settings file (`~/.config/proton/config.ini`, `[global]`),
  which Wineland reads first. Values you put there yourself are left alone.
- **Turn an All games option off for just one game.** In the game's panel, ✕ on an option marked `*`
  sets it off for that game only (`PROTON_RADV=0`): a game's own value wins over Proton's files, so
  every other game keeps it. The game shows it as *set for this game only*, with ↺ to follow All
  games again. Under All games in Proton options, *Apply to N games* puts every game that set it
  otherwise back on the All games value, and removes copies of that value a game holds itself when
  its Proton already gives it.
- **See what really reached a game.** When a game starts with Play in Proton Manager, it reads from
  the game's own program which launch options it was given, including the ones Proton added
  itself. The game's panel shows each one as reached (✓) or not (✗), whether Proton-Wineland
  switched to its own RADV driver, and whether GameMode loaded.
- **Restoring a backup can bring back the game's settings too.** Each new backup keeps the game's
  launch options, MangoHud and GameMode switches (OptiScaler and ML frame generation with them),
  arguments, Proton and cover beside it. Restoring asks whether to put them back, already ticked
  when they differ from today's. Adding a game back from a backup, or restoring from a backup
  file of yours, offers the same. Older backups restore the prefix only, as before.
- Launch options always show their value (`PROTON_RADV=1`), so a variable set to 0 isn't taken for
  one that's on.
- **Every game shows the options it gets from All games**, marked with a small `*`: in its panel on
  the Games tab, in Game settings (in its tooltip and in the Launch settings table), and in the
  *Your games* count in Proton options, which used to count only games with the option set on
  themselves. A note explains the `*` wherever it appears.
- Turning an option off under All games now also removes it from games that had the same value set
  on themselves, so it's gone from every game. Turning one on removes those duplicate copies too,
  for games whose Proton gets it, so they follow All games from then on. A game with a different
  value of its own keeps it.
- A game's launch options now read the same in its panel and in Game settings. Variables with a
  switch of their own (MangoHud, OptiScaler, ML frame generation) show as that switch in both.
  Before, the panel showed only the game's own variables and Game settings counted ML frame
  generation twice.
- MangoHud, GameMode and OptiScaler switches flipped while Steam or Heroic is running are only
  saved once it restarts. The bar that says so, with *Restart and apply*, was only on Game
  settings. It now shows on the Games tab and in the game's panel too, and a waiting switch is
  marked "not saved yet".

## [1.6.0] - 2026-12-17 — Undo bad Proton updates, see disk space, SCSKiller verdicts

- **Every prefix is kept ready for SCSKiller, automatically.** Proton Manager now checks each
  game's prefix against everything SCSKiller compares before it compiles (Proton's prefix version,
  its folders, Steam's client files, its default prefix, a Proton update that hasn't run yet, and
  for Proton Manager's games the settings Proton chose), for Steam's games on a custom Proton as
  well as its own, and the background sync sets up again whatever doesn't match.
- Steam updating its client files, or a game's Proton changing in Proton Manager, now starts that
  sync straight away instead of at the next 6-hourly check.
- When one of Proton Manager's games closes and its start left its prefix other than SCSKiller
  expects, it's set up again right away. A game variable that does this each time (such as
  `PROTON_USE_WINED3D` or `dxgi=b`) is pointed out in the game's settings.
- The background sync also keeps SCSKiller's list of your games current when the app isn't open.
- **Go back after a bad Proton update.** When one of your games closes within a minute of starting,
  on a build that was updated since it last ran properly, Proton Manager offers to put the build
  back on the release that game last ran on. Auto-updates then skip the release(s) in between until
  a newer one comes out; the build's card in Proton builds shows what's skipped, with a way to stop.
- **SCSKiller's verdict on each game**: in the library (grid and list) and in the game's settings:
  shaders compiled, ready to compile, needs a recording, or can't, with SCSKiller's reason.
- **Disk space** in Settings: measures every game's prefix, Steam's prefixes and shader caches,
  Proton builds, the installers' prefix and backups. What Steam left behind for games you
  uninstalled, and the installers' prefix, can be removed there (checked again before removing);
  unused builds can be uninstalled.

## [1.5.1] - 2026-12-17 — SCSKiller sees your games again

- **SCSKiller sees your games again.** SCSKiller finds games through their launchers, so games
  you moved to Proton Manager dropped out of it. While SCSKiller is installed, Proton Manager now
  lists its games where SCSKiller reads Faugus Launcher's (hidden from Faugus itself) and starts
  each with the variable SCSKiller recognises it by, so its shader recorder works for them.
- **Prefixes that need setting up again are found and fixed.** A prefix last set up by another
  copy of its Proton (such as Heroic's before you moved your games), or before a Steam update, now
  shows as *Needs update*, and **Update prefixes** sets it up again for the Proton it runs on.
  SCSKiller waits for exactly this before it compiles a game's shaders.
- Creating a prefix no longer reports a failure after Proton has set it up.
- Importing from Faugus Launcher reads where current Faugus versions keep their games.

## [1.5.0] - 2026-12-16 — Play your games in Proton Manager

### Games (new)
- A new **Games** tab: your library as a grid of covers or a list. Steam games start through
  Steam; every other game runs in Proton Manager itself (through umu-run), each with a prefix
  of its own. The old Games page is now **Game settings**.
- **Import games** from Heroic (games you added yourself), Lutris and Faugus Launcher: their
  program, arguments, prefix, variables, MangoHud/GameMode and Proton come along. Each prefix
  can be kept where it is (the default), moved, copied, or started fresh. Moving a prefix
  points the other launcher at its new place too. The play time they counted comes along.
- **Add a game** you already have: pick its program, and it gets a new prefix, one you have, or
  one restored from a backup. Steam's box art is fetched for it once it's matched to Steam.
- **Run an installer** of yours (setup.exe or .msi) from the Add a game menu: it just runs, with
  your default Proton. Install the game wherever you like, then add it.
- **Stop** a running game and everything it started. A game still running when Proton
  Manager restarts is picked up again: Stop still works and its play time still counts.
- **Back up a game's prefix** to one file, and **restore** it if a new Proton build or a mod
  breaks the game. Backups sit beside your prefixes, in a .backups folder.
- **Scheduled backups** (Settings, Prefix backups): every game's prefix daily, weekly or monthly,
  with Proton Manager closed too, into a folder you choose (another drive, say), keeping the
  newest few of each. Games unchanged since their last backup are skipped. **Back up all** does
  the same at once, and can be cancelled.
- **Removing a game** can also delete its prefix (unless another game or launcher uses it) and
  its backups. Keep the backups, and when you add the game again its prefix can be **restored
  from one**, saves and settings included, or from a backup file kept anywhere else. Its backups
  are found by its program, its game folder, the program's file name, its Steam game or its
  name, so it's found even under another name or installed somewhere else.
- Per-game panel: Proton, MangoHud/GameMode/OptiScaler, launch options, program, arguments,
  and **cover art** to choose from (Steam, SteamGridDB, Heroic's, or a picture of your own;
  add a free SteamGridDB key in Settings for many more).
- **ProtonDB ratings** on every game. Each game is matched to its Steam store page (you can
  change the match, mark it as not on Steam, or rename the game to its Steam name).
- Play time and last played, sorting by name or last played, and search.

### Game settings
- **Sort by** name, launcher, Proton, what needs attention, or how many launch settings a game has.
- Games you added show their cover where they had no icon.

### System tray and startup
- **Show in the system tray**: open Proton Manager, play a recent game, stop a running one, or
  quit, from the tray. Closing the window can keep it running there.
- **Start when I log in**, opening the window, minimized, or **only in the system tray**.
- Opening Proton Manager while it's already running brings its window back.

### Proton builds
- Proton Manager's games use Steam's copy of each build, shown on the build's card
  ("Proton Manager · 11"), with its own pick under **New games use**.
- **Uninstall…** lets you choose which copies to remove (just Heroic's, say). Games still on
  them, Proton Manager's included, are moved to the build you pick.

### Everywhere
- Launchers that aren't installed aren't mentioned anywhere, even if their settings folder was
  left behind. With only Steam, the Games page says what Add a game is for.
- A change made anywhere shows on every screen straight away: in Proton Manager, in Steam or
  Heroic, from the tray, or by the background service.
- Proton Manager tidies up after itself: pictures and logs of games you removed, downloads an
  interrupted install left, and cache entries nothing asks for any more.
- ProtonDB ratings that couldn't be fetched (offline, say) are tried again next time instead of
  showing "No rating" for days.
- Changes saved at the same moment from two places no longer overwrite each other, and Steam's
  settings files are never rewritten unless they were read exactly.

## [1.4.1] - 2026-12-16 — Games table fills wide screens

### Games
- On wide screens the spare width is shared out across all columns instead of left empty after
  Prefix. Columns still never get narrower than their widest entry.

## [1.4.0] - 2026-12-15 — Tidier Games table, self-describing Proton options

### Games
- Lines between columns, and each column is only as wide as its widest entry.
- Launch settings show as a number; hover it to see what they are.
- Every switch sits on the same line, with OptiScaler's ★ beside its switch.
- "none found" now reads "Not supported".

### Proton options
- Options a build adds still appear by themselves (every build is rescanned after it's installed
  or updated, and whenever the app comes back into view). Options without a written description
  now get one automatically, from the build's release notes or the comment beside it in its
  script, with where it came from.
- Options that weren't there on your last visit are marked **New**.
- Descriptions for PROTON_WAYLAND_GL_OVERLAY_WINDOW, PROTON_DISABLE_HIDRAW, FEX_APP_CONFIG and
  Wine's own esync, fsync and NTSync switches. Two values builds only set for themselves are no
  longer listed.
- `proton-manager --describe KEY` prints what was found for an option.

## [1.3.2] - 2026-12-14 — Release changelogs

### Install Proton
- A **Changelog** button next to the latest release, and on every release in the list, shows
  that release's notes in the app: headings, lists, code and GitHub's Important / Note /
  Warning callouts, without leaving Proton Manager.

## [1.3.1] - 2026-12-14 — ML FG and FSR RR fixes

### Games
- The **ML FG** switch only shows for games whose Frame Generation column has FSR frame
  generation (or with OptiScaler on). It no longer appears for games with only DLSS frame
  generation or an FSR 3.1 upscaler, where there's nothing for it to replace.
- **FSR RR** only counts AMD's Ray Regeneration (denoiser 1.1 and newer). The older FidelityFX
  SDK denoiser some games ship (such as Black Myth: Wukong) is no longer listed.
- An FSR 3.0 frame generation tag no longer shows a ↑ it doesn't get.

## [1.3.0] - 2026-12-14 — Game icons, frame generation, ray reconstruction and upgrade previews

### Games
- Each game shows its icon (from Steam's and Heroic's own image caches) in front of its title.
- New columns, in order: Title, Launcher, Proton, Launch settings, Upscalers, **Frame
  Generation**, **Ray Reconstruction**, MangoHud, GameMode, OptiScaler, ML FG and Prefix. The
  table scrolls sideways with the checkbox and title kept in view.
- **Frame Generation** shows the DLSS, FSR and XeSS frame generation each game ships; **Ray
  Reconstruction** shows DLSS Ray Reconstruction and AMD FSR Ray Regeneration.
- Hover any upscaler, frame generation or ray reconstruction tag to see the version the game
  ships. When an updater is on for that game, it also says what it upgrades to and which launch
  option does it, and the tag gets a ↑. On Wineland that's the all-in-one
  PROTON_UPSCALER_UPGRADE (with the versions from the build's own catalogs, and what your GPU can
  use); on GE and CachyOS it's the individual PROTON_DLSS_UPGRADE, PROTON_XESS_UPGRADE,
  PROTON_FSR4_UPGRADE, PROTON_FFX3_UPGRADE and PROTON_FFX4_UPGRADE switches (and OptiScaler),
  with versions from their downloaded manifest. Nothing is shown as an upgrade when the game
  already ships that version.
- An **ML FG** switch per game (PROTON_MLFG_UPGRADE) when your AMD GPU can run AMD's machine-
  learning frame generation (RDNA 4, or RDNA 3 emulated). It's offered where the game has FSR
  3.1 frame generation for it to replace, or OptiScaler is on.

## [1.2.0] - 2026-12-14 — Upscalers and OptiScaler per game

### Games
- An **Upscalers** column: the DLSS, FSR and XeSS each game ships, read from the DLLs in its
  folder (hover for exact versions, frame generation and ray reconstruction). Scans are cached
  and redone after a game updates. FSR 1 and 2 built into a game's own executable can't be seen.
- An **OptiScaler** switch per game (PROTON_USE_OPTISCALER). It turns on the nightly OptiScaler
  on builds that can fetch it (Wineland), and the latest release elsewhere.
- A ★ marks games where OptiScaler is recommended for your GPU: on AMD, games without FSR 3.1
  (only DLSS or XeSS, or an FSR too old for the FSR 4 upgrade); on NVIDIA, games without DLSS;
  on Intel, games without XeSS.
- `proton-manager --upscalers` lists the same from the command line.

## [1.1.0] - 2026-12-14 — Sidebar layout, options for all games, launcher restarts

### Layout
- A sidebar with four sections: Games, Proton builds, Proton options and Settings. Counts and
  badges show what needs attention; prefix updates, sync status, launcher status and Refresh
  sit at the bottom of the sidebar.
- Activity opens as a drawer from the side instead of taking a page.
- The launch settings guide is now called **Proton options**.

### Options for all games
- Every option in Proton options has an **All games** switch. On, it goes into each Proton build
  that reads it (user_settings.py, put back after every update and install), so every game on
  those builds gets it, including games you add later. A game's own value still wins, and Steam
  doesn't need closing.
- The Games list shows these as dashed tags; a build's defaults page lists them too.
- A hand-made user_settings.py is kept: its values become that build's own defaults.

### Default Proton for new games
- "New games use" on the Proton builds page sets Steam's default Proton and Heroic's default for
  games it hasn't set up yet.

### Restart instead of close
- When a change needs Steam or Heroic closed, Proton Manager now restarts it: it closes the
  launcher, writes the change, then starts it again (in the tray, if Steam was started silently).

### Recommended for your PC
- Proton options has a "Recommended for your PC" view. It looks at your GPU maker, your session
  (Wayland or X11) and your games, and suggests options to try per game, with the reason for each.

## [1.0.0] - 2026-12-14 — First release

### Proton builds
- Install, update and uninstall GE-Proton, Proton-CachyOS, Proton-Wineland, DW-Proton,
  Proton-EM, Proton-RTSP and Proton-Sarek, with a copy for each launcher (Steam, which Lutris
  and Faugus share, and Heroic).
- "Latest" builds update themselves hourly in the background. Releases marked as broken are
  skipped, and a build on one is rolled back.
- A default CPU variant per family (Proton-CachyOS), used for installs and updates.

### Games
- One list of Steam and Heroic games: filter, search, and group by Proton or launcher.
- Bulk changes: Proton, prefix updates and launch settings for any selection.
- MangoHud and GameMode toggles per game. A global MangoHud is detected and can be turned off.
- Launch settings guide: every setting your builds read, what it does and which builds support it.

### Prefixes
- Prefix updates after Proton changes, in the background, with an optional hidden wineboot
  and per-game notifications.

### Install
- A pacman repository on the releases page; updates arrive with your system update, and the
  app offers a restart once one is installed.
