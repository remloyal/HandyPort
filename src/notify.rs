//! 关键字通知：Windows 下发出提示音并闪烁任务栏，macOS 下播放提示音。

use cpui::Ui;

#[cfg(windows)]
pub fn alert(ui: &Ui<'_>) {
    use cpui::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    struct FlashInfo {
        size: u32,
        hwnd: isize,
        flags: u32,
        count: u32,
        timeout: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBeep(kind: u32) -> i32;
        fn FlashWindowEx(info: *const FlashInfo) -> i32;
    }
    unsafe {
        // MB_ICONINFORMATION
        MessageBeep(0x0000_0040);
    }
    let Ok(handle) = ui.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    const FLASHW_ALL: u32 = 0x0000_0003;
    const FLASHW_TIMERNOFG: u32 = 0x0000_000C;
    let info = FlashInfo {
        size: std::mem::size_of::<FlashInfo>() as u32,
        hwnd: win32.hwnd.get(),
        flags: FLASHW_ALL | FLASHW_TIMERNOFG,
        count: 3,
        timeout: 0,
    };
    unsafe {
        FlashWindowEx(&info);
    }
}

#[cfg(target_os = "macos")]
pub fn alert(_ui: &Ui<'_>) {
    let _ = std::process::Command::new("afplay")
        .arg("/System/Library/Sounds/Glass.aiff")
        .spawn();
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn alert(_ui: &Ui<'_>) {}
