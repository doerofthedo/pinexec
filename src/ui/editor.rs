use std::cell::{Cell, RefCell};
use std::path::Path;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, GetDC, HDC, InvalidateRect, ReleaseDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemServices::SS_ICON;
use windows::Win32::UI::Controls::Dialogs::{CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW, ChooseColorW};
use windows::Win32::UI::Controls::{
    BST_CHECKED, EM_GETCUEBANNER, EM_GETRECT, EM_SETCUEBANNER, NM_CUSTOMDRAW, NMHDR, WC_BUTTONW,
    WC_COMBOBOXW, WC_EDITW, WC_STATICW,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, w};

use super::draft::{Choice, Draft, IconKind, Kind, Shell};
use super::style::{Look, Style};
use super::{app_icon, ask, send, to_wide};
use crate::model::{Icon, Pin, ScriptAdapter, parse_colour};
use crate::platform::draw::Canvas;
use crate::platform::icon::{self, OwnedIcon};
use crate::platform::{Pick, pick, show_error};
use crate::presets::brave;
use crate::{Error, Result, launch, shortcuts};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Name,
    Kind,
    Program,
    Script,
    ScriptAdapter,
    Interpreter,
    InterpreterOptions,
    Arguments,
    Shell,
    ShellPath,
    ShellOptions,
    Command,
    WorkingDirectory,
    KeepOpen,
    Icon,
    IconFile,
    BadgeText,
    BadgeColour,
    Preview,
}

