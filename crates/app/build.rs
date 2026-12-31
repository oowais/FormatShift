//! Windows executable icon: compiles `formatshift.rc` (which embeds
//! `packaging/appimage/formatshift.ico` as resource `IDI_ICON1`) into the
//! binary, so Explorer and the taskbar show the FormatShift icon.
//! No-op for non-Windows targets (AppImage uses the .desktop icon).
//!
//! The title-bar/taskbar window icon is set at runtime in
//! `src/window_icon.rs` (GPUI 0.3's `WindowOptions::icon` is X11-only).

fn main() {
    println!("cargo:rerun-if-changed=formatshift.rc");
    println!("cargo:rerun-if-changed=../../packaging/appimage/formatshift.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_for_windows();
    }
}

#[cfg(windows)]
fn embed_for_windows() {
    embed_resource::compile("formatshift.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("compile formatshift.rc into the Windows binary");
}

#[cfg(not(windows))]
fn embed_for_windows() {
    eprintln!("warning: targeting Windows from a non-Windows host; exe icon not embedded");
}
