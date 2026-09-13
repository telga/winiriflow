# WiniriFlow

Software KVM for a **Windows Server host** and a **Linux Niri client** (CachyOS). One keyboard and mouse on Windows, cursor edge-crossing onto Niri, text clipboard both ways, and a matching slate-grey UI on both machines.

The client is Linux-only. Niri is a Wayland compositor — do not build or run `winiriflow-client` on Windows. On Windows, build `winiriflow-server` only.

Niri compositor shortcuts (`Super+…`) do not fire from the virtual keyboard. Application shortcuts do. `Ctrl+Alt+Pause` always returns the pointer to Windows.

## Build

### Windows host

Needs a Rust toolchain and the MSVC C++ build tools.

```powershell
cd winiriflow
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
cargo build --release -p winiriflow-server
```

Run `target\release\winiriflow-server.exe`. First launch opens the window. `--tray` starts hidden in the tray (used for login autostart).

Open TCP port **24808** inbound on the Windows firewall if the client cannot connect:

```powershell
New-NetFirewallRule -DisplayName "WiniriFlow" -Direction Inbound -Protocol TCP -LocalPort 24808 -Action Allow
```

### Linux / Niri client (CachyOS)

Build this on the Linux machine that runs niri, not on Windows.

```bash
sudo pacman -S rust gcc pkgconf wayland wayland-protocols libxkbcommon \
  gtk3 xdotool libappindicator-gtk3
cargo build --release -p winiriflow-client
./target/release/winiriflow-client
```

Niri already exposes `zwlr_virtual_pointer_v1`, `zwp_virtual_keyboard_v1`, and `ext_data_control_v1`. No desktop portal is required.

The `libayatana-appindicator is deprecated` line is harmless. The tray icon only appears if Waybar (or another StatusNotifier host) is running. The window works without a tray.

## Use

1. On Windows, set listen address / port / shared key, place the Niri rectangle on an edge of the Windows displays, then **Start sharing**.
2. On Niri, enter the Windows IP, same port and key, then **Connect**.
3. Move the Windows cursor off the shared edge. Input is injected on Niri. Move back off the opposite edge (or press `Ctrl+Alt+Pause`) to return.

Closing a window hides it to the tray. **Quit** from the tray exits. Enable **Start with Windows** / **Start with session** so the tray comes up at login.

## Niri tray

Niri has no built-in tray. Add a StatusNotifier host such as Waybar:

```kdl
// config.kdl
spawn-at-startup "winiriflow-client" "--tray"
```

```json
// waybar config
"tray": { "spacing": 8 }
```

Or toggle **Start with session** in the client; that writes `~/.config/autostart/WiniriFlow-Client.desktop`.

## Config

| Machine | Path |
| --- | --- |
| Windows | `%APPDATA%\winiriflow\config.toml` |
| Linux | `~/.config/winiriflow/config.toml` |

The host layout editor writes `client_x` / `client_y`. The UI is the editor; the file is just persistence.

## Limits

- Text clipboard only in this version
- No file drag-and-drop
- Not compatible with the Synergy / Deskflow wire protocol
- Must run in an interactive Windows desktop session (not Session 0 / Server Core)
- Niri binds from the virtual keyboard are not delivered (Smithay)
