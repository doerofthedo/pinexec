use std::path::Path;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
    FindFirstChangeNotificationW, FindNextChangeNotification,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::PCWSTR;

use super::wide;
use crate::Result;

pub fn folder(folder: &Path, window: HWND, message: u32) -> Result<()> {
    let folder = wide(folder);
    let events = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
    let changes = unsafe { FindFirstChangeNotificationW(PCWSTR(folder.as_ptr()), false, events) }?;
    let (changes, window) = (changes.0 as usize, window.0 as usize);
    std::thread::spawn(move || {
        let (changes, window) = (HANDLE(changes as *mut _), HWND(window as *mut _));
        unsafe {
            while WaitForSingleObject(changes, INFINITE) == WAIT_OBJECT_0
                && PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)).is_ok()
                && FindNextChangeNotification(changes).is_ok()
            {}
            let _ = FindCloseChangeNotification(changes);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, MSG, PM_REMOVE, PeekMessageW, WM_APP,
    };
    use windows::core::w;

    use super::*;

    #[test]
    fn changes_reach_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let window = unsafe {
            let none = Default::default();
            CreateWindowExW(
                none,
                w!("STATIC"),
                None,
                Default::default(),
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let expect_message = || {
            let end = Instant::now() + Duration::from_secs(5);
            let mut message = MSG::default();
            while !unsafe { PeekMessageW(&mut message, Some(window), WM_APP, WM_APP, PM_REMOVE) }
                .as_bool()
            {
                assert!(Instant::now() < end, "no message arrived");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        folder(dir.path(), window, WM_APP).unwrap();
        let file = dir.path().join("a.lnk");
        std::fs::write(&file, "").unwrap();
        expect_message();
        std::thread::sleep(Duration::from_millis(200));
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, Some(window), WM_APP, WM_APP, PM_REMOVE) }
            .as_bool()
        {}
        std::fs::remove_file(&file).unwrap();
        expect_message();
        unsafe { DestroyWindow(window) }.unwrap();
    }
}
