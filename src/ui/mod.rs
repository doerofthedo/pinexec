mod draft;
mod editor;
pub mod pin_request;
mod row;
mod style;

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    EndPaint, InvalidateRect, PAINTSTRUCT, ScreenToClient, UpdateWindow,
};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{
    DefSubclassProc, SetCurrentProcessExplicitAppUserModelID, SetWindowSubclass,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

use self::draft::{Draft, Kind};
use self::row::{ROW_HEIGHT, RowButton, button_areas, button_at, describe};
use self::style::{Look, Style, glyph};
use crate::model::{Pin, PinId};
use crate::platform::draw::Canvas;
use crate::platform::icon::OwnedIcon;
use crate::platform::{Com, Pick, display_name, icon, pick, pinned_to_taskbar, show_error, watch};
use crate::presets::{brave, explorer};
use crate::store::Store;
use crate::{Error, Result, launch, shortcuts};

#[derive(Clone, Copy, PartialEq)]
enum Command {
    AddMenu = 100,
    NewProgram,
    NewScript,
    NewShell,
    AddBrave,
    AddFolder,
    Run,
    Edit,
    Duplicate,
    PinToTaskbar,
    Repair,
    Delete,
    NoticeAction,
    NoticeClose,
}

impl Command {
    const ALL: [Self; 14] = [
        Self::AddMenu,
        Self::NewProgram,
        Self::NewScript,
        Self::NewShell,
        Self::AddBrave,
        Self::AddFolder,
        Self::Run,
        Self::Edit,
        Self::Duplicate,
        Self::PinToTaskbar,
        Self::Repair,
        Self::Delete,
        Self::NoticeAction,
        Self::NoticeClose,
    ];

    fn from_id(id: usize) -> Option<Self> {
        Self::ALL.into_iter().find(|command| *command as usize == id)
    }
}

const LIST_ID: usize = 10;
const FIRST_DRIVE_ID: usize = 200;
const NOTICE_TIMER: usize = 1;
const TASKBAR_TIMER: usize = 2;
const TASKBAR_CHANGED: u32 = WM_APP + 1;

const MARGIN: i32 = 16;
const HEADER: i32 = 64;
const BUTTON_HEIGHT: i32 = 32;
const ADD_WIDTH: i32 = 112;
const NOTICE_HEIGHT: i32 = 48;
const ICON_SIZE: i32 = 32;

struct Row {
    id: PinId,
    name: String,
    detail: String,
    problem: Option<String>,
    pinned: bool,
    icon: Option<OwnedIcon>,
}

struct Notice {
    text: String,
    action: Option<NoticeAction>,
}

enum NoticeAction {
    Undo { pin: Box<Pin>, had_shortcut: bool },
    PinToTaskbar(PinId),
}

struct Manager {
    store: Store,
    launcher: PathBuf,
    window: HWND,
    list: HWND,
    add: HWND,
    notice_text: HWND,
    notice_action: HWND,
    notice_close: HWND,
    tooltip: HWND,
    style: RefCell<Style>,
    spacer: Cell<HIMAGELIST>,
    rows: RefCell<Vec<Row>>,
    notice: RefCell<Option<Notice>>,
    hover: Cell<Option<(usize, Option<RowButton>)>>,
    pressed: Cell<Option<(usize, RowButton)>>,
}

pub fn run(store: Store) -> Result<()> {
    let _com = Com::initialise()?;
    let launcher = std::env::current_exe().map_err(Error::io("Could not locate PinExec.exe"))?;
    let class = w!("PinExec.Manager");
    style::allow_dark_mode();
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(class)?;
        let _ = InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES,
        });
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let registered = RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: app_icon(instance),
            lpszClassName: class,
            ..Default::default()
        });
        if registered == 0 {
            return Err(windows::core::Error::from_thread().into());
        }
        let window = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class,
            w!("PinExec"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            None,
            None,
            Some(instance),
            None,
        )?;
        let manager = Box::new(Manager::create(store, launcher, window, instance)?);
        let manager = Box::into_raw(manager);
        SetWindowLongPtrW(window, GWLP_USERDATA, manager as isize);
        let manager = &*manager;
        let _ = SetWindowSubclass(manager.list, Some(list_proc), 0, 0);
        manager.apply_style();
        manager.refresh(None);

        let s = |value| manager.style.borrow().scale(value);
        let (width, height) = (s(680), s(520));
        SetWindowPos(window, None, 0, 0, width, height, SWP_NOMOVE | SWP_NOZORDER)?;
        let _ = ShowWindow(window, SW_SHOWDEFAULT);
        let _ = UpdateWindow(window);

        let _ = shortcuts::sync(&manager.store, &manager.launcher);
        let _ =
            pinned_to_taskbar().and_then(|folder| watch::folder(&folder, window, TASKBAR_CHANGED));
        manager.refresh(None);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

unsafe fn manager_of<'a>(window: HWND) -> Option<&'a Manager> {
    unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Manager).as_ref() }
}

extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if let Some(manager) = manager_of(window) {
            match message {
                WM_SIZE => {
                    manager.layout();
                    let _ = InvalidateRect(Some(window), None, true);
                    return LRESULT(0);
                }
                WM_GETMINMAXINFO => {
                    let style = manager.style.borrow();
                    let info = &mut *(l.0 as *mut MINMAXINFO);
                    info.ptMinTrackSize = POINT { x: style.scale(480), y: style.scale(320) };
                    return LRESULT(0);
                }
                WM_DPICHANGED => {
                    let area = *(l.0 as *const RECT);
                    manager.apply_style();
                    manager.refresh(None);
                    let _ = SetWindowPos(
                        window,
                        None,
                        area.left,
                        area.top,
                        area.right - area.left,
                        area.bottom - area.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                    return LRESULT(0);
                }
                WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
                    if manager.style.borrow().theme != style::Theme::current() {
                        manager.apply_style();
                        let _ = InvalidateRect(Some(window), None, true);
                    }
                }
                WM_ERASEBKGND => return manager.style.borrow().erase(window, w),
                WM_PAINT => {
                    manager.paint();
                    return LRESULT(0);
                }
                WM_CTLCOLORSTATIC => {
                    return manager.style.borrow().control_colours(w, false, false);
                }
                TASKBAR_CHANGED => {
                    SetTimer(Some(window), TASKBAR_TIMER, 200, None);
                    return LRESULT(0);
                }
                WM_TIMER if w.0 == TASKBAR_TIMER => {
                    let _ = KillTimer(Some(window), TASKBAR_TIMER);
                    manager.taskbar_changed();
                    return LRESULT(0);
                }
                WM_ACTIVATE if w.0 & 0xFFFF != 0 => manager.refresh(None),
                WM_SETFOCUS => {
                    let empty = manager.rows.borrow().is_empty();
                    let _ = SetFocus(Some(if empty { manager.add } else { manager.list }));
                    return LRESULT(0);
                }
                WM_TIMER if w.0 == NOTICE_TIMER => {
                    manager.set_notice(None);
                    return LRESULT(0);
                }
                WM_NOTIFY => {
                    if let Some(result) = manager.notify(l) {
                        return result;
                    }
                }
                WM_CONTEXTMENU if HWND(w.0 as *mut _) == manager.list => {
                    manager.context_menu(l);
                    return LRESULT(0);
                }
                WM_COMMAND => {
                    manager.command(w.0 & 0xFFFF);
                    return LRESULT(0);
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    return LRESULT(0);
                }
                WM_NCDESTROY => {
                    SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                    drop(Box::from_raw(std::ptr::from_ref(manager).cast_mut()));
                }
                _ => {}
            }
        }
        DefWindowProcW(window, message, w, l)
    }
}

extern "system" fn list_proc(
    list: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if let Some(manager) = GetParent(list).ok().and_then(|parent| manager_of(parent)) {
            let point = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
            match message {
                WM_MOUSEMOVE => {
                    manager.set_hover(manager.hit(point));
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: list,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&mut track);
                }
                WM_MOUSELEAVE => {
                    manager.set_hover(None);
                    manager.pressed.set(None);
                }
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                    if let Some((row, Some(button))) = manager.hit(point) {
                        manager.select(row);
                        manager.pressed.set(Some((row, button)));
                        manager.redraw_row(row);
                        let _ = SetFocus(Some(list));
                        return LRESULT(0);
                    }
                }
                WM_LBUTTONUP => {
                    if let Some((row, button)) = manager.pressed.take() {
                        manager.redraw_row(row);
                        if manager.hit(point) == Some((row, Some(button))) {
                            manager.press(row, button);
                        }
                        return LRESULT(0);
                    }
                }
                _ => {}
            }
        }
        DefSubclassProc(list, message, w, l)
    }
}

