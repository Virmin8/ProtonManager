<h1 align="center">Proton Manager</h1>

<p align="center">
  <img src="https://img.shields.io/github/v/release/Virmin8/ProtonManager?label=release" alt="latest release">
  <img src="https://img.shields.io/badge/install-pacman%20%C2%B7%20AppImage-blue" alt="install: pacman, AppImage">
  <img src="https://img.shields.io/badge/launchers-Steam%20%C2%B7%20Heroic%20%C2%B7%20Lutris%20%C2%B7%20Faugus-success" alt="Steam, Heroic, Lutris, Faugus">
</p>

**One app for your Proton builds and the games that use them.** Play your games: Steam's
through Steam, and the rest (from Heroic, Lutris, Faugus, or your own installers) right here,
each with a prefix of its own. Install and update GE-Proton, Proton-CachyOS, Proton-Wineland
and others, switch games between them in bulk, edit launch settings, and keep every game's
prefix up to date after a Proton update.

<sub>🤖 Built with help from [Claude](https://claude.com/claude-code), Anthropic's AI coding assistant.</sub>

<p align="center">
  <img src="docs/screenshots/library.png" alt="The Games tab: a grid of game covers, each marked Steam or Proton Manager with its ProtonDB rating and a Play button" width="850">
</p>

## ✨ Features

- 🎮 **A game launcher of its own**: your games as covers or a list, with ProtonDB ratings.
  Steam games start through Steam; the rest run here through umu-run, each with its own prefix.
  Stop a game (and everything it started) with one click, even after Proton Manager restarts.
- 💾 **Prefix backups**: back up a game's prefix to one file and restore it if an update or a
  mod breaks the game, or when adding it again (from any backup file). Each backup keeps the
  game's launch options, switches and cover too, to restore with it. Or back up every game on a
  schedule, to another drive if you like.
- 🧩 **Works with SCSKiller**: your games show up in SCSKiller, its shader recorder works for
  them, their prefixes are kept the way it needs them, and each game shows SCSKiller's verdict
  (shaders compiled, ready to compile, or needs a recording). Turn on *Own shader cache for each
  game* and every game keeps its shaders in a folder of its own with no size limit, which SCSKiller
  compiles into, so one big game can't push out another's.
- ⏪ **Undo a bad Proton update**: if a game closes right after starting on a build that was just
  updated, go back to the release it last ran on in one click; the build stays there until a
  newer release is out.
- 💾 **See where the space goes**: prefixes, shader caches, Proton builds and backups, measured;
  clear out what Steam left behind for games you uninstalled.
- 📥 **Bring your games over**: import them from Heroic, Lutris and Faugus with their settings,
  keeping their prefixes where they are (or moving, copying, or starting fresh) and the play
  time they counted. Add a game
  you already have, or run your own installer (setup.exe, .msi) and add the game afterwards.
- 🖼 **Cover art to choose from**: Steam's, SteamGridDB's (with a free key), Heroic's, or your own.
- 🧷 **System tray**: play recent games or stop one from the tray, and start at login with
  just the tray icon.
- 🎨 **Two looks, light and dark**: the Classic look or the Flat look, each in light,
  dark or following the desktop. Menus and controls follow the theme, and narrow windows switch
  the sidebar to an icon rail.
- 📦 **Install, update and uninstall Proton builds**: GE-Proton, Proton-CachyOS (pick your CPU
  variant), Proton-Wineland, DW-Proton, Proton-EM, Proton-RTSP and Proton-Sarek, with each release's changelog readable in the app.
- 🔁 **"Latest" builds that keep themselves current**: an hourly background check updates them
  in place, so games set to them never need switching. Releases their makers mark as broken
  ("bugged, do not use") are skipped, and a build already on one is rolled back.
- 🚀 **Per launcher**: Steam (plus Lutris and Faugus, which use Steam's folder) and Heroic each
  get their own copy, shown as one build with a row per launcher.
- 🧮 **Bulk changes**: select any number of Steam and Heroic games and switch their Proton,
  update their prefixes, or change launch settings in one go.
- 🧰 **Launch settings**: environment variables, MangoHud and GameMode per game, with
  presets. Steam launch options and Heroic's own settings are both handled.
- 📖 **Proton options**: every option your installed builds actually read (found in their
  scripts), what it does, and which builds support it. **Recommended for your PC** suggests
  ones to try, based on your GPU, your session and your games. Switch one on for **all games**
  (Proton gives it to every game on that build, marked `*`), and off again for just the game
  that doesn't like it.
- ✅ **See what reached the game**: start a game from Proton Manager and its panel shows which
  launch options the game really got, including the ones Proton added itself.
- 🔍 **Upscalers per game**: see the DLSS, FSR and XeSS upscaling, frame generation and ray
  reconstruction each game ships, and what the updaters you've turned on will upgrade them to.
  Switch OptiScaler on per game, with a ★ where it suits your GPU, and AMD's ML frame generation
  on supported AMD cards.
- 🌐 **Options for all games**: switch a Proton option on once and every game whose Proton
  reads it gets it, including games you install later. A game's own value still wins.
- 🆕 **Default Proton for new games**, for Steam and for Heroic.
- 🔄 **Restarts Steam and Heroic for you**: they must be closed while their game settings
  change, so Proton Manager closes the launcher, saves the change and starts it again.
- 🧪 **Prefix updates**: after a Proton update, each game's prefix is updated (`wineboot -u`)
  in the background, so the first launch doesn't stall and tools that read the prefix keep working.
- 🔧 **Per-build defaults**: variables every game on a build gets, kept across updates.

## 📸 Screenshots

| | |
| --- | --- |
| **A game's panel**: Proton, switches, program, its Steam match and ProtonDB rating ![Game panel](docs/screenshots/panel.png) | **Add a game**: one you have, with a new prefix or one from a backup ![Add a game](docs/screenshots/add.png) |
| **Game settings**: every game's Proton, launch settings, upscalers and switches ![Game settings](docs/screenshots/games.png) | **Proton builds**: one card per build, a row per launcher ![Proton builds](docs/screenshots/builds.png) |
| **Install Proton**: releases with their changelogs, broken ones flagged ![Install](docs/screenshots/install.png) | **Settings**: startup, tray, prefixes and background services ![Settings](docs/screenshots/settings.png) |
| **Launch settings**: one grid for many games ![Launch settings](docs/screenshots/launch.png) | **Proton options**: what every option does, and which suit your PC ![Proton options](docs/screenshots/guide.png) |

## 📥 Install

### Arch Linux, CachyOS (pacman)

1. Add the Proton Manager repository to the end of `/etc/pacman.conf`:
   ```ini
   [proton-manager]
   SigLevel = Optional TrustAll
   Server = https://github.com/Virmin8/ProtonManager/releases/latest/download
   ```
2. Install it:
   ```bash
   sudo pacman -Syu proton-manager
   ```
3. Open **Proton Manager** from your app menu once. It sets up its background services for
   your user: prefix updates after Proton changes and the hourly check for Proton build
   updates. Scheduled backups are added when you turn them on. All run whether or not the
   app is open.

**Updates** to Proton Manager arrive with your normal system update (`sudo pacman -Syu`,
or your update notifier). The app tells you when a new version is out, and shows **Restart**
once it's installed.

The repository is unsigned, so `TrustAll` is needed. That's the same trust as downloading the
package from [Releases](../../releases) and installing it with
`sudo pacman -U ./proton-manager-x.y.z-1-x86_64.pkg.tar.zst`.

### Any distribution (AppImage)

1. Download `Proton-Manager-x.y.z-x86_64.AppImage` from [Releases](../../releases) into a folder
   it can stay in, such as `~/Applications`, and make it executable.
2. Run it. It sets up the same background services for your user, which run that file.

It needs a distribution from 2022 or later (glibc 2.35: Ubuntu 22.04, Fedora 36, Debian 12) with
systemd. The app tells you when a new version is out: download it, delete the old file and open the
new one once, so that the services follow. The tools under [Good to know](#-good-to-know) come
from your distribution.

### Uninstall

```bash
systemctl --user disable --now proton-manager-sync.path proton-manager-sync.timer proton-manager-update.timer proton-manager-backup.timer
sudo pacman -R proton-manager   # or delete the AppImage
```

Your Proton builds, prefixes, backups and settings (`~/.config/proton-manager`) are kept.

## 🛠 Good to know

- **Steam and Heroic must be closed** while their settings are changed, or they write their own
  copy back. The app offers to close them, and backs up Steam's files first.
- **MangoHud**: set it up in Goverlay or `~/.config/MangoHud/MangoHud.conf`, and turn it on
  per game here. If it's on for everything (Goverlay's *Global Enable*), the app says so and can
  turn that off.
- **Playing games here needs [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher)**
  (on Arch `sudo pacman -S umu-launcher`). Steam games
  don't: they start through Steam.
- **No window during prefix updates**: install `xorg-server-xvfb` and turn on *Hide wineboot*
  in Settings.

## 🧑‍💻 Building from source

Needs Rust, Node.js and the Tauri 2 dependencies (`webkit2gtk-4.1`, `gtk3`, `libsoup3`).

```bash
npm ci
npm run tauri build -- --no-bundle     # src-tauri/target/release/proton-manager
npm test                               # the screen's helpers
cd src-tauri && cargo test --release   # tests run against a fake home, never your real files
cargo fmt                              # the style is in src-tauri/rustfmt.toml
```

`proton-manager --help` lists the command-line options (`--sync`, `--update-builds`,
`--install`, `--options DIR` and more).

Releases: bump the version in `package.json`, `src-tauri/Cargo.toml` and
`src-tauri/tauri.conf.json`, add a `## [x.y.z]` section to `CHANGELOG.md`, then push a
`vx.y.z` tag. The release workflow builds the package, the pacman repository and the AppImage.

## 📄 License

[AGPL-3.0](LICENSE)
