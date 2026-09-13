#!/bin/sh
# Persist /dev/uinput so Super works after reboot.
#   sudo ./scripts/install-uinput.sh
set -eu
echo uinput | tee /etc/modules-load.d/uinput.conf >/dev/null
modprobe uinput || true
printf '%s\n' 'KERNEL=="uinput", MODE="0666", OPTIONS+="static_node=uinput"' \
    >/etc/udev/rules.d/99-winiriflow-uinput.rules
udevadm control --reload-rules
udevadm trigger --name-match=uinput || true
chmod 666 /dev/uinput 2>/dev/null || true
if [ -n "${SUDO_USER:-}" ]; then
    usermod -aG input "$SUDO_USER" || true
fi
usermod -aG input greeter 2>/dev/null || true
echo "uinput is persistent. Super should work after the next reboot."
echo "If you were just added to group input, log out once."
