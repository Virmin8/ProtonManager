# Changelog

## [1.1.0] - 2026-12-14 — Sidebar layout, launcher restarts, recommendations

### Layout
- A sidebar with four sections: Games, Proton builds, Proton options and Settings. Counts and
  badges show what needs attention; prefix updates, sync status, launcher status and Refresh
  sit at the bottom of the sidebar.
- Activity opens as a drawer from the side instead of taking a page.
- The launch settings guide is now called **Proton options**.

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
