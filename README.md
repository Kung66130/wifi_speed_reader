# Wifi Speed Monitor (Rust + Win32)

Ultra-lightweight floating HUD widget for Windows showing live **Download Speed**, **CPU Temperature**, and **Battery Charge/Discharge Wattage**.

Rewritten in **Rust + Native Win32 API** for minimal footprint:
- **~3.6 MB Private RAM** (down from ~34 MB in Python/Tkinter)
- **~255 KB** single executable (`wifi_monitor_rs.exe`)
- Zero runtime dependencies

## Download

Grab the latest binary from the **[Releases](../../releases)** page:
- Download `WifiMonitor-Rust-v0.1.0-win64.zip` (includes `wifi_monitor_rs.exe` and `icon.ico`), extract, and run `wifi_monitor_rs.exe`.

## Features & Controls

- **Always-on-top borderless HUD** (no taskbar button, System Tray icon included)
- **Drag** with left mouse button to reposition (auto-saved to `widget_config.json`)
- **Double-click** or **Right-click → Settings** to adjust **Font Size** (8–20 pt) and **Opacity** (20%–100%)
- **`Ctrl+Alt+W`** global hotkey to toggle visibility
- **CPU Temp sources:** LibreHardwareMonitor / OpenHardwareMonitor (HTTP or WMI) with Windows ACPI ThermalZone fallback

## Build from Source

Requires [Rust](https://rustup.rs/) on Windows:

```powershell
cd rust_monitor
cargo build --release
```

Output binary: `rust_monitor/target/release/wifi_monitor_rs.exe`