enum Input {
    Line(&'static str),
    Path(Pick, &'static str),
    Lines(i32),
    Choice(fn() -> Vec<&'static str>),
    Check(&'static str),
    Colour,
    ReadOnly(i32),
}

impl Input {
    fn is_text(&self) -> bool {
        !matches!(self, Self::Choice(_) | Self::Check(_))
    }
}

const PROGRAMS: Pick = Pick::File("Programs", "*.exe;*.com");

fn labels<T: Choice>() -> Vec<&'static str> {
    T::ALL.iter().map(|(_, label)| *label).collect()
}

const FIELDS: [(Field, &str, Input); 19] = [
    (Field::Name, "&Name", Input::Line("Shown on the taskbar")),
    (Field::Kind, "&Type", Input::Choice(labels::<Kind>)),
    (Field::Program, "&Program", Input::Path(PROGRAMS, "")),
    (Field::Script, "&Script", Input::Path(Pick::File("Scripts", "*.ps1;*.cmd;*.bat;*.py"), "")),
    (Field::ScriptAdapter, "Script t&ype", Input::Choice(labels::<ScriptAdapter>)),
    (Field::Interpreter, "Inte&rpreter", Input::Path(PROGRAMS, "The program that runs the script")),
    (Field::InterpreterOptions, "Interpreter &options\n(one per line)", Input::Lines(2)),
    (Field::Arguments, "&Arguments\n(one per line, \"\" for an empty one)", Input::Lines(4)),
    (Field::Shell, "S&hell", Input::Choice(labels::<Shell>)),
    (Field::ShellPath, "Shell &program", Input::Path(PROGRAMS, "")),
    (Field::ShellOptions, "Shell &options\n(one per line)", Input::Lines(2)),
    (Field::Command, "&Command", Input::Lines(4)),
    (Field::WorkingDirectory, "Start &in", Input::Path(Pick::Folder, "Default folder")),
    (Field::KeepOpen, "", Input::Check("&Keep the window open after the command finishes")),
    (Field::Icon, "Ico&n", Input::Choice(labels::<IconKind>)),
    (Field::IconFile, "Icon &file", Input::Path(Pick::File("Icons", "*.ico;*.exe;*.dll"), "")),
    (Field::BadgeText, "&Letter", Input::Line("One or two characters")),
    (Field::BadgeColour, "Colo&ur", Input::Colour),
    (Field::Preview, "Will run", Input::ReadOnly(3)),
];

const FIRST_FIELD_ID: usize = 100;
const FIRST_BUTTON_ID: usize = 200;
const TEST_RUN_ID: usize = 300;

const MARGIN: i32 = 16;
const LABEL_WIDTH: i32 = 150;
const INPUT_WIDTH: i32 = 480;
const BROWSE_WIDTH: i32 = 96;
const GAP: i32 = 10;
const LINE_HEIGHT: i32 = 30;
const TEXT_HEIGHT: i32 = 19;
const ICON_SIZE: i32 = 48;

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_CLIPCHILDREN.0);

struct Row {
    field: Field,
    label: HWND,
    input: HWND,
    button: Option<HWND>,
    lines: i32,
}

struct Editor<'a> {
    window: HWND,
    base: Option<&'a Pin>,
    save: &'a dyn Fn(&Pin) -> Result<()>,
    rows: Vec<Row>,
    icon_view: HWND,
    test_run: HWND,
    ok: HWND,
    cancel: HWND,
    style: RefCell<Style>,
    icon: RefCell<Option<OwnedIcon>>,
    frames: RefCell<Vec<(HWND, RECT)>>,
    initial: RefCell<Draft>,
    filling: Cell<bool>,
    done: Cell<bool>,
    saved: Cell<bool>,
}

pub fn edit(
    owner: HWND,
    draft: &Draft,
    base: Option<&Pin>,
    save: &dyn Fn(&Pin) -> Result<()>,
) -> Result<bool> {
    let title = base.map_or("New pin".to_owned(), |pin| format!("Edit {}", pin.name));
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassExW(&WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: app_icon(instance),
            lpszClassName: w!("PinExec.Editor"),
            ..Default::default()
        });
        let window = CreateWindowExW(
            WS_EX_CONTROLPARENT | WS_EX_DLGMODALFRAME,
            w!("PinExec.Editor"),
            &HSTRING::from(title),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            Some(owner),
            None,
            Some(instance),
            None,
        )?;
        let editor = match Editor::create(window, base, save) {
            Ok(editor) => editor,
            Err(e) => {
                let _ = DestroyWindow(window);
                return Err(e);
            }
        };
        editor.apply_style();
        editor.fill(draft);
        editor.initial.replace(editor.read());
        editor.update();
        editor.centre(owner);
        SetWindowLongPtrW(window, GWLP_USERDATA, &raw const editor as isize);

        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetFocus(Some(editor.rows[0].input));
        let mut message = MSG::default();
        while !editor.done.get() {
            if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
                PostQuitMessage(message.wParam.0 as i32);
                break;
            }
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        let _ = EnableWindow(owner, true);
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        let _ = DestroyWindow(window);
        Ok(editor.saved.get())
    }
}

extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let editor = unsafe { (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Editor).as_ref() };
    if let Some(editor) = editor {
        match message {
            WM_COMMAND => {
                editor.command(w.0 & 0xFFFF, (w.0 >> 16 & 0xFFFF) as u32);
                return LRESULT(0);
            }
            WM_CLOSE => {
                editor.close();
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                editor.apply_style();
                editor.update();
                return LRESULT(0);
            }
            WM_ERASEBKGND => {
                let (result, canvas) = unsafe {
                    (editor.style.borrow().erase(window, w), Canvas::new(HDC(w.0 as *mut _)))
                };
                editor.draw_frames(&canvas);
                return result;
            }
            WM_LBUTTONDOWN => {
                let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
                editor.click(x, y);
                return LRESULT(0);
            }
            WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                return unsafe { editor.style.borrow().control_colours(w, true, false) };
            }
            WM_CTLCOLORSTATIC => {
                let preview = HWND(l.0 as *mut _) == editor.input(Field::Preview);
                return unsafe { editor.style.borrow().control_colours(w, false, preview) };
            }
            WM_NOTIFY => unsafe {
                let header = &*(l.0 as *const NMHDR);
                if header.code == NM_CUSTOMDRAW {
                    let look = if header.hwndFrom == editor.ok {
                        Look::Accent
                    } else if header.hwndFrom == editor.input(Field::KeepOpen) {
                        Look::Check
                    } else {
                        Look::Standard
                    };
                    return editor.style.borrow().draw_button(l, look, None);
                }
            },
            _ => {}
        }
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

