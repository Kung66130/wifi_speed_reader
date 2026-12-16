#![windows_subsystem = "windows"]

mod config;
mod metrics;
mod settings_wnd;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    COLORREF, ERROR_ALREADY_EXISTS, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT,
    WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetTextExtentPoint32W, InvalidateRect,
    SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET,
    DEFAULT_PITCH, DT_LEFT, DT_SINGLELINE, DT_VCENTER, FF_DONTCARE, FW_BOLD, FW_NORMAL, HFONT,
    OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_ALT, MOD_CONTROL,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, GetSystemMetrics, GetWindowLongPtrW,
    GetWindowRect, LoadIconW, LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    TrackPopupMenu, TranslateMessage, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA,
    HWND_TOPMOST, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE, LR_LOADFROMFILE, LWA_ALPHA,
    MF_SEPARATOR, MF_STRING, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE, SW_SHOW, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON,
    WM_APP, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_HOTKEY, WM_KILLFOCUS, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

use config::{
    temp_color, WidgetConfig, COLOR_BG, COLOR_CHG, COLOR_NET, COLOR_SEP,
};
use metrics::{format_speed, read_battery_state, CpuTempReader, MetricsSnapshot, NetworkMonitor};
use settings_wnd::{open_settings_window, WM_APP_REQUEST_EXIT, WM_APP_SETTINGS_CHANGED};

const WM_APP_METRICS: u32 = WM_APP + 1;
const WM_APP_TRAY: u32 = WM_APP + 10;

const HOTKEY_TOGGLE_ID: i32 = 1;
const TIMER_TOPMOST_ID: usize = 100;
const TRAY_ICON_ID: u32 = 1;

const CMD_SHOW: usize = 1001;
const CMD_HIDE: usize = 1002;
const CMD_SETTINGS: usize = 1003;
const CMD_EXIT: usize = 1004;

const MUTEX_NAME: &str = "Local\\WifiSpeedReaderRustWidget";
const CLASS_NAME: &str = "WifiMonitorRsHudClass";
const WINDOW_TITLE: &str = "Wifi Speed Monitor (Rust)";

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct HudState {
    cfg: WidgetConfig,
    visible: bool,
    monitor_enabled: Arc<AtomicBool>,
    running: Arc<AtomicBool>,

    dl_text: String,
    cpu_text: String,
    cpu_color: u32,
    bat_text: Option<String>,

    font_mono: HFONT,
    font_sep: HFONT,
    font_arrow: HFONT,

    dragging: bool,
    drag_start_cursor: POINT,
    drag_start_win: POINT,

    tray_added: bool,
}

impl HudState {
    fn new(cfg: WidgetConfig, monitor_enabled: Arc<AtomicBool>, running: Arc<AtomicBool>) -> Self {
        let mut s = Self {
            cfg,
            visible: true,
            monitor_enabled,
            running,
            dl_text: "...".to_string(),
            cpu_text: "..°C".to_string(),
            cpu_color: COLOR_CHG,
            bat_text: None,
            font_mono: HFONT::default(),
            font_sep: HFONT::default(),
            font_arrow: HFONT::default(),
            dragging: false,
            drag_start_cursor: POINT::default(),
            drag_start_win: POINT::default(),
            tray_added: false,
        };
        unsafe { s.rebuild_fonts() };
        s
    }

    unsafe fn rebuild_fonts(&mut self) {
        if !self.font_mono.is_invalid() {
            let _ = DeleteObject(self.font_mono);
        }
        if !self.font_sep.is_invalid() {
            let _ = DeleteObject(self.font_sep);
        }
        if !self.font_arrow.is_invalid() {
            let _ = DeleteObject(self.font_arrow);
        }

        // Match Tkinter pt -> Win32 pixel height (~pt * 1.33)
        let h_mono = -((self.cfg.font_size as f32 * 1.35).round() as i32);
        let h_arrow = -((10.0f32 * 1.35).round() as i32);

        self.font_mono = CreateFontW(
            h_mono,
            0,
            0,
            0,
            FW_BOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(to_wide("Consolas").as_ptr()),
        );

        self.font_sep = CreateFontW(
            h_mono,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(to_wide("Segoe UI").as_ptr()),
        );

        self.font_arrow = CreateFontW(
            h_arrow,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET.0 as u32,
            OUT_DEFAULT_PRECIS.0 as u32,
            CLIP_DEFAULT_PRECIS.0 as u32,
            CLEARTYPE_QUALITY.0 as u32,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(to_wide("Segoe UI").as_ptr()),
        );
    }

