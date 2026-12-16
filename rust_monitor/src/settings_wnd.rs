use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, CreateSolidBrush, DeleteObject, HBRUSH, HDC, HFONT,
    TRANSPARENT, CLEARTYPE_QUALITY, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_BOLD,
    FW_NORMAL, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, SetBkMode, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, INITCOMMONCONTROLSEX, ICC_BAR_CLASSES, TBM_SETPOS,
    TBM_SETRANGEMIN, TBM_SETRANGEMAX, TBS_AUTOTICKS, TBS_HORZ, TRACKBAR_CLASSW,
};

const TBM_GETPOS: u32 = 0x0400; // WM_USER
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetDlgItem, GetWindowLongPtrW, IsWindow,
    PostMessageW, RegisterClassW, SetForegroundWindow, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST,
    SW_SHOW, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_CREATE, WM_CTLCOLORBTN, WM_CTLCOLORSTATIC, WM_DESTROY, WM_HSCROLL, WM_SETFONT,
    WNDCLASSW, WS_CAPTION, WS_CHILD, WS_OVERLAPPED, WS_SYSMENU, WS_VISIBLE,
};

use crate::config::{COLOR_DIM, COLOR_SETTINGS_BG, COLOR_WHITE, WidgetConfig};

pub const WM_APP_SETTINGS_CHANGED: u32 = WM_APP + 2;
pub const WM_APP_REQUEST_EXIT: u32 = WM_APP + 3;

const ID_SLIDER_FONT: i32 = 201;
const ID_SLIDER_OPACITY: i32 = 202;
const ID_LBL_FONT_VAL: i32 = 203;
const ID_LBL_OPACITY_VAL: i32 = 204;
const ID_BTN_SHUTDOWN: i32 = 205;
const ID_BTN_CLOSE: i32 = 206;

struct SettingsState {
    parent_hwnd: HWND,
    cfg: WidgetConfig,
    bg_brush: HBRUSH,
    btn_brush: HBRUSH,
    font_title: HFONT,
    font_normal: HFONT,
    font_bold: HFONT,
}

thread_local! {
    static SETTINGS_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn open_settings_window(parent_hwnd: HWND, cfg: WidgetConfig) {
    SETTINGS_HWND.with(|slot| {
        if let Some(hwnd) = *slot.borrow() {
            unsafe {
                if IsWindow(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                    let _ = SetForegroundWindow(hwnd);
                    return;
                }
            }
        }

        unsafe {
            let icc = INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_BAR_CLASSES,
            };
            let _ = InitCommonControlsEx(&icc);

            let hinstance: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
            let class_name = to_wide("WifiMonitorRsSettingsClass");

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(settings_wnd_proc),
                hInstance: hinstance,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                hbrBackground: CreateSolidBrush(COLORREF(COLOR_SETTINGS_BG)),
                ..Default::default()
            };
            RegisterClassW(&wc);

            let state = Box::new(SettingsState {
                parent_hwnd,
                cfg,
                bg_brush: CreateSolidBrush(COLORREF(COLOR_SETTINGS_BG)),
                btn_brush: CreateSolidBrush(COLORREF(0x002D2621)),
                font_title: CreateFontW(
                    20, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32,
                    OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32,
                    CLEARTYPE_QUALITY.0 as u32, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                    PCWSTR(to_wide("Segoe UI").as_ptr()),
                ),
                font_normal: CreateFontW(
                    15, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32,
                    OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32,
                    CLEARTYPE_QUALITY.0 as u32, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                    PCWSTR(to_wide("Segoe UI").as_ptr()),
                ),
                font_bold: CreateFontW(
                    16, 0, 0, 0, FW_BOLD.0 as i32, 0, 0, 0, DEFAULT_CHARSET.0 as u32,
                    OUT_DEFAULT_PRECIS.0 as u32, CLIP_DEFAULT_PRECIS.0 as u32,
                    CLEARTYPE_QUALITY.0 as u32, (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
                    PCWSTR(to_wide("Segoe UI").as_ptr()),
                ),
            });

            let title = to_wide("Settings");
            let hwnd = CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
                200,
                200,
                340,
                360,
                None,
                None,
                hinstance,
                Some(Box::into_raw(state).cast()),
            )
            .unwrap_or_default();

            if !hwnd.is_invalid() {
                let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                *slot.borrow_mut() = Some(hwnd);
            }
        }
    });
}