extern "system" fn hint_proc(
    input: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        let result = DefSubclassProc(input, message, w, l);
        if message == WM_PAINT && GetWindowTextLengthW(input) == 0 {
            let parent = GetParent(input).unwrap_or_default();
            let editor = GetWindowLongPtrW(parent, GWLP_USERDATA) as *const Editor;
            let mut hint = [0u16; 128];
            let buffer = hint.as_mut_ptr() as usize;
            if let Some(editor) = editor.as_ref()
                && send(input, EM_GETCUEBANNER, buffer, hint.len() as isize) != 0
            {
                let length = hint.iter().position(|c| *c == 0).unwrap_or(hint.len());
                let mut area = RECT::default();
                send(input, EM_GETRECT, 0, &raw mut area as isize);
                let style = editor.style.borrow();
                let _ = HideCaret(Some(input));
                let dc = GetDC(Some(input));
                let canvas = Canvas::new(dc);
                canvas.fill(area, style.theme.card);
                let text = String::from_utf16_lossy(&hint[..length]);
                let format = DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS;
                canvas.text(&text, area, &style.body, style.theme.secondary, format);
                ReleaseDC(Some(input), dc);
                let _ = ShowCaret(Some(input));
            }
        } else if message == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(input, Some(hint_proc), 0);
        }
        result
    }
}

