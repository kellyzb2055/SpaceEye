use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use spaceeye_core::display_targets::DisplayInfo;
use spaceeye_core::localization::{t, Language};
use spaceeye_core::wallpaper_layout::{DisplayGeometry, DisplayRectangle};
use spaceeye_core::ScalingOption;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    BOOL, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_WRITE, REG_SZ,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, SetProcessWorkingSetSize,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, Shell_NotifyIconW, DWPOS_FILL, DWPOS_FIT, NIF_ICON,
    NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
    FindWindowW, GetCursorPos, GetMessageW, LoadIconW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetForegroundWindow, ShowWindow, TrackPopupMenu, TranslateMessage,
    CW_USEDEFAULT, IDI_APPLICATION, MF_STRING, MSG, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
};

use super::ConnectedDisplay;

const WM_TRAY_ICON: u32 = WM_APP + 1;
const MENU_SHOW_ID: usize = 1001;
const MENU_QUIT_ID: usize = 1002;
const TRAY_CLASS_NAME: &str = "SpaceEyeTrayWindowClass";

struct TrayCallbacks {
    lang: Language,
    on_open_ui: Box<dyn Fn() + Send + Sync>,
    on_quit: Box<dyn Fn() + Send + Sync>,
}

static TRAY_CALLBACKS: OnceLock<TrayCallbacks> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Detects Windows display language via `GetUserDefaultUILanguage()`.
pub fn detect_system_language() -> Language {
    let env_lang = Language::detect_system();
    if std::env::var("SPACEEYE_LANG").is_ok() {
        return env_lang;
    }
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    if (lang_id & 0x03ff) == 0x04 {
        Language::ZhHans
    } else {
        env_lang
    }
}

/// Ensures only a single instance holds the given mutex name.
pub fn ensure_single_instance(mutex_name: &str) -> bool {
    let name = to_wide(mutex_name);
    unsafe {
        match CreateMutexW(None, true, PCWSTR(name.as_ptr())) {
            Ok(_) => windows::Win32::Foundation::GetLastError() != ERROR_ALREADY_EXISTS,
            Err(_) => true,
        }
    }
}

/// Trims unused pages from the process working set.
pub fn trim_memory() {
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Focuses the running SpaceEye UI window if present. Returns `true` if found.
pub fn focus_ui_window() -> bool {
    let title = to_wide("SpaceEye");
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, PCWSTR(title.as_ptr())) {
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
                return true;
            }
        }
    }
    false
}

