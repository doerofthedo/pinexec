use windows::ApplicationModel::{LimitedAccessFeatureStatus, LimitedAccessFeatures};
use windows::UI::Shell::{ITaskbarManagerDesktopAppSupportStatics, TaskbarManager};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{SHParseDisplayName, SetCurrentProcessExplicitAppUserModelID};
use windows::core::{HSTRING, h};

use crate::Result;

pub fn set_identity(app_user_model_id: &str) -> Result<()> {
    Ok(unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(app_user_model_id)) }?)
}

pub fn is_registered(app_user_model_id: &str) -> bool {
    let name = HSTRING::from(format!(r"shell:AppsFolder\{app_user_model_id}"));
    let mut item = std::ptr::null_mut();
    unsafe {
        let found = SHParseDisplayName(&name, None, &mut item, 0, None).is_ok();
        CoTaskMemFree(Some(item.cast()));
        found
    }
}

pub fn manager() -> Option<TaskbarManager> {
    let feature = h!("com.microsoft.windows.taskbar.pin");
    let access = LimitedAccessFeatures::TryUnlockFeature(feature, h!(""), h!("")).ok()?;
    if access.Status().ok()? != LimitedAccessFeatureStatus::AvailableWithoutToken {
        return None;
    }
    windows::core::factory::<TaskbarManager, ITaskbarManagerDesktopAppSupportStatics>().ok()?;
    TaskbarManager::GetDefault().ok()
}
