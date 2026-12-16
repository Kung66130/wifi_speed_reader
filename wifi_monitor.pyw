import sys
from pathlib import Path

import tkinter as tk
import threading
import time
import psutil
import json
import os
import subprocess
from PIL import Image, ImageDraw
try:
    import pystray
    from pystray import MenuItem as TrayMenuItem
    PYSTRAY_AVAILABLE = True
except Exception:
    pystray = None
    TrayMenuItem = None
    PYSTRAY_AVAILABLE = False

# ── DPI Awareness & ctypes ───────────────────────────────────────────────────
try:
    import ctypes
    from ctypes import windll
    try:    windll.shcore.SetProcessDpiAwareness(1)
    except: pass
except ImportError:
    pass

# ── WMI (fast CPU temp, no subprocess) ──────────────────────────────────────
try:
    import wmi as _wmi_module
    _wmi_conn    = _wmi_module.WMI()
    WMI_AVAILABLE = True
except Exception:
    _wmi_conn     = None
    WMI_AVAILABLE = False

# ── Global Hotkey ────────────────────────────────────────────────────────────
try:
    import keyboard
    KEYBOARD_AVAILABLE = True
except Exception:
    KEYBOARD_AVAILABLE = False

# ── Battery WinAPI Structure ─────────────────────────────────────────────────
from ctypes import Structure, c_ubyte, c_ulong, c_long, byref, sizeof

class SYSTEM_BATTERY_STATE(Structure):
    _fields_ = [
        ("AcOnLine",          c_ubyte),
        ("BatteryPresent",    c_ubyte),
        ("Charging",          c_ubyte),
        ("Discharging",       c_ubyte),
        ("Spare1",            c_ubyte * 3),
        ("Tag",               c_ubyte),
        ("MaxCapacity",       c_ulong),
        ("RemainingCapacity", c_ulong),
        ("Rate",              c_long),
        ("EstimatedTime",     c_ulong),
        ("DefaultAlert1",     c_ulong),
        ("DefaultAlert2",     c_ulong),
    ]

# ── Win32 Window Styles ───────────────────────────────────────────────────────
GWL_EXSTYLE      = -20
WS_EX_TOOLWINDOW = 0x00000080
WS_EX_APPWINDOW  = 0x00040000

# ── Design Tokens ────────────────────────────────────────────────────────────
TRANSPARENT = "#010101"   # tkinter transparentcolor key
BG          = "#0d1117"   # widget background (GitHub dark)
BORDER      = "#30363d"   # border / separator
DIM         = "#8b949e"   # dim / label text
NET_CLR     = "#58a6ff"   # network — blue
CHG_CLR     = "#3fb950"   # charging  — green
DIS_CLR     = "#f0883e"   # discharging — amber
CLOSE_CLR   = "#f85149"   # close / error — red

TEMP_COLORS = [           # (threshold, color)
    (60,  "#3fb950"),     # cool   — green
    (80,  "#e3b341"),     # warm   — yellow
    (999, "#f85149"),     # hot    — red
]

CPU_TEMP_DISCOVERY_RETRY_SECONDS = 60
CPU_TEMP_FAILURES_BEFORE_REDISCOVER = 3
SINGLE_INSTANCE_MUTEX = r"Local\WifiSpeedReaderWidget"
_instance_mutex = None


def unhide_existing_instance() -> bool:
    """Find running WifiMonitor window and force it to show and lift to front."""
    try:
        user32 = ctypes.windll.user32
        current_pid = os.getpid()
        target_hwnds = []

        def enum_cb(hwnd, lparam):
            pid = ctypes.wintypes.DWORD()
            user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
            if pid.value != current_pid:
                try:
                    p = psutil.Process(pid.value)
                    if p.name() and 'wifimonitor' in p.name().lower():
                        target_hwnds.append(hwnd)
                except Exception:
                    pass
            return True

        WNDENUMPROC = ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.wintypes.HWND, ctypes.wintypes.LPARAM)
        user32.EnumWindows(WNDENUMPROC(enum_cb), 0)

        if target_hwnds:
            for hwnd in target_hwnds:
                user32.ShowWindow(hwnd, 5) # SW_SHOW
                user32.SetForegroundWindow(hwnd)
                user32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0043) # HWND_TOPMOST | SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE
            return True
    except Exception:
        pass
    return False

