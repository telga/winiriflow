#!/bin/sh
# Run WiniriFlow on the greetd login screen, then start the real greeter.
#
# /etc/greetd/config.toml:
#   [default_session]
#   command = "/usr/local/bin/winiriflow-greeter -- tuigreet --cmd niri-session"
#   user = "greeter"
#
# Copy your working PSK/IP to a system config the greeter user can read:
#   sudo mkdir -p /etc/winiriflow
#   sudo cp ~/.config/winiriflow/config.toml /etc/winiriflow/config.toml
#   sudo chmod 644 /etc/winiriflow/config.toml
#
# Greeter needs /dev/uinput:
#   echo 'KERNEL=="uinput", GROUP="input", MODE="0660"' | sudo tee /etc/udev/rules.d/99-uinput.rules
#   sudo usermod -aG input greeter
#   sudo udevadm control --reload-rules

set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CLIENT="${WINIRIFLOW_CLIENT:-}"
if [ -z "$CLIENT" ]; then
    for cand in \
        /usr/local/bin/winiriflow-client \
        "$SCRIPT_DIR/winiriflow-client" \
        /usr/bin/winiriflow-client
    do
        if [ -x "$cand" ]; then
            CLIENT=$cand
            break
        fi
    done
fi
if [ -z "${CLIENT:-}" ] || [ ! -x "$CLIENT" ]; then
    echo "winiriflow-client not installed for the greeter" >&2
    exec "$@"
fi

export WINIRIFLOW_CONFIG="${WINIRIFLOW_CONFIG:-/etc/winiriflow/config.toml}"

"$CLIENT" --headless &
CLIENT_PID=$!
trap 'kill "$CLIENT_PID" 2>/dev/null || true' EXIT INT TERM

if [ "$#" -eq 0 ]; then
    wait "$CLIENT_PID"
    exit
fi

if [ "$1" = "--" ]; then
    shift
fi
exec "$@"
