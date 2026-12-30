//! HAL's eye by the clock. A click opens Vitreous's window; a right click has the choices at hand.

use crate::{choice, choose};
use std::{env, fs, mem, process::Command, ptr};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext},
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    w,
};

const TRAY: u32 = WM_APP;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

/// Until somebody quits.
pub fn run() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut class: WNDCLASSW = mem::zeroed();
        class.lpfnWndProc = Some(handle);
        class.hInstance = GetModuleHandleW(ptr::null());
        class.lpszClassName = w!("Vitreous by the clock");
        RegisterClassW(&class);
        // Never shown. It isn't a message-only window, because those don't hear that the taskbar was made.
        let window = CreateWindowExW(
            0, class.lpszClassName, class.lpszClassName, 0, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), class.hInstance, ptr::null(),
        );
        add(window);
        let mut message = mem::zeroed();
        while GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match message {
            TRAY => {
                match l as u32 & 0xFFFF {
                    NIN_SELECT | KEY_SELECT => open(),
                    WM_CONTEXTMENU => menu(window, w as i16 as i32, (w >> 16) as i16 as i32),
                    _ => {}
                }
                0
            }
            WM_DESTROY => {
                Shell_NotifyIconW(NIM_DELETE, &icon(window));
                PostQuitMessage(0);
                0
            }
            _ => {
                if message == RegisterWindowMessageW(w!("TaskbarCreated")) {
                    add(window); // Explorer started anew, or only now, or the screen's scale changed
                }
                DefWindowProcW(window, message, w, l)
            }
        }
    }
}

/// The window sees to it that there is only one of it.
fn open() {
    Command::new(env::current_exe().unwrap().with_file_name("Vitreous Window.exe")).spawn().unwrap();
}

unsafe fn icon(window: HWND) -> NOTIFYICONDATAW {
    let mut icon: NOTIFYICONDATAW = unsafe { mem::zeroed() };
    icon.cbSize = mem::size_of::<NOTIFYICONDATAW>() as u32;
    icon.hWnd = window;
    icon
}

/// Fails before there is a taskbar, which sends word once there is one.
unsafe fn add(window: HWND) {
    unsafe {
        let mut icon = icon(window);
        icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        icon.uCallbackMessage = TRAY;
        icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        for (to, from) in icon.szTip.iter_mut().zip("Vitreous".encode_utf16()) {
            *to = from;
        }
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem());
        icon.hIcon = LoadImageW(GetModuleHandleW(ptr::null()), 1 as _, IMAGE_ICON, size, size, 0) as _;
        Shell_NotifyIconW(NIM_DELETE, &icon);
        Shell_NotifyIconW(NIM_ADD, &icon);
        Shell_NotifyIconW(NIM_SETVERSION, &icon);
        DestroyIcon(icon.hIcon); // Windows has its own copy
    }
}

unsafe fn menu(window: HWND, x: i32, y: i32) {
    const SCENES: [(&str, &str); 4] = [("Automatic", "auto"), ("HAL eye", "eye"), ("System monitor", "monitor"), ("Trailers", "trailers")];
    const OPEN: usize = 100;
    const QUIT: usize = 101;
    let now = fs::read_to_string(choice()).unwrap();
    let chosen = unsafe {
        let menu = CreatePopupMenu();
        AppendMenuW(menu, MF_STRING, OPEN, w!("Open Vitreous"));
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        for (i, (name, scene)) in SCENES.iter().enumerate() {
            let check = if now.trim() == *scene { MF_CHECKED } else { 0 };
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            AppendMenuW(menu, MF_STRING | check, i + 1, name.as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
        AppendMenuW(menu, MF_STRING, QUIT, w!("Quit"));
        SetMenuDefaultItem(menu, OPEN as u32, 0);
        SetForegroundWindow(window); // so that a click elsewhere closes the menu
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, 0, window, ptr::null()) as usize;
        DestroyMenu(menu);
        chosen
    };
    match chosen {
        0 => {}
        OPEN => open(),
        QUIT => {
            unsafe { DestroyWindow(window) };
        }
        scene => choose(SCENES[scene - 1].1).unwrap(),
    }
}