/// Asks the running background tray daemon to shut down cleanly (used by Settings → Quit).
pub fn stop_daemon() {
    let class = to_wide(TRAY_CLASS_NAME);
    unsafe {
        if let Ok(hwnd) = FindWindowW(PCWSTR(class.as_ptr()), None) {
            if !hwnd.0.is_null() {
                let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_TRAY_ICON => {
            let event = lparam.0 as u32;
            if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                if let Some(cb) = TRAY_CALLBACKS.get() {
                    (cb.on_open_ui)();
                }
            } else if event == WM_RBUTTONUP {
                let Some(cb) = TRAY_CALLBACKS.get() else {
                    return LRESULT(0);
                };
                if let Ok(menu) = CreatePopupMenu() {
                    let show_txt = to_wide(t(cb.lang, "Show SpaceEye"));
                    let quit_txt = to_wide(t(cb.lang, "Quit"));
                    let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW_ID, PCWSTR(show_txt.as_ptr()));
                    let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT_ID, PCWSTR(quit_txt.as_ptr()));
                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                        pt.x,
                        pt.y,
                        0,
                        hwnd,
                        None,
                    );
                    let _ = DestroyMenu(menu);
                    match cmd.0 as usize {
                        MENU_SHOW_ID => (cb.on_open_ui)(),
                        MENU_QUIT_ID => {
                            remove_tray_icon(hwnd);
                            (cb.on_quit)();
                            std::process::exit(0);
                        }
                        _ => {}
                    }
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            remove_tray_icon(hwnd);
            if let Some(cb) = TRAY_CALLBACKS.get() {
                (cb.on_quit)();
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray_icon(hwnd);
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Runs the native Win32 system tray icon message loop on the calling thread.
/// Blocks in `GetMessageW`, consuming 0.0% CPU while idle.
pub fn run_tray_daemon(
    lang: Language,
    on_open_ui: impl Fn() + Send + Sync + 'static,
    on_quit: impl Fn() + Send + Sync + 'static,
) {
    let _ = TRAY_CALLBACKS.set(TrayCallbacks {
        lang,
        on_open_ui: Box::new(on_open_ui),
        on_quit: Box::new(on_quit),
    });

    unsafe {
        let hinstance = GetModuleHandleW(None).unwrap_or_default();
        let class_name = to_wide(TRAY_CLASS_NAME);
        let wc = WNDCLASSW {
            lpfnWndProc: Some(tray_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            WINDOW_STYLE::default(),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        ) {
            Ok(h) => h,
            Err(_) => return,
        };

        let icon = LoadIconW(hinstance, PCWSTR(1 as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY_ICON,
            hIcon: icon,
            ..Default::default()
        };
        let tip = to_wide("SpaceEye");
        for (i, ch) in tip.iter().take(nid.szTip.len()).enumerate() {
            nid.szTip[i] = *ch;
        }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        trim_memory();

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        remove_tray_icon(hwnd);
    }
}

unsafe extern "system" fn enum_monitor_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = &mut *(data.0 as *mut Vec<ConnectedDisplay>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmonitor, &mut info.monitorInfo as *mut _ as *mut _).as_bool() {
        let rc = info.monitorInfo.rcMonitor;
        let wa = info.monitorInfo.rcWork;
        let width = (rc.right - rc.left).max(1) as u32;
        let height = (rc.bottom - rc.top).max(1) as u32;
        let label_end = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let label = String::from_utf16_lossy(&info.szDevice[..label_end]);
        let index = list.len();
        let id = index as i64;
        list.push(ConnectedDisplay {
            info: DisplayInfo {
                id,
                label,
                width,
                height,
                is_internal: false,
            },
            geometry: DisplayGeometry {
                id: Some(id),
                bounds: DisplayRectangle {
                    x: rc.left as f64,
                    y: rc.top as f64,
                    width: width as f64,
                    height: height as f64,
                },
                work_area: DisplayRectangle {
                    x: wa.left as f64,
                    y: wa.top as f64,
                    width: (wa.right - wa.left).max(1) as f64,
                    height: (wa.bottom - wa.top).max(1) as f64,
                },
                scale_factor: 1.0,
            },
            monitor_index: index,
        });
    }
    BOOL(1)
}

/// Enumerates all connected Windows displays with physical bounds and work area.
pub fn enumerate_displays() -> Vec<ConnectedDisplay> {
    let mut displays: Vec<ConnectedDisplay> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(enum_monitor_proc),
            LPARAM(&mut displays as *mut _ as isize),
        );
    }
    displays
}

/// Sets the wallpaper for a specific monitor index using `IDesktopWallpaper`.
pub fn set_wallpaper(
    monitor_index: usize,
    path: &Path,
    scaling: ScalingOption,
) -> Result<(), String> {
    let path_str = path.to_string_lossy();
    let wide_path = to_wide(&path_str);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wp: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)
            .map_err(|e| format!("CoCreateInstance(DesktopWallpaper) failed: {e}"))?;
        let monitor_id = wp
            .GetMonitorDevicePathAt(monitor_index as u32)
            .map_err(|e| format!("GetMonitorDevicePathAt({monitor_index}) failed: {e}"))?;
        wp.SetWallpaper(monitor_id, PCWSTR(wide_path.as_ptr()))
            .map_err(|e| format!("SetWallpaper failed: {e}"))?;
        let pos = match scaling {
            ScalingOption::Fill => DWPOS_FILL,
            ScalingOption::Fit => DWPOS_FIT,
        };
        let _ = wp.SetPosition(pos);
    }
    Ok(())
}

/// Toggles SpaceEye autostart via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_start_on_login(enabled: bool) -> Result<(), String> {
    let run_key = to_wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let value_name = to_wide("SpaceEye");
    unsafe {
        let mut hkey = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(run_key.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        );
        if status.is_err() {
            return Err("Failed to open HKCU Run registry key".into());
        }
        let res = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let quoted = format!("\"{}\" --background", exe.display());
            let wide_val = to_wide(&quoted);
            let bytes = std::slice::from_raw_parts(
                wide_val.as_ptr() as *const u8,
                wide_val.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(hkey, PCWSTR(value_name.as_ptr()), 0, REG_SZ, Some(bytes))
        } else {
            RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()))
        };
        let _ = RegCloseKey(hkey);
        if res.is_err() && enabled {
            return Err("Failed to write autostart registry entry".into());
        }
    }
    Ok(())
}
