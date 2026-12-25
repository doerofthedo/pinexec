use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::{SS_ENDELLIPSIS, SS_ICON, SS_NOPREFIX};
use windows::Win32::UI::Controls::{
    ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, InitCommonControlsEx, PBM_SETBARCOLOR,
    PBM_SETBKCOLOR, PBM_SETMARQUEE, PBS_MARQUEE, PROGRESS_CLASSW, SetWindowTheme, WC_STATICW,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::style::{self, Style};
use super::{app_icon, send};
use crate::model::{Pin, PinId};
use crate::platform::icon::OwnedIcon;
use crate::platform::{Com, pinned_to_taskbar, reveal, taskbar};
use crate::store::Store;
use crate::{Error, Result, shortcuts};

enum Outcome {
    Pinned,
    AlreadyPinned,
    NotPinned(&'static str),
    Closed,
}

pub fn run(store: &Store, id: &PinId) -> Result<()> {
    let identity = id.app_user_model_id();
    taskbar::set_identity(&identity)?;
    let _com = Com::initialise()?;
    let pin = store.load(id)?;
    let launcher = std::env::current_exe().map_err(Error::io("Could not locate PinExec.exe"))?;

    if !shortcuts::find_in(&pinned_to_taskbar()?, id)?.is_empty() {
        already_pinned();
        return Ok(());
    }

    let had_entry = !shortcuts::find(store, id)?.is_empty();
    let entry = shortcuts::ensure(store, &pin, &launcher)?;

    let window = Window::open(&pin)?;
    let outcome = request(&window, &identity);
    drop(window);

    match &outcome {
        Ok(Outcome::Pinned) => return Ok(()),
        Ok(Outcome::AlreadyPinned) => already_pinned(),
        Ok(Outcome::NotPinned(reason)) => {
            let question = format!(
                "{reason}\n\nShow the shortcut instead, so that you can pin it yourself? \
                 Hold Shift, right-click it and choose Pin to taskbar."
            );
            if message(&question, MB_YESNO | MB_ICONINFORMATION) == IDYES {
                return reveal(&entry);
            }
        }
        Ok(Outcome::Closed) | Err(_) => {}
    }
    if !had_entry {
        shortcuts::remove(store, id)?;
    }
    outcome.map(drop)
}

fn already_pinned() {
    message("This action is already pinned to the taskbar.", MB_OK | MB_ICONINFORMATION);
}

fn request(window: &Window, identity: &str) -> Result<Outcome> {
    let Some(manager) = taskbar::manager() else {
        return Ok(Outcome::NotPinned(
            "This version of Windows does not let apps ask to be pinned.",
        ));
    };
    let registered = || Ok(taskbar::is_registered(identity).then_some(()));
    match window.wait(Some(Duration::from_secs(15)), registered)? {
        Wait::Done(()) => {}
        Wait::TimedOut => {
            return Ok(Outcome::NotPinned(
                "Windows did not register the Start menu entry in time.",
            ));
        }
        Wait::Closed => return Ok(Outcome::Closed),
    }

    let pinned = manager.IsCurrentAppPinnedAsync()?;
    let done = || Ok(if pinned.Status()?.0 == 0 { None } else { Some(pinned.GetResults()?) });
    match window.wait(None, done)? {
        Wait::Done(true) => return Ok(Outcome::AlreadyPinned),
        Wait::Closed => return Ok(Outcome::Closed),
        _ => {}
    }
    let allowed = || Ok(manager.IsPinningAllowed()?.then_some(()));
    match window.wait(Some(Duration::from_secs(5)), allowed)? {
        Wait::Done(()) => {}
        Wait::TimedOut => {
            return Ok(Outcome::NotPinned("Windows does not allow pinning right now."));
        }
        Wait::Closed => return Ok(Outcome::Closed),
    }
    window.set_status("Confirm in the Windows prompt to finish.");
    let request = manager.RequestPinCurrentAppAsync()?;
    let done = || Ok(if request.Status()?.0 == 0 { None } else { Some(request.GetResults()?) });
    Ok(match window.wait(None, done)? {
        Wait::Done(true) => Outcome::Pinned,
        Wait::Closed => Outcome::Closed,
        _ => Outcome::NotPinned("The action was not pinned."),
    })
}

enum Wait<T> {
    Done(T),
    TimedOut,
    Closed,
}

struct Window {
    handle: HWND,
    status: HWND,
    _style: Box<Style>,
    _icon: Option<OwnedIcon>,
}

const STATUS_ID: usize = 1;

impl Window {
    fn open(pin: &Pin) -> Result<Self> {
        let class = w!("PinExec.PinRequest");
        style::allow_dark_mode();
        unsafe {
            let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_PROGRESS_CLASS,
            });
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            RegisterClassExW(&WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                hIcon: app_icon(instance),
                lpszClassName: class,
                ..Default::default()
            });
            let dpi = GetDpiForSystem();
            let look = Box::new(Style::new(dpi));
            let s = |v: i32| look.scale(v);
            let style = WS_CAPTION | WS_SYSMENU;
            let mut area = RECT { left: 0, top: 0, right: s(420), bottom: s(120) };
            AdjustWindowRectExForDpi(&mut area, style, false, WINDOW_EX_STYLE(0), dpi)?;
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let handle = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                w!("Pin to taskbar"),
                style,
                (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
                (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
                width,
                height,
                None,
                None,
                Some(instance),
                None,
            )?;
            SetWindowLongPtrW(handle, GWLP_USERDATA, &raw const *look as isize);
            look.apply_to_window(handle);
            let child = |class: PCWSTR, text: &str, style: u32, area: [i32; 4], id: usize| {
                let [x, y, width, height] = area.map(s);
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    &HSTRING::from(text),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                    x,
                    y,
                    width,
                    height,
                    Some(handle),
                    Some(HMENU(id as *mut _)),
                    None,
                    None,
                )
            };
            let picture = child(WC_STATICW, "", SS_ICON.0, [24, 24, 48, 48], 0)?;
            let icon = shortcuts::display_icon(pin, s(48)).ok();
            if let Some(icon) = &icon {
                send(picture, STM_SETICON, icon.handle().0 as usize, 0);
            }
            let one_line = SS_NOPREFIX.0 | SS_ENDELLIPSIS.0;
            let title = child(WC_STATICW, &pin.name, one_line, [88, 22, 308, 26], 0)?;
            let status =
                child(WC_STATICW, "Getting ready…", one_line, [88, 51, 308, 20], STATUS_ID)?;
            let bar = child(PROGRESS_CLASSW, "", PBS_MARQUEE, [24, 92, 372, 4], 0)?;
            send(bar, PBM_SETMARQUEE, 1, 30);
            let _ = SetWindowTheme(bar, w!(""), w!(""));
            send(bar, PBM_SETBARCOLOR, 0, look.theme.accent.colorref().0 as isize);
            send(bar, PBM_SETBKCOLOR, 0, look.theme.border.colorref().0 as isize);
            send(title, WM_SETFONT, look.title.handle().0 as usize, 1);
            send(status, WM_SETFONT, look.body.handle().0 as usize, 1);
            let _ = ShowWindow(handle, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(handle);
            Ok(Self { handle, status, _style: look, _icon: icon })
        }
    }

    fn set_status(&self, text: &str) {
        let _ = unsafe { SetWindowTextW(self.status, &HSTRING::from(text)) };
    }

    fn wait<T>(
        &self,
        limit: Option<Duration>,
        mut poll: impl FnMut() -> Result<Option<T>>,
    ) -> Result<Wait<T>> {
        let start = Instant::now();
        loop {
            unsafe {
                let mut message = MSG::default();
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                if !IsWindow(Some(self.handle)).as_bool() {
                    return Ok(Wait::Closed);
                }
            }
            if let Some(value) = poll()? {
                return Ok(Wait::Done(value));
            }
            if limit.is_some_and(|limit| start.elapsed() > limit) {
                return Ok(Wait::TimedOut);
            }
            unsafe { MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.handle) };
    }
}

extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if let Some(style) = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Style).as_ref() {
            match message {
                WM_ERASEBKGND => return style.erase(window, w),
                WM_CTLCOLORSTATIC => {
                    let status = GetDlgCtrlID(HWND(l.0 as *mut _)) as usize == STATUS_ID;
                    return style.control_colours(w, false, status);
                }
                _ => {}
            }
        }
        DefWindowProcW(window, message, w, l)
    }
}

fn message(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("PinExec"), style | MB_SETFOREGROUND) }
}
