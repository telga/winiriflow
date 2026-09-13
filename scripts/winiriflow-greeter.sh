#!/bin/sh
# Run WiniriFlow on the greetd login screen, then the real greeter.
# Do NOT exec the greeter — that orphans the client after login.
#
# /etc/greetd/config.toml:
#   [default_session]
#   command = "/usr/local/bin/winiriflow-greeter -- tuigreet --time --remember --remember-session --sessions /usr/share/wayland-sessions"
#   user = "greeter"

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
cleanup() {
    kill "$CLIENT_PID" 2>/dev/null || true
    wait "$CLIENT_PID" 2>/dev/null || true
}
trap cleanup EXIT INT TERM

if [ "$#" -eq 0 ]; then
    wait "$CLIENT_PID"
    exit
fi

if [ "$1" = "--" ]; then
    shift
fi

# Child, not exec — so cleanup runs when you log in.
"$@"
status=$?
cleanup
trap - EXIT INT TERM
exit "$status"