impl Manager {
    fn create(store: Store, launcher: PathBuf, window: HWND, instance: HINSTANCE) -> Result<Self> {
        let child = |class: PCWSTR, text: &str, style: u32, id: usize| unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                &HSTRING::from(text),
                WS_CHILD | WINDOW_STYLE(style),
                0,
                0,
                0,
                0,
                Some(window),
                Some(HMENU(id as *mut _)),
                Some(instance),
                None,
            )
        };
        let tab = WS_TABSTOP.0;
        let add = child(WC_BUTTONW, "&Add pin", tab | WS_VISIBLE.0, Command::AddMenu as usize)?;
        let list = child(
            WC_LISTVIEWW,
            "Pins",
            tab | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS | LVS_NOCOLUMNHEADER,
            LIST_ID,
        )?;
        let extended = (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER) as usize;
        send(list, LVM_SETEXTENDEDLISTVIEWSTYLE, extended, extended as isize);
        let column = LVCOLUMNW { mask: LVCF_WIDTH, ..Default::default() };
        send(list, LVM_INSERTCOLUMNW, 0, &raw const column as isize);

        let tooltip = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                0,
                0,
                0,
                0,
                Some(window),
                None,
                Some(instance),
                None,
            )?
        };
        let manager = Self {
            store,
            launcher,
            window,
            list,
            add,
            notice_text: child(WC_STATICW, "", 0x4000 | 0x200 | 0x80, 0)?,
            notice_action: child(WC_BUTTONW, "", tab, Command::NoticeAction as usize)?,
            notice_close: child(WC_BUTTONW, "Dismiss", tab, Command::NoticeClose as usize)?,
            tooltip,
            style: RefCell::new(Style::new(unsafe { GetDpiForWindow(window) })),
            spacer: Cell::default(),
            rows: RefCell::default(),
            notice: RefCell::default(),
            hover: Cell::default(),
            pressed: Cell::default(),
        };
        manager.with_tool("", RECT::default(), |tool| {
            send(tooltip, TTM_ADDTOOLW, 0, &raw const *tool as isize);
        });
        Ok(manager)
    }

    fn apply_style(&self) {
        let new = unsafe {
            let new = Style::new(GetDpiForWindow(self.window));
            let height = new.scale(ROW_HEIGHT);
            let spacer = ImageList_Create(1, height, ILC_COLOR32, 0, 1);
            send(self.list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, spacer.0);
            let old = self.spacer.replace(spacer);
            if !old.is_invalid() {
                let _ = ImageList_Destroy(Some(old));
            }
            new
        };
        new.apply_to_window(self.window);
        new.apply_to_control(self.list, false);
        new.apply_to_control(self.tooltip, false);
        let back = new.theme.background.colorref().0 as isize;
        send(self.list, LVM_SETBKCOLOR, 0, back);
        for control in [self.add, self.notice_text, self.notice_action, self.notice_close] {
            send(control, WM_SETFONT, new.body.handle().0 as usize, 1);
        }
        self.style.replace(new);
        self.layout();
    }

    fn client(&self) -> RECT {
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(self.window, &mut area) };
        area
    }

    fn layout(&self) {
        let area = self.client();
        let style = self.style.borrow();
        let s = |v| style.scale(v);
        let empty = self.rows.borrow().is_empty();
        let notice = self.notice.borrow();
        let bottom = area.bottom - if notice.is_some() { s(NOTICE_HEIGHT + MARGIN) } else { 0 };
        let place = |control: HWND, x: i32, y: i32, width: i32, height: i32, visible: bool| {
            let shown = if visible { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            let _ = unsafe {
                SetWindowPos(
                    control,
                    None,
                    x,
                    y,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE | shown,
                )
            };
        };
        let (x, y) = if empty {
            ((area.right - s(ADD_WIDTH)) / 2, bottom / 2 + s(56))
        } else {
            (area.right - s(MARGIN + ADD_WIDTH), s(16))
        };
        place(self.add, x, y, s(ADD_WIDTH), s(BUTTON_HEIGHT), true);

        let (left, top) = (s(MARGIN), s(HEADER));
        place(self.list, left, top, area.right - left, (bottom - top).max(0), !empty);
        let mut list = RECT::default();
        let _ = unsafe { GetClientRect(self.list, &mut list) };
        send(self.list, LVM_SETCOLUMNWIDTH, 0, list.right as isize);

        let top = area.bottom - s(NOTICE_HEIGHT + MARGIN) + (s(NOTICE_HEIGHT - BUTTON_HEIGHT)) / 2;
        let shown = notice.is_some();
        let action = notice.as_ref().is_some_and(|n| n.action.is_some());
        let close = area.right - s(MARGIN + 8 + 32);
        let action_width = if action { s(130) } else { 0 };
        let height = s(BUTTON_HEIGHT);
        place(self.notice_close, close, top, s(32), height, shown);
        let action_left = close - s(8) - action_width;
        place(self.notice_action, action_left, top, action_width, height, action);
        let text_left = s(MARGIN);
        place(self.notice_text, text_left, top, action_left - s(12) - text_left, height, shown);
    }

    fn paint(&self) {
        let mut info = PAINTSTRUCT::default();
        let canvas = unsafe { Canvas::new(BeginPaint(self.window, &mut info)) };
        let area = self.client();
        let style = self.style.borrow();
        let s = |v| style.scale(v);
        let theme = &style.theme;
        if self.rows.borrow().is_empty() {
            let line = |top: i32, height: i32| RECT {
                left: s(MARGIN),
                top: area.bottom / 2 + s(top),
                right: area.right - s(MARGIN),
                bottom: area.bottom / 2 + s(top + height),
            };
            let centred = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
            canvas.text(glyph::PIN, line(-90, 40), &style.glyph, theme.accent, centred);
            canvas.text("No pins yet", line(-48, 30), &style.title, theme.text, centred);
            canvas.text(
                "Give a program, script, command, folder or Brave profile its own taskbar button.",
                line(-10, 44),
                &style.body,
                theme.secondary,
                DT_CENTER | DT_WORDBREAK,
            );
        } else {
            let title =
                RECT { left: s(MARGIN + 2), top: s(16), right: area.right / 2, bottom: s(48) };
            let format = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
            canvas.text("Your pins", title, &style.title, theme.text, format);
        }
        if self.notice.borrow().is_some() {
            let top = area.bottom - s(NOTICE_HEIGHT + MARGIN);
            canvas.fill(RECT { left: 0, top, right: area.right, bottom: top + 1 }, theme.border);
        }
        let _ = unsafe { EndPaint(self.window, &info) };
    }

    fn card(&self, row: usize) -> RECT {
        let mut area = RECT { left: LVIR_BOUNDS as i32, ..Default::default() };
        send(self.list, LVM_GETITEMRECT, row, &raw mut area as isize);
        let style = self.style.borrow();
        area.right -= style.scale(MARGIN);
        area.bottom -= style.scale(4);
        area
    }

    fn draw_row(&self, canvas: &Canvas, index: usize) {
        let rows = self.rows.borrow();
        let Some(row) = rows.get(index) else { return };
        let card = self.card(index);
        let style = self.style.borrow();
        let s = |v| style.scale(v);
        let theme = &style.theme;
        let focused = unsafe { GetFocus() } == self.list;
        let selected = self.selected() == Some(index);
        let hover = self.hover.get().filter(|(row, _)| *row == index);

        let fill = if hover.is_some() { theme.card.mix(theme.text, 3) } else { theme.card };
        canvas.fill_round(card, s(6), fill);
        if selected && focused {
            canvas.stroke_round(card, s(6), s(2), theme.accent);
        } else {
            canvas.stroke_round(card, s(6), 1, theme.border);
        }
        let size = s(ICON_SIZE);
        let middle = (card.top + card.bottom) / 2;
        if let Some(icon) = &row.icon {
            canvas.icon(icon, card.left + s(16), middle - size / 2, size);
        }

        let buttons = button_areas(card, s);
        let text = |top: i32, height: i32| RECT {
            left: card.left + s(64),
            top: middle + s(top),
            right: buttons[0].1.left - s(12),
            bottom: middle + s(top + height),
        };
        let format = DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
        canvas.text(&row.name, text(-21, 21), &style.strong, theme.text, format);
        match &row.problem {
            Some(problem) => {
                let line = text(1, 18);
                canvas.text(glyph::WARNING, line, &style.glyph, theme.warning, format);
                let line = RECT { left: line.left + s(22), ..line };
                canvas.text(problem, line, &style.caption, theme.warning, format);
            }
            None => {
                canvas.text(&row.detail, text(1, 18), &style.caption, theme.secondary, format);
            }
        }
        for (button, area) in buttons {
            let hot = hover.is_some_and(|(_, over)| over == Some(button));
            let down = self.pressed.get() == Some((index, button));
            if hot || down {
                canvas.fill_round(
                    area,
                    s(4),
                    theme.card.mix(theme.text, if down { 6 } else { 12 }),
                );
            }
            let (symbol, colour) = match button {
                RowButton::Run => (glyph::PLAY, theme.accent),
                RowButton::Pin if row.pinned => (glyph::PINNED, theme.accent),
                RowButton::Pin => (glyph::PIN, theme.text),
                RowButton::Edit => (glyph::EDIT, theme.text),
                RowButton::More => (glyph::MORE, theme.text),
            };
            let centred = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
            canvas.text(symbol, area, &style.glyph, colour, centred);
        }
    }

    unsafe fn notify(&self, l: LPARAM) -> Option<LRESULT> {
        unsafe {
            let header = &*(l.0 as *const NMHDR);
            match header.code {
                NM_CUSTOMDRAW if header.hwndFrom == self.list => {
                    let draw = &*(l.0 as *const NMLVCUSTOMDRAW);
                    let answer = match draw.nmcd.dwDrawStage {
                        CDDS_PREPAINT => CDRF_NOTIFYITEMDRAW | CDRF_NOTIFYPOSTPAINT,
                        CDDS_POSTPAINT => {
                            let mut area = RECT::default();
                            let _ = GetClientRect(self.list, &mut area);
                            let style = self.style.borrow();
                            area.left = area.right - style.scale(2);
                            Canvas::new(draw.nmcd.hdc).fill(area, style.theme.background);
                            CDRF_DODEFAULT
                        }
                        CDDS_ITEMPREPAINT => {
                            self.draw_row(&Canvas::new(draw.nmcd.hdc), draw.nmcd.dwItemSpec);
                            CDRF_SKIPDEFAULT
                        }
                        _ => CDRF_DODEFAULT,
                    };
                    Some(LRESULT(answer as isize))
                }
                NM_CUSTOMDRAW => {
                    let (look, glyph) = match Command::from_id(header.idFrom)? {
                        Command::AddMenu => (Look::Accent, Some(glyph::ADD)),
                        Command::NoticeAction => (Look::Standard, None),
                        Command::NoticeClose => (Look::Glyph(glyph::CLOSE), None),
                        _ => return None,
                    };
                    Some(self.style.borrow().draw_button(l, look, glyph))
                }
                LVN_ITEMACTIVATE => {
                    self.command(Command::Run as usize);
                    Some(LRESULT(0))
                }
                LVN_KEYDOWN => {
                    let key = VIRTUAL_KEY((*(l.0 as *const NMLVKEYDOWN)).wVKey);
                    let control = GetKeyState(i32::from(VK_CONTROL.0)) < 0;
                    let command = match (control, key) {
                        (false, VK_DELETE) => Command::Delete,
                        (false, VK_F2) | (true, VK_E) => Command::Edit,
                        (true, VK_D) => Command::Duplicate,
                        (true, VK_N) => Command::AddMenu,
                        (true, VK_P) => Command::PinToTaskbar,
                        _ => return None,
                    };
                    self.post(command);
                    Some(LRESULT(0))
                }
                NM_SETFOCUS | NM_KILLFOCUS if header.hwndFrom == self.list => {
                    let _ = InvalidateRect(Some(self.list), None, false);
                    None
                }
                _ => None,
            }
        }
    }

    fn post(&self, command: Command) {
        let _ = unsafe {
            PostMessageW(Some(self.window), WM_COMMAND, WPARAM(command as usize), LPARAM(0))
        };
    }

    fn command(&self, id: usize) {
        let result = if id == IDOK.0 as usize {
            if unsafe { GetFocus() } == self.list { self.execute(Command::Run) } else { Ok(()) }
        } else if (FIRST_DRIVE_ID..FIRST_DRIVE_ID + 26).contains(&id) {
            let letter = (b'A' + (id - FIRST_DRIVE_ID) as u8) as char;
            self.add_folder(Path::new(&format!(r"{letter}:\")))
        } else if let Some(command) = Command::from_id(id) {
            self.execute(command)
        } else {
            Ok(())
        };
        if let Err(e) = result {
            show_error(Some(self.window), &e.to_string());
        }
    }

    fn press(&self, row: usize, button: RowButton) {
        let pinned = self.rows.borrow().get(row).is_some_and(|row| row.pinned);
        match button {
            RowButton::Run => self.post(Command::Run),
            RowButton::Edit => self.post(Command::Edit),
            RowButton::Pin if pinned => self.set_notice(Some(Notice {
                text: "Already on the taskbar. To remove it, right-click its button there.".into(),
                action: None,
            })),
            RowButton::Pin => self.post(Command::PinToTaskbar),
            RowButton::More => {
                let card = self.card(row);
                let area = button_areas(card, |v| self.style.borrow().scale(v))[3].1;
                self.row_menu(POINT { x: area.right, y: area.bottom }, TPM_RIGHTALIGN);
            }
        }
    }

    fn hit(&self, point: POINT) -> Option<(usize, Option<RowButton>)> {
        let mut info = LVHITTESTINFO { pt: point, ..Default::default() };
        let row = send(self.list, LVM_HITTEST, 0, &raw mut info as isize);
        let row = usize::try_from(row).ok()?;
        Some((row, button_at(self.card(row), |v| self.style.borrow().scale(v), point)))
    }

    fn set_hover(&self, hover: Option<(usize, Option<RowButton>)>) {
        let old = self.hover.replace(hover);
        if old == hover {
            return;
        }
        for (row, _) in old.into_iter().chain(hover) {
            self.redraw_row(row);
        }
        let Some((row, Some(button))) = hover else {
            return self.with_tool("", RECT::default(), |tool| {
                send(self.tooltip, TTM_NEWTOOLRECTW, 0, &raw const *tool as isize);
            });
        };
        let pinned = self.rows.borrow().get(row).is_some_and(|row| row.pinned);
        let text = match button {
            RowButton::Run => "Run now (Enter)",
            RowButton::Pin if pinned => "On the taskbar",
            RowButton::Pin => "Pin to taskbar (Ctrl+P)",
            RowButton::Edit => "Edit (F2)",
            RowButton::More => "More actions",
        };
        let area = button_areas(self.card(row), |v| self.style.borrow().scale(v))
            .into_iter()
            .find(|(candidate, _)| *candidate == button)
            .map(|(_, area)| area)
            .unwrap_or_default();
        self.with_tool(text, area, |tool| {
            send(self.tooltip, TTM_NEWTOOLRECTW, 0, &raw const *tool as isize);
            send(self.tooltip, TTM_UPDATETIPTEXTW, 0, &raw const *tool as isize);
        });
    }

    fn with_tool(&self, text: &str, area: RECT, act: impl FnOnce(&TTTOOLINFOW)) {
        let mut text = to_wide(text);
        act(&TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_SUBCLASS,
            hwnd: self.list,
            uId: 1,
            rect: area,
            lpszText: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        });
    }

    fn redraw_row(&self, row: usize) {
        send(self.list, LVM_REDRAWITEMS, row, row as isize);
    }

    fn selected(&self) -> Option<usize> {
        let index = send(self.list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
        usize::try_from(index).ok()
    }

    fn selected_id(&self) -> Option<PinId> {
        self.rows.borrow().get(self.selected()?).map(|row| row.id.clone())
    }

    fn select(&self, row: usize) {
        let state = LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0);
        let item = LVITEMW { state, stateMask: state, ..Default::default() };
        send(self.list, LVM_SETITEMSTATE, row, &raw const item as isize);
        send(self.list, LVM_ENSUREVISIBLE, row, 0);
    }

    fn refresh(&self, select: Option<&PinId>) {
        let selected = select.cloned().or_else(|| self.selected_id());
        let entries = match self.store.list() {
            Ok(entries) => entries,
            Err(e) => return show_error(Some(self.window), &e.to_string()),
        };
        let icon_size = self.style.borrow().scale(ICON_SIZE);
        let taskbar = pinned_to_taskbar().unwrap_or_default();
        let rows: Vec<Row> = entries
            .into_iter()
            .map(|entry| match entry.pin {
                Ok(pin) => Row {
                    name: pin.name.clone(),
                    detail: describe(&pin),
                    problem: launch::plan(&pin)
                        .and_then(|plan| launch::check(&plan))
                        .err()
                        .map(|e| single_line(&e)),
                    pinned: shortcuts::find_in(&taskbar, &pin.id).is_ok_and(|f| !f.is_empty()),
                    icon: shortcuts::display_icon(&pin, icon_size).ok(),
                    id: entry.id,
                },
                Err(e) => Row {
                    name: format!("Damaged pin {}", entry.id.short()),
                    detail: String::new(),
                    problem: Some(single_line(&e)),
                    pinned: false,
                    icon: None,
                    id: entry.id,
                },
            })
            .collect();
        let labels: Vec<String> = rows
            .iter()
            .map(|row| {
                let state = if row.pinned { ", on the taskbar" } else { "" };
                format!("{}, {}{state}", row.name, row.problem.as_ref().unwrap_or(&row.detail))
            })
            .collect();
        let position = rows.iter().position(|row| Some(&row.id) == selected.as_ref());
        let was_empty = std::mem::replace(&mut *self.rows.borrow_mut(), rows).is_empty();

        send(self.list, WM_SETREDRAW, 0, 0);
        send(self.list, LVM_DELETEALLITEMS, 0, 0);
        for (index, label) in labels.iter().enumerate() {
            let mut label = to_wide(label);
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: index as i32,
                pszText: PWSTR(label.as_mut_ptr()),
                ..Default::default()
            };
            send(self.list, LVM_INSERTITEMW, 0, &raw const item as isize);
        }
        if let Some(position) = position {
            self.select(position);
        }
        send(self.list, WM_SETREDRAW, 1, 0);
        self.hover.set(None);
        unsafe {
            let _ = InvalidateRect(Some(self.list), None, true);
            if was_empty != labels.is_empty() {
                let _ = InvalidateRect(Some(self.window), None, true);
            }
        }
        self.layout();
    }

    fn taskbar_changed(&self) {
        let Ok(taskbar) = pinned_to_taskbar() else { return };
        let is_pinned =
            |id: &PinId| shortcuts::find_in(&taskbar, id).is_ok_and(|found| !found.is_empty());
        if self.rows.borrow().iter().all(|row| row.pinned == is_pinned(&row.id)) {
            return;
        }
        self.refresh(None);
        let offered = match &*self.notice.borrow() {
            Some(Notice { action: Some(NoticeAction::PinToTaskbar(id)), .. }) => Some(id.clone()),
            _ => None,
        };
        if offered.is_some_and(|id| is_pinned(&id)) {
            self.inform("Added to the taskbar.");
        }
    }

    fn set_notice(&self, notice: Option<Notice>) {
        unsafe {
            let _ = KillTimer(Some(self.window), NOTICE_TIMER);
            if let Some(notice) = &notice {
                let _ = SetWindowTextW(self.notice_text, &HSTRING::from(&notice.text));
                match &notice.action {
                    Some(action) => {
                        let label = match action {
                            NoticeAction::Undo { .. } => "&Undo",
                            NoticeAction::PinToTaskbar(_) => "&Pin to taskbar",
                        };
                        let _ = SetWindowTextW(self.notice_action, &HSTRING::from(label));
                    }
                    None => {
                        SetTimer(Some(self.window), NOTICE_TIMER, 8000, None);
                    }
                }
            }
            let shown = notice.is_some();
            let focus = GetFocus();
            self.notice.replace(notice);
            self.layout();
            if focus == self.notice_action || focus == self.notice_close {
                let _ = SetFocus(Some(self.window));
            }
            let _ = InvalidateRect(Some(self.window), None, true);
            if shown {
                NotifyWinEvent(EVENT_OBJECT_LIVEREGIONCHANGED, self.notice_text, OBJID_CLIENT.0, 0);
            }
        }
    }

    fn inform(&self, text: impl Into<String>) {
        self.set_notice(Some(Notice { text: text.into(), action: None }));
    }

    fn offer(&self, text: impl Into<String>, action: NoticeAction) {
        self.set_notice(Some(Notice { text: text.into(), action: Some(action) }));
    }

    fn context_menu(&self, l: LPARAM) {
        let mut point = POINT { x: l.0 as i16 as i32, y: (l.0 >> 16) as i16 as i32 };
        if l.0 == -1 {
            let Some(row) = self.selected() else { return };
            let card = self.card(row);
            point = POINT { x: card.left + self.style.borrow().scale(64), y: card.bottom };
        } else {
            let _ = unsafe { ScreenToClient(self.list, &mut point) };
            let Some((row, _)) = self.hit(point) else { return };
            self.select(row);
        }
        self.row_menu(point, TPM_LEFTALIGN);
    }

    fn row_menu(&self, point: POINT, align: TRACK_POPUP_MENU_FLAGS) {
        let Some(row) = self.selected() else { return };
        let pinned = self.rows.borrow().get(row).is_some_and(|row| row.pinned);
        let menu = Menu::new();
        menu.item(Command::Run as usize, "&Run now\tEnter");
        menu.item(Command::Edit as usize, "&Edit…\tF2");
        menu.item(Command::Duplicate as usize, "D&uplicate\tCtrl+D");
        menu.separator();
        if pinned {
            menu.item(Command::Repair as usize, "Repair &taskbar button");
        } else {
            menu.item(Command::PinToTaskbar as usize, "&Pin to taskbar\tCtrl+P");
        }
        menu.separator();
        menu.item(Command::Delete as usize, "&Delete\tDel");
        menu.show(self.window, self.list, point, align);
    }

    fn add_menu(&self) {
        let menu = Menu::new();
        menu.item(Command::NewProgram as usize, "&Program…");
        menu.item(Command::NewScript as usize, "&Script…");
        menu.item(Command::NewShell as usize, "&Command…");
        menu.separator();
        menu.item(Command::AddFolder as usize, "&Folder in File Explorer…");
        let drives = Menu::new();
        for (index, name) in drive_names() {
            drives.item(FIRST_DRIVE_ID + index, &name);
        }
        menu.submenu(drives, "&Drive in File Explorer");
        menu.item(Command::AddBrave as usize, "&Brave profiles");
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(self.add, &mut area) };
        let point = POINT { x: area.right, y: area.bottom + self.style.borrow().scale(4) };
        menu.show(self.window, self.add, point, TPM_RIGHTALIGN);
    }

    fn execute(&self, command: Command) -> Result<()> {
        let new = |kind| self.open_editor(&Draft { kind, ..Draft::default() }, None);
        match command {
            Command::AddMenu => {
                self.add_menu();
                return Ok(());
            }
            Command::NewProgram => return new(Kind::Program),
            Command::NewScript => return new(Kind::Script),
            Command::NewShell => return new(Kind::Shell),
            Command::AddBrave => return self.add_brave_profiles(),
            Command::AddFolder => {
                return match pick(self.window, Pick::Folder)? {
                    Some(folder) => self.add_folder(&folder),
                    None => Ok(()),
                };
            }
            Command::NoticeAction => return self.act_on_notice(),
            Command::NoticeClose => {
                self.set_notice(None);
                return Ok(());
            }
            _ => {}
        }
        let Some(id) = self.selected_id() else { return Ok(()) };
        match command {
            Command::Edit => self.edit(&id)?,
            Command::Delete => self.delete(&id)?,
            Command::Duplicate => {
                let mut copy = self.store.load(&id)?.duplicate();
                copy.name.push_str(" (copy)");
                self.store.save(&copy)?;
                self.refresh(Some(&copy.id));
                self.inform("Duplicated. Edit the copy to change what it does.");
            }
            Command::Run => {
                let pin = self.store.load(&id)?;
                if !matches!(launch::launch(&pin)?, launch::Launched::Declined) {
                    self.inform(format!("Started “{}”.", pin.name));
                }
            }
            Command::PinToTaskbar => self.pin_to_taskbar(&id)?,
            Command::Repair => {
                let pin = self.store.load(&id)?;
                shortcuts::ensure(&self.store, &pin, &self.launcher)?;
                icon::notify_changed(&self.store.icon_path(&id));
                self.inform("The button’s shortcut and icon were recreated.");
            }
            _ => {}
        }
        Ok(())
    }

    fn pin_to_taskbar(&self, id: &PinId) -> Result<()> {
        self.store.load(id)?;
        let child = std::process::Command::new(&self.launcher)
            .args(["--pin", id.as_str()])
            .spawn()
            .map_err(Error::io("Could not start the pin request"))?;
        let _ = unsafe { AllowSetForegroundWindow(child.id()) };
        Ok(())
    }

    fn delete(&self, id: &PinId) -> Result<()> {
        let pin = self.store.load(id).ok();
        let pinned = !shortcuts::find_in(&pinned_to_taskbar()?, id)?.is_empty();
        if pinned
            && !ask(
                self.window,
                "This pin is on the taskbar. Unpin it there first, otherwise its button will stop \
                 working.\n\nDelete it anyway?",
            )
        {
            return Ok(());
        }
        if pin.is_none() && !ask(self.window, "Delete this damaged pin? This cannot be undone.") {
            return Ok(());
        }
        let had_shortcut = !shortcuts::find(&self.store, id)?.is_empty();
        shortcuts::delete_pin(&self.store, id)?;
        self.refresh(None);
        if let Some(pin) = pin {
            let text = format!("Deleted “{}”.", pin.name);
            self.offer(text, NoticeAction::Undo { pin: Box::new(pin), had_shortcut });
        }
        Ok(())
    }

    fn act_on_notice(&self) -> Result<()> {
        let action = self.notice.borrow_mut().take().and_then(|notice| notice.action);
        self.set_notice(None);
        match action {
            Some(NoticeAction::Undo { pin, had_shortcut }) => {
                self.store.save(&pin)?;
                if had_shortcut {
                    shortcuts::ensure(&self.store, &pin, &self.launcher)?;
                }
                self.refresh(Some(&pin.id));
            }
            Some(NoticeAction::PinToTaskbar(id)) => self.pin_to_taskbar(&id)?,
            None => {}
        }
        Ok(())
    }

    fn edit(&self, id: &PinId) -> Result<()> {
        if let Ok(pin) = self.store.load(id)
            && let Some(draft) = Draft::from_pin(&pin)
        {
            return self.open_editor(&draft, Some(&pin));
        }
        self.inform("The editor cannot show this pin, so its settings file opened in Notepad.");
        let notepad = system_directory()?.join("notepad.exe");
        std::process::Command::new(notepad)
            .arg(self.store.pin_path(id))
            .spawn()
            .map(drop)
            .map_err(Error::io("Could not open Notepad"))
    }

    fn open_editor(&self, draft: &Draft, base: Option<&Pin>) -> Result<()> {
        let saved = RefCell::new(None);
        editor::edit(self.window, draft, base, &|pin| {
            self.store.save(pin)?;
            saved.replace(Some(pin.clone()));
            Ok(())
        })?;
        let Some(pin) = saved.into_inner() else { return Ok(()) };
        self.refresh(Some(&pin.id));

        shortcuts::update(&self.store, &pin, &self.launcher)?;
        let pinned = !shortcuts::find_in(&pinned_to_taskbar()?, &pin.id)?.is_empty();
        let renamed = base.is_some_and(|base| base.name != pin.name);
        if !pinned {
            self.offer(format!("Saved “{}”.", pin.name), NoticeAction::PinToTaskbar(pin.id));
        } else if renamed {
            self.inform("Saved. To rename the taskbar button too, unpin it and pin it again.");
        } else {
            self.inform("Saved. The taskbar button already uses the new settings.");
        }
        Ok(())
    }

    fn add_folder(&self, folder: &Path) -> Result<()> {
        let pin = explorer::to_pin(folder)?;
        self.store.save(&pin)?;
        self.refresh(Some(&pin.id));
        self.offer(format!("Added “{}”.", pin.name), NoticeAction::PinToTaskbar(pin.id));
        Ok(())
    }

    fn add_brave_profiles(&self) -> Result<()> {
        let brave = brave::detect()?.ok_or_else(|| {
            Error::Unsupported(
                "Brave was not found in its usual folders. Open brave://version in Brave to see \
                 its Executable Path, then add a program with that path."
                    .into(),
            )
        })?;
        let entries = self.store.list()?;
        let known: Vec<&str> = entries
            .iter()
            .filter_map(|e| e.pin.as_ref().ok())
            .filter_map(brave::profile_of)
            .collect();
        let mut added = 0;
        for (index, profile) in brave::profiles(&brave.user_data)?.iter().enumerate() {
            if !known.contains(&profile.directory.as_str()) {
                self.store.save(&brave::to_pin(&brave, profile, index))?;
                added += 1;
            }
        }
        self.refresh(None);
        self.inform(match added {
            0 => "Every Brave profile already has a pin.".to_owned(),
            1 => "Added 1 Brave profile.".to_owned(),
            n => format!("Added {n} Brave profiles."),
        });
        Ok(())
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        let _ = unsafe { ImageList_Destroy(Some(self.spacer.get())) };
    }
}

