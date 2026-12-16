# Wifi Speed Monitor (Rust + Win32)

An ultra-lightweight, always-on-top floating HUD widget for Windows that displays real-time **Network Download Speed**, **CPU Temperature**, and **Battery Charge/Discharge Wattage** — without a taskbar button or heavy runtime overhead.

Rewritten from Python/Tkinter (`wifi_monitor.pyw`) to **Rust + Native Win32 API** (`rust_monitor`) for maximum efficiency.

## Highlights

| Metric | Legacy Python (`WifiMonitor.exe`) | Rust + Win32 (`wifi_monitor_rs.exe`) |
| :--- | :---: | :---: |
| **Private RAM** | ~33.8 MB | **~3.6 MB** (~90% less) |
| **Working Set** | ~60.7 MB | **~22.0 MB** |
| **Disk Size** | ~49.6 MB (folder) | **~255 KB** (single `.exe`) |
| **Dependencies** | Python + Tcl/Tk + WMI + Pillow | **None** (native Win32 API) |

## Download & Quick Start

1. Go to the **[Releases](https://github.com/Kung66130/wifi_speed_reader/releases)** page.
2. Download **`WifiMonitor-Rust-v0.1.0-win64.zip`** (or standalone `wifi_monitor_rs.exe`).
3. Extract and run `wifi_monitor_rs.exe` (keep `icon.ico` in the same folder if you want the custom tray icon).

### Run at Windows Startup (Optional)
- Run `Enable_Startup.bat` to add a shortcut to your Windows Startup folder.
- Run `Disable_Startup.bat` to remove it anytime.

## Features

- **Real-time Download Speed:** Measured directly via Win32 `GetIfTable2` (`▼ X.XMb`).
- **CPU Temperature:** Automatically discovers and caches the best available sensor source:
  1. LibreHardwareMonitor HTTP (`localhost:8085/data.json`)
  2. OpenHardwareMonitor HTTP (`localhost:8080/data.json`)
  3. LibreHardwareMonitor / OpenHardwareMonitor WMI (`IWbemLocator`)
  4. Windows ACPI Thermal Zone (`Win32_PerfRawData_Counters_ThermalZoneInformation`)
  - Color-coded by temperature: Green (`< 60°C`), Amber (`60–79°C`), Red (`>= 80°C`).
- **Battery Wattage:** Uses `CallNtPowerInformation(SystemBatteryState)` to show charging/discharging power (`W` / `mW`) when plugged in and active.
- **Borderless Always-on-Top HUD:** Uses `WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED` with double-buffered GDI ClearType rendering and automatic width sizing.
- **Single Instance:** Prevents duplicate instances via a Windows mutex (`Local\WifiSpeedReaderRustWidget`).

## Controls

| Action | Behavior |
| :--- | :--- |
| **Left-click + Drag** | Move the HUD anywhere on screen (position auto-saved) |
| **Double-click** | Open **Settings** window (Font Size `8–20 pt`, Opacity `20%–100%`) |
| **Right-click** | Open context menu (**Settings** / **Shutdown App**) |
| **`Ctrl + Alt + W`** | Global hotkey to toggle HUD visibility |
| **System Tray Icon** | Left-click to show HUD; Right-click for **Show / Hide / Settings / Shutdown App** |

## Configuration (`widget_config.json`)

Created automatically next to `wifi_monitor_rs.exe` when you move the widget or change settings:

```json
{
  "x": 0,
  "y": 1030,
  "font_size": 14,
  "opacity": 1.0
}
```

## Build from Source

Requires [Rust](https://rustup.rs/) on Windows:

```powershell
cd rust_monitor
cargo build --release
```

The compiled binary will be at `rust_monitor/target/release/wifi_monitor_rs.exe`.

## Repository Structure

- `rust_monitor/` — Rust + Win32 implementation (`src/main.rs`, `src/metrics.rs`, `src/settings_wnd.rs`, `src/config.rs`)
- `wifi_monitor.pyw` — Legacy Python/Tkinter version
- `Run_WifiMonitor.bat`, `Enable_Startup.bat`, `Disable_Startup.bat` — Windows launcher & startup helper scripts
