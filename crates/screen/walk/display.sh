#!/usr/bin/env bash
# Runs a command on a private virtual display with Mesa's software Vulkan driver. Several can run at once.
# Nothing listens on the network, and only programs with the cookie can connect.
set -euo pipefail
folder=$(mktemp -d)
cookie=$(mcookie)
# xauth complains when it has to create a file.
touch "$folder/server" "$folder/client"
xauth -q -f "$folder/server" add :0 . "$cookie"
mkfifo "$folder/number"
Xvfb -displayfd 3 -screen 0 1400x1000x24 -nolisten tcp -auth "$folder/server" 3>"$folder/number" 2>/dev/null &
server=$!
trap 'kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; rm -r "$folder"' EXIT
read -r number <"$folder/number"

# Both walks only send input to this display, so they can't reach a real desktop.
export DISPLAY=":$number" XAUTHORITY="$folder/client" WALK_DISPLAY=":$number"
xauth -q -f "$XAUTHORITY" add "$DISPLAY" . "$cookie"
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export VK_DRIVER_FILES=$VK_ICD_FILENAMES
unset WAYLAND_DISPLAY WAYLAND_SOCKET
# The graphics driver and the fonts keep files for the next time. They belong into this folder too, not into the home folder
# of whoever runs this.
export HOME="$folder/home" XDG_CACHE_HOME="$folder/cache" MESA_SHADER_CACHE_DIR="$folder/driver"
mkdir "$HOME" "$XDG_CACHE_HOME" "$MESA_SHADER_CACHE_DIR"
"$@"
