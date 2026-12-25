pub mod draw;
pub mod elevate;
pub mod icon;
pub mod shortcut;
pub mod taskbar;
pub mod watch;

use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_UserPinned, ILFree, KF_FLAG_DEFAULT,
    SHFILEINFOW, SHGFI_DISPLAYNAME, SHGetFileInfoW, SHGetKnownFolderPath,
    SHOpenFolderAndSelectItems, SHParseDisplayName,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{GUID, HSTRING, PCWSTR, PWSTR, w};

use crate::Result;

pub struct Com {
    _not_send: PhantomData<*const ()>,
}

impl Com {
    pub fn initialise() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self { _not_send: PhantomData })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

pub fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

unsafe fn take_string(text: PWSTR) -> std::ffi::OsString {
    use std::os::windows::ffi::OsStringExt;
    unsafe {
        let copy = std::ffi::OsString::from_wide(text.as_wide());
        CoTaskMemFree(Some(text.as_ptr().cast()));
        copy
    }
}

pub fn local_app_data() -> Result<PathBuf> {
    known_folder(&FOLDERID_LocalAppData)
}

pub fn start_menu_programs() -> Result<PathBuf> {
    known_folder(&FOLDERID_Programs)
}

pub fn pinned_to_taskbar() -> Result<PathBuf> {
    Ok(known_folder(&FOLDERID_UserPinned)?.join("TaskBar"))
}

fn known_folder(id: &GUID) -> Result<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        Ok(take_string(path).into())
    }
}

pub fn display_name(path: &Path) -> Option<String> {
    let path = wide(path);
    let mut info = SHFILEINFOW::default();
    let size = size_of::<SHFILEINFOW>() as u32;
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            Default::default(),
            Some(&mut info),
            size,
            SHGFI_DISPLAYNAME,
        )
    };
    let length = info.szDisplayName.iter().position(|c| *c == 0)?;
    let name = String::from_utf16_lossy(&info.szDisplayName[..length]);
    (result != 0 && !name.trim().is_empty()).then_some(name)
}

pub fn show_error(owner: Option<HWND>, message: &str) {
    unsafe {
        MessageBoxW(owner, &HSTRING::from(message), w!("PinExec"), MB_OK | MB_ICONERROR);
    }
}

#[derive(Clone, Copy)]
pub enum Pick {
    Folder,
    File(&'static str, &'static str),
}

pub fn pick(owner: HWND, what: Pick) -> Result<Option<PathBuf>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM;
        match what {
            Pick::Folder => options |= FOS_PICKFOLDERS,
            Pick::File(name, pattern) => {
                let (name, pattern) = (HSTRING::from(name), HSTRING::from(pattern));
                dialog.SetFileTypes(&[
                    COMDLG_FILTERSPEC {
                        pszName: PCWSTR(name.as_ptr()),
                        pszSpec: PCWSTR(pattern.as_ptr()),
                    },
                    COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
                ])?;
            }
        }
        dialog.SetOptions(options)?;
        match dialog.Show(Some(owner)) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            result => result?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        Ok(Some(take_string(path).into()))
    }
}

pub fn reveal(path: &Path) -> Result<()> {
    let path = wide(path);
    let mut item = std::ptr::null_mut();
    unsafe {
        SHParseDisplayName(PCWSTR(path.as_ptr()), None, &mut item, 0, None)?;
        let result = SHOpenFolderAndSelectItems(item, None, 0);
        ILFree(Some(item));
        Ok(result?)
    }
}
