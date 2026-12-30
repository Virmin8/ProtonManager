#!/usr/bin/env bash
# Runs an AppImage on a virtual screen with an empty home folder: its command line, its window, and
# what its programs inherit. Saves appimage.png.
set -euo pipefail
image="$(realpath "$1")"
chmod +x "$image"
export HOME="$(mktemp -d)" APPIMAGE_EXTRACT_AND_RUN="${APPIMAGE_EXTRACT_AND_RUN:-1}"
export XDG_RUNTIME_DIR="$HOME/run" XDG_CONFIG_HOME="$HOME/.config" XDG_DATA_HOME="$HOME/.local/share"
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS
mkdir -m 700 "$XDG_RUNTIME_DIR"

"$image" --help | grep -q -- --sync
echo "ok: command line"

(cd "$HOME" && "$image" --appimage-extract 'usr/lib/Proton Manager/*' > /dev/null)
[ -s "$HOME/squashfs-root/usr/lib/Proton Manager/scskiller-hook.dll" ]
echo "ok: SCSKiller add-on"

# A stand-in for the browser writes down the environment it gets; systemctl must not reach the real one.
mkdir "$HOME/bin"
printf '#!/bin/sh\nenv > "%s/systemctl.env"\n' "$HOME" > "$HOME/bin/systemctl"
chmod +x "$HOME/bin/systemctl"
export PATH="$HOME/bin:$PATH" IMAGE="$image" SHOT="$PWD/appimage.png"
timeout 90 dbus-run-session -- xvfb-run -a -s '-screen 0 1400x900x24' bash -c '
  LIBGL_ALWAYS_SOFTWARE=1 "$IMAGE" & app=$!
  colors=0
  for _ in $(seq 30); do
    sleep 2
    kill -0 $app || { echo "it quit"; exit 1; }
    import -window root "$SHOT"
    colors="$(identify -format %k "$SHOT")"
    [ "$colors" -gt 200 ] && break
  done
  sleep 4; import -window root "$SHOT"
  echo "$colors colors on screen"
  [ "$colors" -gt 200 ] || { echo "the window is empty"; exit 1; }
  pkill -P $app; kill $app 2>/dev/null; true
'
echo "ok: window"

# an installed package goes first
exe="$image"; [ ! -e /usr/bin/proton-manager ] || exe=/usr/bin/proton-manager
service="$HOME/.config/systemd/user/proton-manager-sync.service"
grep -q "ExecStart=$exe --sync" "$service" || { grep ExecStart= "$service"; echo "the services do not run $exe"; exit 1; }
echo "ok: the services run $exe"
[ -s "$HOME/systemctl.env" ] || { echo "systemctl was not called"; exit 1; }
if grep -E '^(LD_LIBRARY_PATH|PYTHONHOME|APPDIR|GTK_PATH|GIO_MODULE_DIR)=' "$HOME/systemctl.env"; then
  echo "programs inherit the AppImage's environment"; exit 1
fi
echo "ok: programs get a clean environment"
