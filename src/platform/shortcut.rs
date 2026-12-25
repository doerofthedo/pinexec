use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::StructuredStorage::{PROPVARIANT, PropVariantToStringAlloc};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, PSCoerceToCanonicalValue};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHCNE_UPDATEITEM, SHCNF_PATHW, SHChangeNotify, SLGP_RAWPATH, ShellLink,
};
use windows::core::{HSTRING, Interface, PCWSTR};

use super::{take_string, wide};
use crate::{Error, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub target: PathBuf,
    pub arguments: String,
    pub app_user_model_id: String,
    pub description: String,
    pub icon: (PathBuf, i32),
}

const IDENTITY: PROPERTYKEY = PKEY_AppUserModel_ID;

pub fn write(path: &Path, shortcut: &Shortcut) -> Result<()> {
    let file = wide(path);
    let target = wide(&shortcut.target);
    let icon = wide(&shortcut.icon.0);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(PCWSTR(target.as_ptr()))?;
        link.SetArguments(&HSTRING::from(&shortcut.arguments))?;
        link.SetDescription(&HSTRING::from(&shortcut.description))?;
        link.SetIconLocation(PCWSTR(icon.as_ptr()), shortcut.icon.1)?;

        let properties: IPropertyStore = link.cast()?;
        let mut identity = PROPVARIANT::from(shortcut.app_user_model_id.as_str());
        PSCoerceToCanonicalValue(&IDENTITY, &mut identity)?;
        properties.SetValue(&IDENTITY, &identity)?;
        properties.Commit()?;

        link.cast::<IPersistFile>()?.Save(PCWSTR(file.as_ptr()), true)?;
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(file.as_ptr().cast()), None);
    }
    if read(path)? != *shortcut {
        return Err(Error::Unsupported(format!(
            "Windows did not store the shortcut as requested:\n{}",
            path.display()
        )));
    }
    Ok(())
}

pub fn read(path: &Path) -> Result<Shortcut> {
    let mut buffer = vec![0u16; 32 * 1024];
    let file = wide(path);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.cast::<IPersistFile>()?.Load(PCWSTR(file.as_ptr()), STGM_READ)?;

        let mut found = WIN32_FIND_DATAW::default();
        link.GetPath(&mut buffer, &mut found, SLGP_RAWPATH.0 as u32)?;
        let target = text(&buffer).into();
        link.GetArguments(&mut buffer)?;
        let arguments = text(&buffer).to_string_lossy().into_owned();
        link.GetDescription(&mut buffer)?;
        let description = text(&buffer).to_string_lossy().into_owned();
        let mut index = 0;
        link.GetIconLocation(&mut buffer, &mut index)?;
        let icon = (text(&buffer).into(), index);

        let identity = link.cast::<IPropertyStore>()?.GetValue(&IDENTITY)?;
        let app_user_model_id = if identity.is_empty() {
            String::new()
        } else {
            take_string(PropVariantToStringAlloc(&identity)?).to_string_lossy().into_owned()
        };
        Ok(Shortcut { target, arguments, app_user_model_id, description, icon })
    }
}

fn text(buffer: &[u16]) -> OsString {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..end])
}