unsafe extern "system" fn settings_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW);
            let state_ptr = cs.lpCreateParams as *mut SettingsState;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);
            let state = &*state_ptr;

            let static_cls = to_wide("STATIC");
            let btn_cls = to_wide("BUTTON");

            // Title
            let lbl_title = CreateWindowExW(
                Default::default(),
                PCWSTR(static_cls.as_ptr()),
                PCWSTR(to_wide("Settings").as_ptr()),
                WS_CHILD | WS_VISIBLE,
                24, 18, 280, 28,
                hwnd, None, cs.hInstance, None,
            ).unwrap_or_default();
            SendMessage_set_font(lbl_title, state.font_title);

            // Font size label + value
            let lbl_fs = CreateWindowExW(
                Default::default(),
                PCWSTR(static_cls.as_ptr()),
                PCWSTR(to_wide("Font Size").as_ptr()),
                WS_CHILD | WS_VISIBLE,
                24, 62, 160, 20,
                hwnd, None, cs.hInstance, None,
            ).unwrap_or_default();
            SendMessage_set_font(lbl_fs, state.font_normal);

            let lbl_fs_val = CreateWindowExW(
                Default::default(),
                PCWSTR(static_cls.as_ptr()),
                PCWSTR(to_wide(&format!("{} pt", state.cfg.font_size)).as_ptr()),
                WS_CHILD | WS_VISIBLE,
                230, 62, 70, 20,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(ID_LBL_FONT_VAL as isize as *mut _),
                cs.hInstance,
                None,
            ).unwrap_or_default();
            SendMessage_set_font(lbl_fs_val, state.font_normal);

            let slider_fs = CreateWindowExW(
                Default::default(),
                TRACKBAR_CLASSW,
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(TBS_HORZ | TBS_AUTOTICKS),
                20, 86, 284, 32,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(ID_SLIDER_FONT as isize as *mut _),
                cs.hInstance,
                None,
            ).unwrap_or_default();
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(slider_fs, TBM_SETRANGEMIN, WPARAM(0), LPARAM(8));
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(slider_fs, TBM_SETRANGEMAX, WPARAM(0), LPARAM(20));
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(slider_fs, TBM_SETPOS, WPARAM(1), LPARAM(state.cfg.font_size as isize));

            // Opacity label + value
            let lbl_op = CreateWindowExW(
                Default::default(),
                PCWSTR(static_cls.as_ptr()),
                PCWSTR(to_wide("Opacity").as_ptr()),
                WS_CHILD | WS_VISIBLE,
                24, 130, 160, 20,
                hwnd, None, cs.hInstance, None,
            ).unwrap_or_default();
            SendMessage_set_font(lbl_op, state.font_normal);

            let op_pct = (state.cfg.opacity * 100.0).round() as isize;
            let lbl_op_val = CreateWindowExW(
                Default::default(),
                PCWSTR(static_cls.as_ptr()),
                PCWSTR(to_wide(&format!("{op_pct}%")).as_ptr()),
                WS_CHILD | WS_VISIBLE,
                230, 130, 70, 20,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(ID_LBL_OPACITY_VAL as isize as *mut _),
                cs.hInstance,
                None,
            ).unwrap_or_default();
            SendMessage_set_font(lbl_op_val, state.font_normal);

            let slider_op = CreateWindowExW(
                Default::default(),
                TRACKBAR_CLASSW,
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(TBS_HORZ | TBS_AUTOTICKS),
                20, 154, 284, 32,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(ID_SLIDER_OPACITY as isize as *mut _),
                cs.hInstance,
                None,
            ).unwrap_or_default();
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(slider_op, TBM_SETRANGEMIN, WPARAM(0), LPARAM(20));
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(slider_op, TBM_SETRANGEMAX, WPARAM(0), LPARAM(100));
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(slider_op, TBM_SETPOS, WPARAM(1), LPARAM(op_pct));

            // Hotkey info
            let lbl_hk = CreateWindowExW(
                Default::default(),
                PCWSTR(static_cls.as_ptr()),
                PCWSTR(to_wide("Ctrl+Alt+W — Toggle Visibility").as_ptr()),
                WS_CHILD | WS_VISIBLE,
                24, 198, 280, 20,
                hwnd, None, cs.hInstance, None,
            ).unwrap_or_default();
            SendMessage_set_font(lbl_hk, state.font_normal);

            // Buttons
            let btn_exit = CreateWindowExW(
                Default::default(),
                PCWSTR(btn_cls.as_ptr()),
                PCWSTR(to_wide("Shutdown App").as_ptr()),
                WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
                24, 232, 276, 34,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(ID_BTN_SHUTDOWN as isize as *mut _),
                cs.hInstance,
                None,
            ).unwrap_or_default();
            SendMessage_set_font(btn_exit, state.font_bold);

            let btn_close = CreateWindowExW(
                Default::default(),
                PCWSTR(btn_cls.as_ptr()),
                PCWSTR(to_wide("Close").as_ptr()),
                WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(BS_PUSHBUTTON as u32),
                24, 274, 276, 34,
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::HMENU(ID_BTN_CLOSE as isize as *mut _),
                cs.hInstance,
                None,
            ).unwrap_or_default();
            SendMessage_set_font(btn_close, state.font_bold);

            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                let hdc = HDC(wparam.0 as *mut _);
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(COLOR_DIM));
                return LRESULT(state.bg_brush.0 as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CTLCOLORBTN => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
            if !state_ptr.is_null() {
                let state = &*state_ptr;
                let hdc = HDC(wparam.0 as *mut _);
                SetBkMode(hdc, TRANSPARENT);
                SetTextColor(hdc, COLORREF(COLOR_WHITE));
                return LRESULT(state.btn_brush.0 as isize);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_HSCROLL => {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
            if !state_ptr.is_null() {
                let state = &mut *state_ptr;
                if let Ok(slider_fs) = GetDlgItem(hwnd, ID_SLIDER_FONT) {
                    let fs = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                        slider_fs, TBM_GETPOS, WPARAM(0), LPARAM(0),
                    ).0 as i32;
                    if fs != state.cfg.font_size {
                        state.cfg.font_size = fs.clamp(8, 20);
                        if let Ok(lbl) = GetDlgItem(hwnd, ID_LBL_FONT_VAL) {
                            let _ = SetWindowTextW(lbl, PCWSTR(to_wide(&format!("{} pt", state.cfg.font_size)).as_ptr()));
                        }
                        let packed = ((state.cfg.font_size as usize) << 16)
                            | (((state.cfg.opacity * 100.0).round() as usize) & 0xFFFF);
                        let _ = PostMessageW(state.parent_hwnd, WM_APP_SETTINGS_CHANGED, WPARAM(packed), LPARAM(0));
                    }
                }
                if let Ok(slider_op) = GetDlgItem(hwnd, ID_SLIDER_OPACITY) {
                    let op_pct = windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                        slider_op, TBM_GETPOS, WPARAM(0), LPARAM(0),
                    ).0 as i32;
                    let op = (op_pct as f32 / 100.0).clamp(0.2, 1.0);
                    if (op - state.cfg.opacity).abs() > 0.005 {
                        state.cfg.opacity = op;
                        if let Ok(lbl) = GetDlgItem(hwnd, ID_LBL_OPACITY_VAL) {
                            let _ = SetWindowTextW(lbl, PCWSTR(to_wide(&format!("{op_pct}%")).as_ptr()));
                        }
                        let packed = ((state.cfg.font_size as usize) << 16) | ((op_pct as usize) & 0xFFFF);
                        let _ = PostMessageW(state.parent_hwnd, WM_APP_SETTINGS_CHANGED, WPARAM(packed), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
            match id {
                ID_BTN_CLOSE => {
                    let _ = DestroyWindow(hwnd);
                }
                ID_BTN_SHUTDOWN => {
                    if !state_ptr.is_null() {
                        let parent = (*state_ptr).parent_hwnd;
                        let _ = PostMessageW(parent, WM_APP_REQUEST_EXIT, WPARAM(0), LPARAM(0));
                    }
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            SETTINGS_HWND.with(|slot| *slot.borrow_mut() = None);
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SettingsState;
            if !state_ptr.is_null() {
                let state = Box::from_raw(state_ptr);
                let _ = DeleteObject(state.bg_brush);
                let _ = DeleteObject(state.btn_brush);
                let _ = DeleteObject(state.font_title);
                let _ = DeleteObject(state.font_normal);
                let _ = DeleteObject(state.font_bold);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[allow(non_snake_case)]
unsafe fn SendMessage_set_font(hwnd: HWND, font: HFONT) {
    windows::Win32::UI::WindowsAndMessaging::SendMessageW(
        hwnd,
        WM_SETFONT,
        WPARAM(font.0 as usize),
        LPARAM(1),
    );
}