    unsafe fn measure_and_resize(&self, hwnd: HWND) {
        let hdc = windows::Win32::Graphics::Gdi::GetDC(hwnd);
        if hdc.is_invalid() {
            return;
        }

        let w_arrow = measure_text(hdc, self.font_arrow, "▼").0;
        let (w_dl, h_mono) = measure_text(hdc, self.font_mono, &self.dl_text);
        let w_sep = measure_text(hdc, self.font_sep, "│").0;
        let w_cpu = measure_text(hdc, self.font_mono, &self.cpu_text).0;

        let mut total_w = 8 + w_arrow + 4 + w_dl + 8 + w_sep + 8 + w_cpu + 8;
        if let Some(ref bat) = self.bat_text {
            let w_bat = measure_text(hdc, self.font_mono, bat).0;
            total_w += w_sep + 8 + w_bat + 4;
        }
        let total_h = (h_mono + 8).max(26);

        let _ = windows::Win32::Graphics::Gdi::ReleaseDC(hwnd, hdc);

        let mut rect = RECT::default();
        let _ = GetWindowRect(hwnd, &mut rect);
        if (rect.right - rect.left) != total_w || (rect.bottom - rect.top) != total_h {
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                total_w,
                total_h,
                SWP_NOMOVE | SWP_NOACTIVATE,
            );
        }
    }

    unsafe fn paint(&self, hwnd: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(hwnd, &mut ps);

        let mut rc = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut rc);
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;

        // Double-buffered GDI paint to prevent flicker
        let mem_dc = CreateCompatibleDC(hdc);
        let mem_bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem_dc, mem_bmp);

        let bg_brush = CreateSolidBrush(COLORREF(COLOR_BG));
        FillRect(mem_dc, &rc, bg_brush);
        let _ = DeleteObject(bg_brush);

        SetBkMode(mem_dc, TRANSPARENT);

        let mut x = 8;
        x = draw_segment(mem_dc, self.font_arrow, COLOR_NET, "▼", x, h) + 4;
        x = draw_segment(mem_dc, self.font_mono, COLOR_NET, &self.dl_text, x, h) + 8;
        x = draw_segment(mem_dc, self.font_sep, COLOR_SEP, "│", x, h) + 8;
        x = draw_segment(mem_dc, self.font_mono, self.cpu_color, &self.cpu_text, x, h) + 8;

        if let Some(ref bat) = self.bat_text {
            x = draw_segment(mem_dc, self.font_sep, COLOR_SEP, "│", x, h) + 8;
            let _ = draw_segment(mem_dc, self.font_mono, COLOR_CHG, bat, x, h);
        }

        let _ = BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);

        SelectObject(mem_dc, old_bmp);
        let _ = DeleteObject(mem_bmp);
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe fn measure_text(hdc: windows::Win32::Graphics::Gdi::HDC, font: HFONT, text: &str) -> (i32, i32) {
    let old = SelectObject(hdc, font);
    let wide: Vec<u16> = text.encode_utf16().collect();
    let mut sz = windows::Win32::Foundation::SIZE::default();
    let _ = GetTextExtentPoint32W(hdc, &wide, &mut sz);
    SelectObject(hdc, old);
    (sz.cx, sz.cy)
}

