//! Windows window icon: title bar + taskbar (post-#20 polish).
//!
//! GPUI 0.3's `WindowOptions::icon` is X11-only, so on Windows the icon
//! is set straight on the HWND: `build.rs` embeds
//! `packaging/appimage/formatshift.ico` as resource `IDI_ICON1`, and
//! `apply` loads it and sends `WM_SETICON` (small + big). The raw handle
//! comes from `raw_window_handle::HasWindowHandle`, which GPUI's `Window`
//! implements; the headless test platform reports `NotSupported`, so
//! `apply` is a no-op in tests.

use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HANDLE, HINSTANCE, HWND, LPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED,
    SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
};

/// Resource ID of the app icon embedded by `build.rs` (`formatshift.rc`).
const IDI_ICON1: usize = 1;

/// Set the title-bar and taskbar icon on the GPUI window's HWND.
/// No-op when no raw Win32 handle is available (headless tests).
pub(crate) fn apply(window: &Window) {
    // Fully-qualified: `Window` also has an inherent `window_handle()`
    // returning GPUI's `AnyWindowHandle`; the trait gives the OS handle.
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get() as HWND;

    // SAFETY: `hwnd` belongs to the live GPUI window; the icon is loaded
    // from this process's own module with `LR_SHARED`, so the system owns
    // it and no `DestroyIcon` is needed.
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null()) as HINSTANCE;
        if instance.is_null() {
            return;
        }
        let big = load_icon(
            instance,
            GetSystemMetrics(SM_CXICON),
            GetSystemMetrics(SM_CYICON),
        );
        let small = load_icon(
            instance,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
        );
        if !big.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, big as LPARAM);
        }
        if !small.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small as LPARAM);
        }
    }
}

/// Load the embedded app icon, scaled to the given pixel size.
unsafe fn load_icon(instance: HINSTANCE, cx: i32, cy: i32) -> HANDLE {
    // `IDI_ICON1 as *const u16` is `MAKEINTRESOURCEW(IDI_ICON1)`.
    unsafe {
        LoadImageW(
            instance,
            IDI_ICON1 as *const u16,
            IMAGE_ICON,
            cx,
            cy,
            LR_SHARED,
        )
    }
}
