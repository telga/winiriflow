#!/bin/sh
# Start WiniriFlow in the background. No terminal needed.
#
#   ./winiriflow-client-boot.sh            # detach and look for the Windows host
#   ./winiriflow-client-boot.sh --install  # enable login + optional greeter hooks
#   ./winiriflow-client-boot.sh --foreground
#
# Niri (no terminal):
#   spawn-at-startup "~/.local/bin/winiriflow-client-boot"
#
# greetd greeter (login screen):
#   command = "/usr/local/bin/winiriflow-greeter -- tuigreet --cmd niri-session"

set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CLIENT="${WINIRIFLOW_CLIENT:-}"
find_client() {
    if [ -n "$CLIENT" ] && [ -x "$CLIENT" ]; then
        return
    fi
    for cand in \
        "$SCRIPT_DIR/winiriflow-client" \
        "$HOME/.local/bin/winiriflow-client" \
        /usr/local/bin/winiriflow-client \
        "$HOME/winiriflow/target/release/winiriflow-client"
    do
        if [ -x "$cand" ]; then
            CLIENT=$cand
            return
        fi
    done
    echo "winiriflow-client not found. Build it, then re-run." >&2
    echo "  cargo build --release -p winiriflow-client" >&2
    exit 1
}

wait_for_wayland() {
    i=0
    while [ "$i" -lt 45 ]; do
        if [ -n "${WAYLAND_DISPLAY:-}" ]; then
            return 0
        fi
        i=$((i + 1))
        sleep 1
    done
    return 1
}

install_user() {
    find_client
    mkdir -p "$HOME/.local/bin" "$HOME/.config/systemd/user" "$HOME/.config/autostart"
    if [ "$CLIENT" != "$HOME/.local/bin/winiriflow-client" ]; then
        cp -f "$CLIENT" "$HOME/.local/bin/winiriflow-client"
        CLIENT="$HOME/.local/bin/winiriflow-client"
    fi
    cp -f "$SCRIPT_DIR/winiriflow-client-boot.sh" "$HOME/.local/bin/winiriflow-client-boot"
    chmod +x "$HOME/.local/bin/winiriflow-client" "$HOME/.local/bin/winiriflow-client-boot"

    cat > "$HOME/.config/systemd/user/winiriflow-client.service" <<EOF
[Unit]
Description=WiniriFlow client (look for Windows host)
After=graphical-session.target
PartOf=graphical-session.target

[Service]
Type=simple
ExecStart=$HOME/.local/bin/winiriflow-client --tray
Restart=always
RestartSec=2

[Install]
WantedBy=graphical-session.target
EOF

    cat > "$HOME/.config/autostart/WiniriFlow-Client.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=WiniriFlow
Comment=Look for the Windows host and share keyboard/mouse
Exec=$HOME/.local/bin/winiriflow-client --tray
Icon=input-keyboard
Terminal=false
X-GNOME-Autostart-enabled=true
StartupNotify=false
EOF

    rm -f "$HOME/.config/autostart/WiniriFlow-Client.desktop"
    if command -v systemctl >/dev/null 2>&1; then
        systemctl --user disable --now winiriflow-client.service >/dev/null 2>&1 || true
        systemctl --user daemon-reload
    fi

    ensure_niri_jp

    echo "Installed binary only. One copy at login — add this to ~/.config/niri/config.kdl:"
    echo "  spawn-at-startup \"$HOME/.local/bin/winiriflow-client-boot\""
    echo "Do not also enable the systemd unit or a .desktop autostart."
    echo "Greeter: copy scripts/winiriflow-greeter.sh to /usr/local/bin/winiriflow-greeter"
    echo "Super after reboot: sudo $SCRIPT_DIR/install-uinput.sh"
}

ensure_niri_jp() {
    niri="$HOME/.config/niri/config.kdl"
    [ -f "$niri" ] || return 0
    if grep -q 'layout "jp"' "$niri"; then
        return 0
    fi
    if grep -q 'xkb {' "$niri"; then
        return 0
    fi
    printf '\ninput {\n    keyboard {\n        xkb {\n            layout "jp"\n        }\n    }\n}\n' >>"$niri"
}

already_running() {
    if command -v pgrep >/dev/null 2>&1; then
        pgrep -u "$(id -u)" -f 'winiriflow-client( |$)' >/dev/null 2>&1
    else
        return 1
    fi
}

run_client() {
    find_client
    if already_running; then
        echo "WiniriFlow client already running"
        exit 0
    fi
    if [ -n "${WAYLAND_DISPLAY:-}" ]; then
        exec "$CLIENT" --tray
    fi
    if wait_for_wayland; then
        exec "$CLIENT" --tray
    fi
    exec "$CLIENT" --headless
}

case "${1:-}" in
    --install)
        install_user
        ;;
    --foreground)
        run_client
        ;;
    --headless|--greeter)
        find_client
        exec "$CLIENT" --headless
        ;;
    *)
        find_client
        mkdir -p "${XDG_STATE_HOME:-$HOME/.local/state}/winiriflow"
        LOG="${XDG_STATE_HOME:-$HOME/.local/state}/winiriflow/client.log"
        # Detach so this works from a TTY, greetd, or niri with no window.
        nohup "$0" --foreground >>"$LOG" 2>&1 &
        echo "WiniriFlow started (looking for host). log: $LOG"
        ;;
esac