unsafe fn draw_segment(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    font: HFONT,
    color: u32,
    text: &str,
    x: i32,
    height: i32,
) -> i32 {
    let old = SelectObject(hdc, font);
    SetTextColor(hdc, COLORREF(color));
    let (w, _) = measure_text(hdc, font, text);
    let mut rc = RECT {
        left: x,
        top: 0,
        right: x + w + 2,
        bottom: height,
    };
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let _ = DrawTextW(
        hdc,
        &mut wide,
        &mut rc,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    SelectObject(hdc, old);
    x + w
}

unsafe fn add_tray_icon(hwnd: HWND) -> bool {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_APP_TRAY;

    // Try loading icon.ico from exe dir, then parent dir, fallback to default app icon
    let mut hicon = windows::Win32::UI::WindowsAndMessaging::HICON::default();
    if let Ok(exe) = std::env::current_exe() {
        for candidate in [
            exe.parent().map(|d| d.join("icon.ico")),
            exe.parent().and_then(|d| d.parent()).map(|d| d.join("icon.ico")),
        ]
        .into_iter()
        .flatten()
        {
            if candidate.exists() {
                let path_w = to_wide(&candidate.to_string_lossy());
                if let Ok(handle) = LoadImageW(
                    None,
                    PCWSTR(path_w.as_ptr()),
                    IMAGE_ICON,
                    0,
                    0,
                    LR_LOADFROMFILE | LR_DEFAULTSIZE,
                ) {
                    hicon = windows::Win32::UI::WindowsAndMessaging::HICON(handle.0);
                    break;
                }
            }
        }
    }
    if hicon.is_invalid() {
        hicon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
    }
    nid.hIcon = hicon;

    let tip = to_wide("Wifi Speed Monitor (Rust)");
    let len = tip.len().min(nid.szTip.len());
    nid.szTip[..len].copy_from_slice(&tip[..len]);

    Shell_NotifyIconW(NIM_ADD, &nid).as_bool()
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = TRAY_ICON_ID;
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe fn show_popup_menu(hwnd: HWND, include_show_hide: bool) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    if include_show_hide {
        let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, PCWSTR(to_wide("Show").as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_HIDE, PCWSTR(to_wide("Hide").as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        CMD_SETTINGS,
        PCWSTR(to_wide("Settings").as_ptr()),
    );
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(
        menu,
        MF_STRING,
        CMD_EXIT,
        PCWSTR(to_wide("Shutdown App").as_ptr()),
    );

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(menu);
}

unsafe fn apply_opacity(hwnd: HWND, opacity: f32) {
    let alpha = (opacity.clamp(0.2, 1.0) * 255.0).round() as u8;
    let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
}

unsafe fn show_hud(hwnd: HWND, state: &mut HudState) {
    state.visible = true;
    state.monitor_enabled.store(true, Ordering::Relaxed);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
    );
}

unsafe fn hide_hud(hwnd: HWND, state: &mut HudState) {
    state.visible = false;
    state.monitor_enabled.store(false, Ordering::Relaxed);
    let _ = ShowWindow(hwnd, SW_HIDE);
}

unsafe fn save_window_pos(hwnd: HWND, state: &mut HudState) {
    let mut rc = RECT::default();
    if GetWindowRect(hwnd, &mut rc).is_ok() {
        state.cfg.x = rc.left;
        state.cfg.y = rc.top;
        state.cfg.save();
    }
}

unsafe extern "system" fn hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            let state_ptr = cs.lpCreateParams as *mut HudState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            let state = &mut *state_ptr;
            apply_opacity(hwnd, state.cfg.opacity);
            state.measure_and_resize(hwnd);
            state.tray_added = add_tray_icon(hwnd);

            // Ctrl+Alt+W global hotkey
            let _ = RegisterHotKey(hwnd, HOTKEY_TOGGLE_ID, MOD_CONTROL | MOD_ALT, 'W' as u32);
            LRESULT(0)
        }
        WM_PAINT => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                (*state_ptr).paint(hwnd);
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_LBUTTONDOWN => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                state.dragging = true;
                let _ = GetCursorPos(&mut state.drag_start_cursor);
                let mut rc = RECT::default();
                let _ = GetWindowRect(hwnd, &mut rc);
                state.drag_start_win = POINT {
                    x: rc.left,
                    y: rc.top,
                };
                SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                if state.dragging {
                    let mut cur = POINT::default();
                    let _ = GetCursorPos(&mut cur);
                    let nx = state.drag_start_win.x + (cur.x - state.drag_start_cursor.x);
                    let ny = state.drag_start_win.y + (cur.y - state.drag_start_cursor.y);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                if state.dragging {
                    state.dragging = false;
                    let _ = ReleaseCapture();
                    save_window_pos(hwnd, state);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDBLCLK => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                open_settings_window(hwnd, state.cfg.clone());
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_popup_menu(hwnd, false);
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() && (*state_ptr).visible {
                windows::Win32::UI::WindowsAndMessaging::SetTimer(hwnd, TIMER_TOPMOST_ID, 150, None);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_TOPMOST_ID {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TIMER_TOPMOST_ID);
                let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
                if !state_ptr.is_null() && (*state_ptr).visible {
                    let _ = SetWindowPos(
                        hwnd,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            if wparam.0 as i32 == HOTKEY_TOGGLE_ID {
                let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
                if !state_ptr.is_null() {
                    let state = &mut *state_ptr;
                    if state.visible {
                        hide_hud(hwnd, state);
                    } else {
                        show_hud(hwnd, state);
                    }
                }
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let event = lparam.0 as u32;
            match event {
                WM_LBUTTONDBLCLK | WM_LBUTTONUP => {
                    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
                    if !state_ptr.is_null() {
                        let state = &mut *state_ptr;
                        show_hud(hwnd, state);
                    }
                }
                WM_RBUTTONUP => {
                    show_popup_menu(hwnd, true);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            match cmd {
                CMD_SHOW if !state_ptr.is_null() => show_hud(hwnd, &mut *state_ptr),
                CMD_HIDE if !state_ptr.is_null() => hide_hud(hwnd, &mut *state_ptr),
                CMD_SETTINGS if !state_ptr.is_null() => {
                    open_settings_window(hwnd, (*state_ptr).cfg.clone());
                }
                CMD_EXIT => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_APP_METRICS => {
            let snap_ptr = lparam.0 as *mut MetricsSnapshot;
            if !snap_ptr.is_null() {
                let snap = Box::from_raw(snap_ptr);
                let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
                if !state_ptr.is_null() {
                    let state = &mut *state_ptr;
                    state.dl_text = format_speed(snap.download_bytes_per_sec);
                    if let Some(c) = snap.cpu_temp_c {
                        state.cpu_text = format!("{c:.0}°C");
                        state.cpu_color = temp_color(c);
                    } else {
                        state.cpu_text = "--°C".to_string();
                    }

                    let show_bat = snap.ac_online == Some(true)
                        && snap.battery_rate_mw.map(|r| r.abs() > 0).unwrap_or(false);
                    if show_bat {
                        let mw = snap.battery_rate_mw.unwrap_or(0).abs();
                        state.bat_text = Some(if mw >= 1000 {
                            format!("{}W", (mw as f32 / 1000.0).round() as i32)
                        } else {
                            format!("{mw}mW")
                        });
                    } else {
                        state.bat_text = None;
                    }

                    state.measure_and_resize(hwnd);
                    let _ = InvalidateRect(hwnd, None, false);
                }
            }
            LRESULT(0)
        }
        WM_APP_SETTINGS_CHANGED => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                let fs = ((wparam.0 >> 16) & 0xFFFF) as i32;
                let op_pct = (wparam.0 & 0xFFFF) as f32 / 100.0;

                if fs != state.cfg.font_size && (8..=20).contains(&fs) {
                    state.cfg.font_size = fs;
                    state.rebuild_fonts();
                    state.measure_and_resize(hwnd);
                }
                if (op_pct - state.cfg.opacity).abs() > 0.005 {
                    state.cfg.opacity = op_pct.clamp(0.2, 1.0);
                    apply_opacity(hwnd, state.cfg.opacity);
                }
                state.cfg.save();
                let _ = InvalidateRect(hwnd, None, false);
            }
            LRESULT(0)
        }
        WM_APP_REQUEST_EXIT => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut HudState;
            if !state_ptr.is_null() {
                let mut state = Box::from_raw(state_ptr);
                save_window_pos(hwnd, &mut state);
                state.running.store(false, Ordering::Relaxed);
                if state.tray_added {
                    remove_tray_icon(hwnd);
                }
                if !state.font_mono.is_invalid() {
                    let _ = DeleteObject(state.font_mono);
                }
                if !state.font_sep.is_invalid() {
                    let _ = DeleteObject(state.font_sep);
                }
                if !state.font_arrow.is_invalid() {
                    let _ = DeleteObject(state.font_arrow);
                }
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn spawn_monitor_thread(
    hwnd_raw: isize,
    running: Arc<AtomicBool>,
    monitor_enabled: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut net = NetworkMonitor::new();
        let mut temp_reader = CpuTempReader::new();
        let mut tick: u64 = 0;
        let mut last_cpu: Option<f32> = None;

        while running.load(Ordering::Relaxed) {
            if !monitor_enabled.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(250));
                continue;
            }
            std::thread::sleep(Duration::from_secs(2));
            if !running.load(Ordering::Relaxed) {
                break;
            }

            tick += 1;
            let dl = net.sample_bytes_per_sec();
            if tick % 3 == 1 || last_cpu.is_none() {
                last_cpu = temp_reader.read();
            }
            let (ac_online, battery_rate_mw) = read_battery_state();

            let snap = Box::new(MetricsSnapshot {
                download_bytes_per_sec: dl,
                cpu_temp_c: last_cpu,
                ac_online,
                battery_rate_mw,
            });
            unsafe {
                let hwnd = HWND(hwnd_raw as *mut _);
                if PostMessageW(hwnd, WM_APP_METRICS, WPARAM(0), LPARAM(Box::into_raw(snap) as isize)).is_err() {
                    break;
                }
            }
        }
    });
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        // Single-instance check (separate mutex from the Python widget)
        let mutex_name = to_wide(MUTEX_NAME);
        let _mutex = CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let cls = to_wide(CLASS_NAME);
            if let Ok(existing) = FindWindowW(PCWSTR(cls.as_ptr()), PCWSTR::null()) {
                if !existing.is_invalid() {
                    let _ = ShowWindow(existing, SW_SHOW);
                    let _ = SetWindowPos(
                        existing,
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                    );
                }
            }
            return;
        }

        let mut cfg = WidgetConfig::load();
        let sw = GetSystemMetrics(SM_CXSCREEN).max(800);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(600);
        cfg.x = cfg.x.clamp(0, sw - 120);
        cfg.y = cfg.y.clamp(0, sh - 36);

        let running = Arc::new(AtomicBool::new(true));
        let monitor_enabled = Arc::new(AtomicBool::new(true));
        let state = Box::new(HudState::new(
            cfg.clone(),
            Arc::clone(&monitor_enabled),
            Arc::clone(&running),
        ));

        let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let class_name = to_wide(CLASS_NAME);
        let title = to_wide(WINDOW_TITLE);

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(hud_wnd_proc),
            hInstance: hinstance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hbrBackground: CreateSolidBrush(COLORREF(COLOR_BG)),
            ..Default::default()
        };
        RegisterClassW(&wc);

        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_VISIBLE,
            cfg.x,
            cfg.y,
            240,
            32,
            None,
            None,
            hinstance,
            Some(Box::into_raw(state).cast()),
        )
        .unwrap_or_default();

        if hwnd.is_invalid() {
            return;
        }

        spawn_monitor_thread(hwnd.0 as isize, running, monitor_enabled);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