impl<'a> Editor<'a> {
    fn create(
        window: HWND,
        base: Option<&'a Pin>,
        save: &'a dyn Fn(&Pin) -> Result<()>,
    ) -> Result<Self> {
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
                None,
                None,
            )
        };
        let tab = WS_TABSTOP.0;
        let line = tab | ES_AUTOHSCROLL as u32;
        let lines = (ES_MULTILINE | ES_AUTOVSCROLL) as u32 | WS_VSCROLL.0;
        let mut rows = Vec::new();
        for (index, (field, label, input)) in FIELDS.iter().enumerate() {
            let id = FIRST_FIELD_ID + index;
            let label = child(WC_STATICW, label, 0, 0)?;
            let mut height = 1;
            let mut button = None;
            let hint = |input: HWND, hint: &str| {
                let hint = to_wide(hint);
                send(input, EM_SETCUEBANNER, 1, hint.as_ptr() as isize);
                let _ = unsafe { SetWindowSubclass(input, Some(hint_proc), 0, 0) };
            };
            let input = match input {
                Input::Line(text) => {
                    let input = child(WC_EDITW, "", line, id)?;
                    hint(input, text);
                    input
                }
                Input::Path(_, text) => {
                    let input = child(WC_EDITW, "", line, id)?;
                    hint(input, text);
                    button = Some("Browse…");
                    input
                }
                Input::Colour => {
                    button = Some("Choose…");
                    child(WC_EDITW, "", line, id)?
                }
                Input::Lines(count) => {
                    height = *count;
                    child(WC_EDITW, "", tab | lines | ES_WANTRETURN as u32, id)?
                }
                Input::ReadOnly(count) => {
                    height = *count;
                    child(WC_EDITW, "", tab | lines | ES_READONLY as u32, id)?
                }
                Input::Check(text) => child(WC_BUTTONW, text, tab | BS_AUTOCHECKBOX as u32, id)?,
                Input::Choice(options) => {
                    let input = child(WC_COMBOBOXW, "", tab | CBS_DROPDOWNLIST as u32, id)?;
                    for option in options() {
                        let option = to_wide(option);
                        send(input, CB_ADDSTRING, 0, option.as_ptr() as isize);
                    }
                    input
                }
            };
            let button = button
                .map(|text| child(WC_BUTTONW, text, tab, FIRST_BUTTON_ID + index))
                .transpose()?;
            rows.push(Row { field: *field, label, input, button, lines: height });
        }
        let visible = tab | WS_VISIBLE.0;
        Ok(Self {
            window,
            base,
            save,
            rows,
            icon_view: child(WC_STATICW, "", SS_ICON.0 | WS_VISIBLE.0, 0)?,
            test_run: child(WC_BUTTONW, "R&un once", visible, TEST_RUN_ID)?,
            ok: child(WC_BUTTONW, "Save", visible | BS_DEFPUSHBUTTON as u32, IDOK.0 as usize)?,
            cancel: child(WC_BUTTONW, "Cancel", visible, IDCANCEL.0 as usize)?,
            style: RefCell::new(Style::new(unsafe { GetDpiForWindow(window) })),
            icon: RefCell::default(),
            frames: RefCell::default(),
            initial: RefCell::default(),
            filling: Cell::new(false),
            done: Cell::new(false),
            saved: Cell::new(false),
        })
    }

    fn input(&self, field: Field) -> HWND {
        self.rows.iter().find(|row| row.field == field).map(|row| row.input).unwrap_or_default()
    }

    fn text(&self, field: Field) -> String {
        let input = self.input(field);
        let text = unsafe {
            let mut buffer = vec![0u16; GetWindowTextLengthW(input) as usize + 1];
            let length = GetWindowTextW(input, &mut buffer) as usize;
            String::from_utf16_lossy(&buffer[..length])
        };
        text.replace("\r\n", "\n")
    }

    fn set_text(&self, field: Field, text: &str) {
        let text = HSTRING::from(text.replace('\n', "\r\n"));
        let _ = unsafe { SetWindowTextW(self.input(field), &text) };
    }

    fn choice<T: Choice>(&self, field: Field) -> T {
        T::from_index(send(self.input(field), CB_GETCURSEL, 0, 0).max(0) as usize)
    }

    fn read(&self) -> Draft {
        Draft {
            name: self.text(Field::Name),
            kind: self.choice(Field::Kind),
            program: self.text(Field::Program),
            script: self.text(Field::Script),
            script_adapter: self.choice(Field::ScriptAdapter),
            interpreter: self.text(Field::Interpreter),
            interpreter_options: self.text(Field::InterpreterOptions),
            arguments: self.text(Field::Arguments),
            shell: self.choice(Field::Shell),
            shell_path: self.text(Field::ShellPath),
            shell_options: self.text(Field::ShellOptions),
            command: self.text(Field::Command),
            working_directory: self.text(Field::WorkingDirectory),
            keep_open: send(self.input(Field::KeepOpen), BM_GETCHECK, 0, 0)
                == BST_CHECKED.0 as isize,
            icon: self.choice(Field::Icon),
            icon_file: self.text(Field::IconFile),
            badge_text: self.text(Field::BadgeText),
            badge_colour: self.text(Field::BadgeColour),
        }
    }

    fn fill(&self, draft: &Draft) {
        self.filling.set(true);
        for (field, text) in [
            (Field::Name, &draft.name),
            (Field::Program, &draft.program),
            (Field::Script, &draft.script),
            (Field::Interpreter, &draft.interpreter),
            (Field::InterpreterOptions, &draft.interpreter_options),
            (Field::Arguments, &draft.arguments),
            (Field::ShellPath, &draft.shell_path),
            (Field::ShellOptions, &draft.shell_options),
            (Field::Command, &draft.command),
            (Field::WorkingDirectory, &draft.working_directory),
            (Field::IconFile, &draft.icon_file),
            (Field::BadgeText, &draft.badge_text),
            (Field::BadgeColour, &draft.badge_colour),
        ] {
            if self.text(field) != *text {
                self.set_text(field, text);
            }
        }
        for (field, index) in [
            (Field::Kind, draft.kind.index()),
            (Field::ScriptAdapter, draft.script_adapter.index()),
            (Field::Shell, draft.shell.index()),
            (Field::Icon, draft.icon.index()),
        ] {
            send(self.input(field), CB_SETCURSEL, index, 0);
        }
        send(self.input(Field::KeepOpen), BM_SETCHECK, usize::from(draft.keep_open), 0);
        self.filling.set(false);
    }

    fn command(&self, id: usize, notification: u32) {
        if id == IDCANCEL.0 as usize {
            return self.close();
        }
        if id == IDOK.0 as usize || id == TEST_RUN_ID {
            let result = if id == TEST_RUN_ID { self.test() } else { self.save() };
            if let Err(e) = result {
                show_error(Some(self.window), &e.to_string());
            }
            return;
        }
        if self.filling.get() {
            return;
        }
        if (FIRST_BUTTON_ID..FIRST_BUTTON_ID + FIELDS.len()).contains(&id) {
            if notification == BN_CLICKED {
                self.browse(id - FIRST_BUTTON_ID);
            }
        } else if let Some((field, _, input)) = FIELDS.get(id.wrapping_sub(FIRST_FIELD_ID)) {
            if input.is_text() && matches!(notification, EN_SETFOCUS | EN_KILLFOCUS) {
                return self.focus_changed(self.input(*field));
            }
            let changed = match input {
                Input::Choice(_) => notification == CBN_SELCHANGE,
                Input::Check(_) => notification == BN_CLICKED,
                Input::ReadOnly(_) => false,
                _ => notification == EN_CHANGE,
            };
            if changed {
                self.changed(*field);
            }
        }
    }

    fn changed(&self, field: Field) {
        let mut draft = self.read();
        match field {
            Field::Shell => draft.suggest_shell(),
            Field::ScriptAdapter => {
                let extension = Path::new(&draft.script)
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                draft.suggest_interpreter(&extension);
            }
            Field::Icon if draft.badge_text.is_empty() => {
                draft.badge_text = shortcuts::first_letter(&draft.name);
            }
            _ => {}
        }
        self.fill(&draft);
        self.update();
    }

    fn browse(&self, index: usize) {
        let (field, _, input) = &FIELDS[index];
        match input {
            Input::Path(what, _) => match pick(self.window, *what) {
                Ok(Some(path)) => {
                    let mut draft = self.read();
                    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                    let path = path.to_string_lossy().into_owned();
                    match field {
                        Field::Program => draft.program = path,
                        Field::Script => {
                            draft.script = path;
                            draft.suggest_for_script();
                        }
                        Field::Interpreter => draft.interpreter = path,
                        Field::ShellPath => draft.shell_path = path,
                        Field::WorkingDirectory => draft.working_directory = path,
                        _ => draft.icon_file = path,
                    }
                    if draft.name.is_empty() && matches!(field, Field::Program | Field::Script) {
                        draft.name = name.unwrap_or_default();
                    }
                    self.fill(&draft);
                    self.update();
                }
                Ok(None) => {}
                Err(e) => show_error(Some(self.window), &e.to_string()),
            },
            _ => self.choose_colour(),
        }
    }

    fn choose_colour(&self) {
        let [r, g, b] = parse_colour(self.text(Field::BadgeColour).trim()).unwrap_or_default();
        let mut custom = [COLORREF(0x00FF_FFFF); 16];
        let mut dialog = CHOOSECOLORW {
            lStructSize: size_of::<CHOOSECOLORW>() as u32,
            hwndOwner: self.window,
            rgbResult: COLORREF(u32::from_le_bytes([r, g, b, 0])),
            lpCustColors: custom.as_mut_ptr(),
            Flags: CC_RGBINIT | CC_FULLOPEN,
            ..Default::default()
        };
        if unsafe { ChooseColorW(&mut dialog) }.as_bool() {
            let [r, g, b, _] = dialog.rgbResult.0.to_le_bytes();
            self.set_text(Field::BadgeColour, &format!("#{r:02X}{g:02X}{b:02X}"));
        }
    }

    fn test(&self) -> Result<()> {
        launch::launch(&self.read().to_pin(self.base)?).map(drop)
    }

    fn save(&self) -> Result<()> {
        let mut pin = self.read().to_pin(self.base)?;
        launch::plan(&pin)?;
        if let Icon::File { path } = &pin.icon
            && self.base.is_none_or(|base| base.icon != pin.icon)
            && icon::extract(path, 0, ICON_SIZE).is_none()
        {
            return Err(Error::Unsupported(
                "Icon file: choose an .ico file, or a program that has an icon.".into(),
            ));
        }
        if self.base.is_some_and(|base| !brave::still_matches(base, &pin)) {
            if !ask(
                self.window,
                "This pin no longer opens the Brave profile it was made for.\n\nTurn it into an \
                 ordinary program pin?",
            ) {
                return Ok(());
            }
            pin.preset = None;
            pin.required_directories.clear();
        }
        (self.save)(&pin)?;
        self.saved.set(true);
        self.done.set(true);
        Ok(())
    }

    fn close(&self) {
        let unchanged = *self.initial.borrow() == self.read();
        if unchanged || ask(self.window, "Discard your changes?") {
            self.done.set(true);
        }
    }

    fn update(&self) {
        let draft = self.read();
        let pin = draft.to_pin(self.base);
        let preview = match pin.as_ref().map(launch::plan) {
            Ok(Ok(plan)) => {
                format!("{}\nin {}", plan.display(), plan.working_directory.display())
            }
            Ok(Err(e)) => e.to_string(),
            Err(e) => e.to_string(),
        };
        self.filling.set(true);
        self.set_text(Field::Preview, &preview);
        self.filling.set(false);

        let size = ICON_SIZE * unsafe { GetDpiForWindow(self.window) } as i32 / 96;
        let icon = pin.ok().and_then(|pin| shortcuts::display_icon(&pin, size).ok());
        let handle = icon.as_ref().map(|i| i.handle().0 as usize).unwrap_or_default();
        send(self.icon_view, STM_SETICON, handle, 0);
        self.icon.replace(icon);
        self.layout(&draft);
    }

    fn apply_style(&self) {
        let new = Style::new(unsafe { GetDpiForWindow(self.window) });
        new.apply_to_window(self.window);
        let buttons = [self.test_run, self.ok, self.cancel];
        let fields = self.rows.iter().flat_map(|r| [Some(r.label), Some(r.input), r.button]);
        for control in fields.flatten().chain(buttons) {
            send(control, WM_SETFONT, new.body.handle().0 as usize, 1);
        }
        for row in &self.rows {
            new.apply_to_control(row.input, row.lines == 1);
        }
        self.style.replace(new);
    }

    fn draw_frames(&self, canvas: &Canvas) {
        let style = self.style.borrow();
        let theme = &style.theme;
        let focus = unsafe { GetFocus() };
        for (input, frame) in self.frames.borrow().iter() {
            let editable = *input != self.input(Field::Preview);
            let radius = style.scale(4);
            canvas.fill_round(*frame, radius, if editable { theme.card } else { theme.background });
            if *input == focus {
                canvas.stroke_round(*frame, radius, style.scale(2), theme.accent);
            } else {
                let colour = if editable { theme.border.mix(theme.text, 30) } else { theme.border };
                canvas.stroke_round(*frame, radius, 1, colour);
            }
        }
    }

    fn focus_changed(&self, input: HWND) {
        if let Some((_, frame)) = self.frames.borrow().iter().find(|(own, _)| *own == input) {
            let _ = unsafe { InvalidateRect(Some(self.window), Some(frame), true) };
        }
    }

    fn click(&self, x: i32, y: i32) {
        let inside = |area: &RECT| {
            (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
        };
        let hit = self.frames.borrow().iter().find(|(_, frame)| inside(frame)).map(|(own, _)| *own);
        if let Some(input) = hit {
            let _ = unsafe { SetFocus(Some(input)) };
        }
    }

    fn layout(&self, draft: &Draft) {
        unsafe {
            let dpi = GetDpiForWindow(self.window);
            let s = |v: i32| v * dpi as i32 / 96;
            let place = |control: HWND, x: i32, y: i32, width: i32, height: i32| {
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(control, None, s(x), s(y), s(width), s(height), flags);
            };
            let left = MARGIN + LABEL_WIDTH;
            let right = left + INPUT_WIDTH;
            let mut y = MARGIN;
            let mut frames = Vec::new();
            for row in &self.rows {
                let controls = [Some(row.label), Some(row.input), row.button];
                if !is_visible(row.field, draft) {
                    for control in controls.into_iter().flatten() {
                        let _ = ShowWindow(control, SW_HIDE);
                    }
                    continue;
                }
                let height = match row.lines {
                    1 => LINE_HEIGHT,
                    lines => lines * TEXT_HEIGHT + 10,
                };
                place(row.label, MARGIN, y + 4, LABEL_WIDTH - GAP, height.max(LINE_HEIGHT) - 4);
                let button = if row.button.is_some() { BROWSE_WIDTH + GAP } else { 0 };
                let width = INPUT_WIDTH - button;
                if matches!(FIELDS.iter().find(|f| f.0 == row.field), Some((_, _, input)) if input.is_text())
                {
                    place(row.input, left + 6, y + 5, width - 10, height - 10);
                    let (right, bottom) = (s(left + width), s(y + height));
                    frames.push((row.input, RECT { left: s(left), top: s(y), right, bottom }));
                } else {
                    place(row.input, left, y, width, height);
                }
                if let Some(button) = row.button {
                    place(button, right - BROWSE_WIDTH, y - 1, BROWSE_WIDTH, LINE_HEIGHT + 2);
                }
                y += height + GAP;
            }
            if *self.frames.borrow() != frames {
                self.frames.replace(frames);
                let _ = InvalidateRect(Some(self.window), None, true);
            }
            y += GAP;
            place(self.icon_view, MARGIN, y - GAP, ICON_SIZE, ICON_SIZE);
            let button = |control, from_right: i32| {
                let x = right - from_right * (BROWSE_WIDTH + 10 + GAP) + GAP;
                place(control, x, y + 6, BROWSE_WIDTH + 10, 30);
            };
            button(self.test_run, 3);
            button(self.ok, 2);
            button(self.cancel, 1);

            let mut area =
                RECT { left: 0, top: 0, right: s(right + MARGIN), bottom: s(y + 36 + MARGIN) };
            let _ = AdjustWindowRectExForDpi(&mut area, STYLE, false, WS_EX_DLGMODALFRAME, dpi);
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let flags = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(self.window, None, 0, 0, width, height, flags);
        }
    }

    fn centre(&self, owner: HWND) {
        unsafe {
            let (mut outer, mut own) = (RECT::default(), RECT::default());
            if GetWindowRect(owner, &mut outer).is_ok()
                && GetWindowRect(self.window, &mut own).is_ok()
            {
                let x = (outer.left + outer.right - (own.right - own.left)) / 2;
                let y = (outer.top + outer.bottom - (own.bottom - own.top)) / 2;
                let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
                let flags = SWP_NOSIZE | SWP_NOZORDER;
                let _ = SetWindowPos(self.window, None, x, y.max(top), 0, 0, flags);
            }
        }
    }
}

fn is_visible(field: Field, draft: &Draft) -> bool {
    match field {
        Field::Name | Field::Kind | Field::WorkingDirectory | Field::Icon | Field::Preview => true,
        Field::Program => draft.kind == Kind::Program,
        Field::Script | Field::ScriptAdapter | Field::Interpreter | Field::InterpreterOptions => {
            draft.kind == Kind::Script
        }
        Field::Arguments => draft.kind != Kind::Shell,
        Field::Shell | Field::ShellPath | Field::Command => draft.kind == Kind::Shell,
        Field::ShellOptions => draft.kind == Kind::Shell && draft.shell == Shell::Custom,
        Field::KeepOpen => draft.can_keep_open(),
        Field::IconFile => draft.icon == IconKind::File,
        Field::BadgeText | Field::BadgeColour => draft.icon == IconKind::Badge,
    }
}
