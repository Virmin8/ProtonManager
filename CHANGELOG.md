# Changelog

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