struct Menu(HMENU);

impl Menu {
    fn new() -> Self {
        Self(unsafe { CreatePopupMenu() }.unwrap_or_default())
    }

    fn append(&self, flags: MENU_ITEM_FLAGS, id: usize, text: &str) {
        let _ = unsafe { AppendMenuW(self.0, flags, id, &HSTRING::from(text)) };
    }

    fn item(&self, id: usize, text: &str) {
        self.append(MF_STRING, id, text);
    }

    fn separator(&self) {
        self.append(MF_SEPARATOR, 0, "");
    }

    fn submenu(&self, menu: Self, text: &str) {
        self.append(MF_POPUP, menu.0.0 as usize, text);
        std::mem::forget(menu);
    }

    fn show(&self, owner: HWND, anchor: HWND, mut point: POINT, align: TRACK_POPUP_MENU_FLAGS) {
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(anchor, &mut point);
            let _ =
                TrackPopupMenuEx(self.0, align.0 | TPM_TOPALIGN.0, point.x, point.y, owner, None);
        }
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn drive_names() -> Vec<(usize, String)> {
    const FIXED: u32 = 3;
    let present = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|index| present & (1 << index) != 0)
        .map(|index| {
            let letter = (b'A' + index as u8) as char;
            let root = format!(r"{letter}:\");
            let fixed = unsafe { GetDriveTypeW(&HSTRING::from(&root)) } == FIXED;
            let name = fixed.then(|| display_name(Path::new(&root))).flatten();
            let name = name.unwrap_or_else(|| format!("{letter}:")).replace('&', "&&");
            (index, name.replace(&format!("{letter}:"), &format!("&{letter}:")))
        })
        .collect()
}

fn app_icon(instance: HINSTANCE) -> HICON {
    const ID: usize = 1;
    unsafe { LoadIconW(Some(instance), PCWSTR(ID as *const u16)) }.unwrap_or_default()
}

fn ask(owner: HWND, question: &str) -> bool {
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2;
    unsafe { MessageBoxW(Some(owner), &HSTRING::from(question), w!("PinExec"), style) == IDYES }
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    unsafe { SendMessageW(window, message, Some(WPARAM(w)), Some(LPARAM(l))) }.0
}

fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn single_line(error: &Error) -> String {
    error.to_string().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn system_directory() -> Result<PathBuf> {
    let root = std::env::var_os("SystemRoot")
        .ok_or_else(|| Error::Unsupported("The Windows folder is unknown.".into()))?;
    Ok(Path::new(&root).join("System32"))
}