def acquire_single_instance() -> bool:
    """If an old instance is running, kill it so new launch always creates a fresh visible window."""
    try:
        current_pid = os.getpid()
        for p in psutil.process_iter(['pid', 'name']):
            try:
                if p.info['pid'] != current_pid and p.info['name'] and 'wifimonitor' in p.info['name'].lower():
                    p.kill()
            except Exception:
                pass
    except Exception:
        pass
    return True

def temp_color(c: float) -> str:
    for limit, col in TEMP_COLORS:
        if c < limit:
            return col
    return TEMP_COLORS[-1][1]


# ─────────────────────────────────────────────────────────────────────────────
class WifiWidget(tk.Tk):
    """Compact HUD — Wi-Fi ⬇ | Battery | CPU Temp"""

    W, H = 420, 32

    def __init__(self):
        super().__init__()

        # ── window chrome ────────────────────────────────────────────────────
        self.title("Wifi Speed Monitor")
        # This HUD has no native border or title bar.  Override-redirect keeps
        # it out of the Windows taskbar while preserving the custom drag logic.
        self.overrideredirect(True)
        self.attributes("-topmost", True)
        try:
            self.attributes("-toolwindow", True)
        except tk.TclError:
            pass
        self.config(bg=BG, bd=0, padx=0, pady=0)
        self._visible = True

        # ── icon paths ───────────────────────────────────────────────────────
        if getattr(sys, "frozen", False):
            base = os.path.dirname(sys.executable)
        else:
            try:
                base = os.path.dirname(os.path.abspath(__file__))
            except Exception:
                base = os.path.abspath(".")
        self.base_dir = base
        self._icon_ico = os.path.join(base, "icon.ico")
        self._icon_png = os.path.join(base, "icon.png")

        # ── config ───────────────────────────────────────────────────────────
        self._cfg_path = os.path.join(base, "widget_config.json")
        self.cfg       = self._load_cfg()

        # ── state variables ──────────────────────────────────────────────────
        self.sv_dl  = tk.StringVar(value="···")
        self.sv_bat = tk.StringVar(value="···")
        self.sv_cpu = tk.StringVar(value="··°C")
        self.running = True
        self.monitor_enabled = True
        self._cpu_temp_reader = None
        self._cpu_temp_reader_name = None
        self._cpu_temp_failures = 0
        self._cpu_temp_next_discovery = 0.0
        self._wmi_connections = {}
        self._tray = None

        # ── build ────────────────────────────────────────────────────
        self._build_ui()
        self._bind_events()
        self.bind('<FocusOut>', self._on_focus_lost, add='+')
        self._start_monitor()
        self._keep_on_top()
        self._setup_hotkey()
        self._setup_tray()
        self._apply_geom()
        # Start visible on screen at saved position
        self.deiconify()
        self.lift()
        self.attributes("-topmost", True)
        # Tk can recreate/retitle the native window during deiconify.  Apply
        # the tool-window style once more after the HWND is fully visible so
        # Windows does not create a taskbar button for the HUD.
        self.after(100, self._apply_geom)
        self._visible = True

    def _setup_tray(self):
        """Create a Windows notification-area icon so the HUD has no taskbar entry."""
        if not PYSTRAY_AVAILABLE:
            return
        try:
            image = Image.open(self._icon_ico if os.path.exists(self._icon_ico) else self._icon_png)
            image = image.convert("RGBA")

            def show(_icon=None, _item=None):
                self.after(0, self._show_widget)

            def hide(_icon=None, _item=None):
                self.after(0, self._hide_widget)

            def exit_app(_icon=None, _item=None):
                self.after(0, self._exit_app)

            menu = pystray.Menu(
                TrayMenuItem("Show", show, default=True),
                TrayMenuItem("Hide", hide),
                pystray.Menu.SEPARATOR,
                TrayMenuItem("Exit", exit_app),
            )
            self._tray = pystray.Icon("WifiMonitor", image, "Wifi Speed Monitor", menu)
            threading.Thread(target=self._tray.run, daemon=True).start()
        except Exception:
            self._tray = None

    def _show_widget(self):
        self.monitor_enabled = True
        self.deiconify()
        self.lift()
        self.attributes("-topmost", True)
        self._visible = True

    def _hide_widget(self):
        self.monitor_enabled = False
        self.withdraw()
        self._visible = False

    # ── window icon ──────────────────────────────────────────────────────────
    def _load_window_icon(self, target=None):
        if target is None:
            return
        for path, fn in [(self._icon_ico, lambda p: target.iconbitmap(p)),
                         (self._icon_png, lambda p: target.iconphoto(True, tk.PhotoImage(file=p)))]:
            if os.path.exists(path):
                try: fn(path); return
                except: pass

    # ── geometry ─────────────────────────────────────────────────────────────
    def _apply_geom(self):
        self.update_idletasks()
        w = self.winfo_reqwidth()
        h = self.winfo_reqheight()
        sw = self.winfo_screenwidth()
        sh = self.winfo_screenheight()

        cx = (sw - w) // 2
        cy = (sh - h) // 2
        try:
            x = int(self.cfg.get("x", cx))
            y = int(self.cfg.get("y", cy))
        except (TypeError, ValueError):
            x, y = cx, cy

        # Keep a saved position visible if the monitor layout changed.
        x = max(0, min(x, max(0, sw - w)))
        y = max(0, min(y, max(0, sh - h)))

        g = f"{w}x{h}+{x}+{y}"
        self.geometry(g)
        try:
            import ctypes
            import win32con
            import win32gui
            w_id = self.winfo_id()
            user32 = ctypes.windll.user32
            # Tk may return a child HWND; use the root native window.
            user32.GetAncestor.argtypes = [ctypes.c_void_p, ctypes.c_uint]
            user32.GetAncestor.restype = ctypes.c_void_p
            hwnd = int(user32.GetAncestor(w_id, 2) or w_id)

            # pywin32 handles the native HWND style reliably on 64-bit
            # Windows.  WS_EX_TOOLWINDOW removes the taskbar button.
            ex = win32gui.GetWindowLong(hwnd, win32con.GWL_EXSTYLE)
            ex = (ex | win32con.WS_EX_TOOLWINDOW | win32con.WS_EX_LAYERED) & ~win32con.WS_EX_APPWINDOW
            win32gui.SetWindowLong(hwnd, win32con.GWL_EXSTYLE, ex)
            win32gui.SetWindowPos(hwnd, win32con.HWND_TOPMOST, x, y, w, h,
                                  win32con.SWP_NOACTIVATE | win32con.SWP_FRAMECHANGED | win32con.SWP_SHOWWINDOW)

            # 1. Strip WS_CAPTION and WS_THICKFRAME
            user32.GetWindowLongPtrW.argtypes = [ctypes.c_void_p, ctypes.c_int]
            user32.GetWindowLongPtrW.restype = ctypes.c_void_p
            user32.SetWindowLongPtrW.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_void_p]
            user32.SetWindowLongPtrW.restype = ctypes.c_void_p
            style = int(user32.GetWindowLongPtrW(hwnd, -16) or 0) # GWL_STYLE
            style = (style & ~0x00C00000 & ~0x00040000) | 0x80000000 # WS_POPUP
            user32.SetWindowLongPtrW(hwnd, -16, style)

            # 2. Add WS_EX_LAYERED (0x80000) | WS_EX_TOPMOST (0x8) | WS_EX_TOOLWINDOW (0x80)
            exstyle = int(user32.GetWindowLongPtrW(hwnd, -20) or 0) # GWL_EXSTYLE
            # Keep this as a tool window: it should stay above other windows
            # without creating a separate button/icon on the Windows taskbar.
            exstyle = (exstyle | 0x80000 | 0x8 | 0x80) & ~0x00040000
            user32.SetWindowLongPtrW(hwnd, -20, exstyle)

            # 3. SetLayeredWindowAttributes (opaque 255)
            user32.SetLayeredWindowAttributes(hwnd, 0, 255, 0x2) # LWA_ALPHA = 0x2

            # 4. Apply the style without hiding the widget.  The widget must
            # remain visible; WS_EX_TOOLWINDOW is what suppresses its taskbar
            # button while keeping the on-screen readout intact.
            user32.SetWindowPos(hwnd, -1, x, y, w, h, 0x0047) # FRAMECHANGED | SHOWWINDOW
        except Exception:
            pass
        self.after(120, lambda: self.geometry(g))

    # ── config persistence ───────────────────────────────────────────────────
    def _load_cfg(self):
        d = {"x": 100, "y": 40, "font_size": 11, "opacity": 0.92}
        try:
            if os.path.exists(self._cfg_path):
                with open(self._cfg_path) as f:
                    d.update(json.load(f))
        except: pass
        return d

    def _save_cfg(self):
        try:
            import ctypes, ctypes.wintypes
            w_id = self.winfo_id()
            user32 = ctypes.windll.user32
            hwnd = user32.GetParent(w_id)
            if not hwnd: hwnd = w_id
            rect = ctypes.wintypes.RECT()
            user32.GetWindowRect(hwnd, ctypes.byref(rect))
            self.cfg.update({"x": rect.left, "y": rect.top})
            with open(self._cfg_path, "w") as f:
                json.dump(self.cfg, f, indent=2)
        except Exception:
            try:
                self.cfg.update({"x": self.winfo_x(), "y": self.winfo_y()})
                with open(self._cfg_path, "w") as f:
                    json.dump(self.cfg, f, indent=2)
            except Exception:
                pass

    # ── UI construction ──────────────────────────────────────────────────────
    def _build_ui(self):
        fs   = self.cfg.get("font_size", 12)
        mono = ("Consolas", fs, "bold")

        # Outer frame — dark pill strip with 2px bright cyan neon border
        self.strip = tk.Frame(
            self, bg=BG, bd=0, highlightthickness=0
        )
        self.strip.pack(side="left", fill="both", expand=True, padx=0, pady=0)

        def sep():
            tk.Label(self.strip, text="│", font=("Segoe UI", fs),
                     fg="#484f58", bg=BG, padx=0, bd=0, highlightthickness=0).pack(side="left", padx=3)

        # ── ▼ download
        tk.Label(self.strip, text="▼", font=("Segoe UI", 10),
                 fg=NET_CLR, bg=BG, padx=0, bd=0, highlightthickness=0).pack(side="left", padx=(4, 2))
        self.lbl_dl = tk.Label(
            self.strip, textvariable=self.sv_dl,
            font=mono, fg=NET_CLR, bg=BG, padx=0, bd=0, highlightthickness=0
        )
        self.lbl_dl.pack(side="left", padx=2)

        sep()

        # ── cpu temp
        self.lbl_cpu = tk.Label(
            self.strip, textvariable=self.sv_cpu,
            font=mono, fg=temp_color(40), bg=BG, padx=0, bd=0, highlightthickness=0
        )
        self.lbl_cpu.pack(side="left", padx=2)

        # ── battery separator
        self.sep_bat = tk.Label(
            self.strip, text="│", font=("Segoe UI", fs),
            fg="#484f58", bg=BG, padx=0, bd=0, highlightthickness=0
        )

        # ── battery
        self.lbl_bat = tk.Label(
            self.strip, textvariable=self.sv_bat,
            font=mono, fg=CHG_CLR, bg=BG, anchor="w",
            padx=0, bd=0, highlightthickness=0
        )
        self.sep_bat.pack(side="left", padx=3)
        self.lbl_bat.pack(side="left", padx=(2, 4))


    # ── event bindings ───────────────────────────────────────────────────────
    def _bind_events(self):
        def _bind_all(widget):
            widget.bind("<Button-1>",        self._drag_start)
            widget.bind("<B1-Motion>",       self._drag_move)
            widget.bind("<ButtonRelease-1>", lambda e: self._save_cfg())
            widget.bind("<Double-Button-1>", self._open_settings)
            widget.bind("<Button-3>",        self._show_context_menu)
            for child in widget.winfo_children():
                _bind_all(child)
        _bind_all(self)

    def _show_context_menu(self, e):
        menu = tk.Menu(self, tearoff=0, bg="#161b22", fg="white",
                       activebackground="#30363d", activeforeground="white",
                       font=("Segoe UI", 9), bd=0)
        menu.add_command(label="⚙  Settings",          command=self._open_settings)
        menu.add_separator()
        menu.add_command(label="✕  Shutdown App",       command=self._exit_app)
        try:
            menu.tk_popup(e.x_root, e.y_root)
        finally:
            menu.grab_release()

    def _drag_start(self, e):
        self._drag_start_x = e.x_root
        self._drag_start_y = e.y_root
        self._win_start_x = self.winfo_x()
        self._win_start_y = self.winfo_y()

    def _drag_move(self, e):
        if not hasattr(self, "_drag_start_x"):
            self._drag_start(e)
            return
        nx = self._win_start_x + (e.x_root - self._drag_start_x)
        ny = self._win_start_y + (e.y_root - self._drag_start_y)
        self.geometry(f"+{nx}+{ny}")
        try:
            import ctypes
            w_id = self.winfo_id()
            user32 = ctypes.windll.user32
            user32.GetAncestor.argtypes = [ctypes.c_void_p, ctypes.c_uint]
            user32.GetAncestor.restype = ctypes.c_void_p
            hwnd = int(user32.GetAncestor(w_id, 2) or w_id)
            # HWND_TOPMOST (-1), SWP_NOSIZE (0x01) | SWP_NOACTIVATE (0x10)
            user32.SetWindowPos(hwnd, -1, nx, ny, 0, 0, 0x0011)
        except Exception:
            pass

    # ── hotkey ───────────────────────────────────────────────────────────────
    def _setup_hotkey(self):
        if KEYBOARD_AVAILABLE:
            try: keyboard.add_hotkey("ctrl+alt+w", self._toggle)
            except: pass

    def _toggle(self):
        def _do():
            if self._visible:
                self._hide_widget()
            else:
                self._show_widget()
        self.after(0, _do)

    # ── settings window ──────────────────────────────────────────────────────
    def _open_settings(self, _=None):
        sw = tk.Toplevel(self)
        sw.title("Settings")
        sw.geometry("320x380")
        sw.attributes("-topmost", True)
        sw.config(bg="#161b22")
        sw.resizable(False, False)
        self._load_window_icon(sw)

        tk.Label(sw, text="⚙  Settings", font=("Segoe UI", 13, "bold"),
                 fg="white", bg="#161b22").pack(pady=(20, 14))

        def slider(label, lo, hi, res, val, cmd):
            f = tk.Frame(sw, bg="#161b22")
            f.pack(fill="x", padx=28, pady=5)
            tk.Label(f, text=label, font=("Segoe UI", 9),
                     fg=DIM, bg="#161b22").pack(anchor="w")
            s = tk.Scale(f, from_=lo, to=hi, resolution=res,
                         orient="horizontal", bg="#161b22", fg=NET_CLR,
                         troughcolor=BORDER, activebackground=NET_CLR,
                         highlightthickness=0, bd=0, command=cmd)
            s.set(val)
            s.pack(fill="x")

        slider("Font Size", 8, 20, 1,
               self.cfg.get("font_size", 11), self._upd_font)
        slider("Opacity", 0.2, 1.0, 0.05,
               self.cfg.get("opacity", 0.92), self._upd_opacity)

        hk = ("✅  Ctrl+Alt+W — Toggle Visibility"
               if KEYBOARD_AVAILABLE
               else "⚠  Install 'keyboard' pkg to enable hotkey")
        tk.Label(sw, text=hk, font=("Segoe UI", 9),
                 fg=DIM, bg="#161b22").pack(pady=(8, 0))

        for txt, col, cmd in [
            ("✕  Shutdown App", CLOSE_CLR, self._exit_app),
            ("Close",           "white",   sw.destroy),
        ]:
            tk.Button(sw, text=txt, font=("Segoe UI", 10, "bold"),
                      bg="#21262d", fg=col, activebackground=BORDER,
                      relief="flat", pady=8, cursor="hand2",
                      command=cmd).pack(fill="x", padx=28, pady=5)

    def _upd_font(self, val):
        fs = int(val)
        self.cfg["font_size"] = fs
        mono = ("Consolas", fs, "normal")
        for lbl in (self.lbl_dl, self.lbl_bat, self.lbl_cpu):
            lbl.config(font=mono)
        self._save_cfg()

    def _upd_opacity(self, val):
        o = float(val)
        self.cfg["opacity"] = o
        self.attributes("-alpha", o)
        self._save_cfg()

    # ── data helpers ─────────────────────────────────────────────────────────
    @staticmethod
    def _fmt_speed(bytes_sec: int) -> str:
        mbps = (bytes_sec * 8) / (1024 * 1024)
        return f"{mbps:.1f}Mb"

    def _bat_details(self):
        try:
            sbs = SYSTEM_BATTERY_STATE()
            if windll.powrprof.CallNtPowerInformation(5, None, 0, byref(sbs), sizeof(sbs)) == 0:
                return bool(sbs.AcOnLine), sbs.Rate
        except: pass
        return None, None

    @staticmethod
    def _extract_temperature(node, is_temp_section=False) -> float | None:
        text = str(node.get("Text", ""))
        value = str(node.get("Value", ""))
        is_temp = is_temp_section or ("temp" in text.lower())
        if is_temp and value:
            try:
                temperature = float(value.split()[0].replace(',', '.'))
                if 10.0 <= temperature <= 120.0:
                    return round(temperature, 1)
            except (TypeError, ValueError):
                pass
        for child in node.get("Children", []):
            temperature = WifiWidget._extract_temperature(child, is_temp)
            if temperature is not None:
                return temperature
        return None

    def _read_http_temperature(self, port: int) -> float | None:
        try:
            import urllib.request
            request = urllib.request.Request(
                f"http://localhost:{port}/data.json",
                headers={"User-Agent": "Mozilla/5.0"},
            )
            with urllib.request.urlopen(request, timeout=0.2) as response:
                return self._extract_temperature(json.loads(response.read().decode("utf-8")))
        except Exception:
            return None

    def _read_sensor_wmi_temperature(self, namespace: str) -> float | None:
        if not WMI_AVAILABLE:
            return None
        try:
            connection = self._wmi_connections.get(namespace)
            if connection is None:
                connection = _wmi_module.WMI(namespace=namespace)
                self._wmi_connections[namespace] = connection
            for sensor in connection.Sensor(SensorType="Temperature"):
                name = str(getattr(sensor, "Name", "")).lower()
                parent = str(getattr(sensor, "Parent", "")).lower()
                if "cpu" in name or "cpu" in parent:
                    return round(float(sensor.Value), 1)
        except Exception:
            self._wmi_connections.pop(namespace, None)
        return None

    @staticmethod
    def _read_acpi_temperature() -> float | None:
        if not (WMI_AVAILABLE and _wmi_conn):
            return None
        try:
            rows = _wmi_conn.Win32_PerfRawData_Counters_ThermalZoneInformation()
            if rows:
                return round(rows[0].HighPrecisionTemperature / 10.0 - 273.15, 1)
        except Exception:
            pass
        return None

    @staticmethod
    def _read_powershell_sensor_temperature(namespace: str) -> float | None:
        try:
            cmd = (
                f'powershell -Command "Get-CimInstance -Namespace {namespace} '
                '-ClassName Sensor -ErrorAction SilentlyContinue '
                '| Where-Object {$_.SensorType -eq \'Temperature\' -and ($_.Name -like \'*CPU*\' -or $_.Parent -like \'*CPU*\')} '
                '| Select-Object -ExpandProperty Value -First 1"'
            )
            output = subprocess.check_output(
                cmd, shell=True, stderr=subprocess.DEVNULL,
                creationflags=subprocess.CREATE_NO_WINDOW,
            ).decode().strip()
            return round(float(output.split()[0]), 1) if output else None
        except Exception:
            return None

    @staticmethod
    def _read_powershell_acpi_temperature() -> float | None:
        try:
            cmd = (
                'powershell -Command "Get-CimInstance -Query '
                "'SELECT * FROM Win32_PerfRawData_Counters_ThermalZoneInformation' "
                '| Select-Object -ExpandProperty HighPrecisionTemperature -First 1"'
            )
            output = subprocess.check_output(
                cmd, shell=True, stderr=subprocess.DEVNULL,
                creationflags=subprocess.CREATE_NO_WINDOW,
            ).decode().strip()
            return round(float(output.split()[0]) / 10.0 - 273.15, 1) if output else None
        except Exception:
            return None

    def _find_cpu_temp_reader(self):
        readers = (
            ("LibreHardwareMonitor HTTP", lambda: self._read_http_temperature(8085)),
            ("OpenHardwareMonitor HTTP", lambda: self._read_http_temperature(8080)),
            ("LibreHardwareMonitor WMI", lambda: self._read_sensor_wmi_temperature("root\\LibreHardwareMonitor")),
            ("OpenHardwareMonitor WMI", lambda: self._read_sensor_wmi_temperature("root\\OpenHardwareMonitor")),
            ("Windows ACPI WMI", self._read_acpi_temperature),
            ("LibreHardwareMonitor PowerShell", lambda: self._read_powershell_sensor_temperature("root/LibreHardwareMonitor")),
            ("OpenHardwareMonitor PowerShell", lambda: self._read_powershell_sensor_temperature("root/OpenHardwareMonitor")),
            ("Windows ACPI PowerShell", self._read_powershell_acpi_temperature),
        )
        for name, reader in readers:
            temperature = reader()
            if temperature is not None:
                self._cpu_temp_reader = reader
                self._cpu_temp_reader_name = name
                self._cpu_temp_failures = 0
                return temperature
        return None

    def _cpu_temp(self) -> float | None:
        if self._cpu_temp_reader is not None:
            temperature = self._cpu_temp_reader()
            if temperature is not None:
                self._cpu_temp_failures = 0
                return temperature
            self._cpu_temp_failures += 1
            if self._cpu_temp_failures < CPU_TEMP_FAILURES_BEFORE_REDISCOVER:
                return None
            self._cpu_temp_reader = None
            self._cpu_temp_reader_name = None

        now = time.monotonic()
        if now < self._cpu_temp_next_discovery:
            return None
        self._cpu_temp_next_discovery = now + CPU_TEMP_DISCOVERY_RETRY_SECONDS
        return self._find_cpu_temp_reader()


    # ── UI update (main thread) ───────────────────────────────────────────────
    def _apply_ui(self, dl: int, cpu: float | None, plugged: bool | None, bat_rate: int | None):
        try:
            download_text = self._fmt_speed(dl)
            if self.sv_dl.get() != download_text:
                self.sv_dl.set(download_text)
            if cpu is not None:
                cpu_text = f"{cpu:.0f}°C"
                if self.sv_cpu.get() != cpu_text:
                    self.sv_cpu.set(cpu_text)
                self.lbl_cpu.config(fg=temp_color(cpu))
            else:
                if self.sv_cpu.get() != "--°C":
                    self.sv_cpu.set("--°C")

            show_battery = plugged is True and bat_rate is not None and abs(bat_rate) > 0
            if show_battery:
                v = abs(bat_rate)
                w_str = f"{v/1000:.0f}W" if v >= 1000 else f"{v}mW"
                if self.sv_bat.get() != w_str:
                    self.sv_bat.set(w_str)
                if not self.sep_bat.winfo_ismapped():
                    self.sep_bat.pack(side="left", padx=3)
                    self.lbl_bat.pack(side="left", padx=(2, 4))
            else:
                if self.sv_bat.get() != "":
                    self.sv_bat.set("")
                self.sep_bat.pack_forget()
                self.lbl_bat.pack_forget()
            
            # Auto resize window width to fit contents tightly
            self.update_idletasks()
            rw = self.winfo_reqwidth()
            rh = self.winfo_reqheight()
            if rw != self.winfo_width():
                self.geometry(f"{rw}x{rh}+{self.winfo_x()}+{self.winfo_y()}")
        except: pass

    # ── background monitor loop ───────────────────────────────────────────────
    def _monitor(self):
        last_io = psutil.net_io_counters()
        last_time = time.time()
        tick    = 0
        cpu     = None

        while self.running:
            try:
                if not self.monitor_enabled:
                    time.sleep(0.25)
                    continue
                time.sleep(2)
                tick += 1

                now = time.time()
                elapsed = now - last_time
                if elapsed <= 0:
                    elapsed = 2.0
                last_time = now

                # Network — bytes/sec averaged over 2 s
                cur = psutil.net_io_counters()
                dl  = int((cur.bytes_recv - last_io.bytes_recv) / elapsed)
                last_io = cur

                # CPU temp — refresh every 6 s (every 3 ticks of 2s)
                if tick % 3 == 1 or cpu is None:
                    cpu = self._cpu_temp()

                # Battery
                plugged = None
                bat_rate = None
                try:
                    plugged, bat_rate = self._bat_details()
                    if plugged is None:
                        bat = psutil.sensors_battery()
                        if bat is not None:
                            plugged = bat.power_plugged
                except:
                    pass

                self.after(0, self._apply_ui, dl, cpu, plugged, bat_rate)
            except: pass

    def _start_monitor(self):
        threading.Thread(target=self._monitor, daemon=True).start()

    # ── keep on top ──────────────────────────────────────────────────────────
    def _on_focus_lost(self, _event=None):
        # Taskbar/Desktop Peek can finish its z-order change after FocusOut.
        # Restore once immediately and once after the transition settles.
        self.after(100, self._keep_on_top)
        self.after(500, self._keep_on_top)

    def _keep_on_top(self):
        if self.running:
            if self._visible:
                try:
                    import ctypes
                    w_id = self.winfo_id()
                    hwnd = ctypes.windll.user32.GetParent(w_id)
                    if not hwnd:
                        hwnd = w_id
                    # HWND_TOPMOST (-1), SWP_SHOWWINDOW (0x40) | SWP_NOMOVE (0x02) | SWP_NOSIZE (0x01)
                    ctypes.windll.user32.SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x0043)
                    ctypes.windll.user32.ShowWindow(hwnd, 5) # SW_SHOW
                except Exception:
                    pass
                self.lift()
                self.attributes("-topmost", True)

    # ── exit ─────────────────────────────────────────────────────────────────
    def _exit_app(self):
        self._save_cfg()
        self.running = False
        if KEYBOARD_AVAILABLE:
            try: keyboard.remove_hotkey("ctrl+alt+w")
            except: pass
        if self._tray is not None:
            try: self._tray.stop()
            except Exception: pass
        try:
            self.quit()
            self.destroy()
        except Exception:
            pass
        sys.exit()


if __name__ == "__main__":
    if acquire_single_instance():
        WifiWidget().mainloop()
