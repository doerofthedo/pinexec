use windows::UI::ViewManagement::{UIColorType, UISettings};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, GetSysColor,
    HDC, SYS_COLOR_INDEX, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::{
    BST_CHECKED, CDDS_PREPAINT, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDIS_SHOWKEYBOARDCUES,
    CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NMCUSTOMDRAW, SetWindowTheme,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, GetWindowTextLengthW, GetWindowTextW, SPI_GETHIGHCONTRAST, SendMessageW,
    SystemParametersInfoW,
};
use windows::core::{PCSTR, PCWSTR, w};

use crate::platform::draw::{Brush, Canvas, Font, Rgb};

pub mod glyph {
    pub const ADD: &str = "\u{E710}";
    pub const CHECK: &str = "\u{E73E}";
    pub const CLOSE: &str = "\u{E711}";
    pub const EDIT: &str = "\u{E70F}";
    pub const MORE: &str = "\u{E712}";
    pub const PIN: &str = "\u{E718}";
    pub const PINNED: &str = "\u{E841}";
    pub const PLAY: &str = "\u{F5B0}";
    pub const WARNING: &str = "\u{E7BA}";
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub dark: bool,
    pub background: Rgb,
    pub card: Rgb,
    pub border: Rgb,
    pub text: Rgb,
    pub secondary: Rgb,
    pub accent: Rgb,
    pub on_accent: Rgb,
    pub warning: Rgb,
}

impl Theme {
    pub fn current() -> Self {
        if high_contrast() {
            return Self::high_contrast();
        }
        let settings = UISettings::new().ok();
        let system = |kind| {
            let colour = settings.as_ref()?.GetColorValue(kind).ok()?;
            Some(Rgb(colour.R, colour.G, colour.B))
        };
        let dark = system(UIColorType::Foreground).is_some_and(Rgb::is_light);
        let shade = if dark { UIColorType::AccentLight2 } else { UIColorType::AccentDark1 };
        let accent = system(shade).unwrap_or(Rgb(0x00, 0x5F, 0xB8));
        let on_accent = if accent.is_light() { Rgb(0, 0, 0) } else { Rgb(255, 255, 255) };
        if dark {
            Self {
                dark,
                background: Rgb(0x20, 0x20, 0x20),
                card: Rgb(0x2D, 0x2D, 0x2D),
                border: Rgb(0x3C, 0x3C, 0x3C),
                text: Rgb(0xFF, 0xFF, 0xFF),
                secondary: Rgb(0xC5, 0xC5, 0xC5),
                accent,
                on_accent,
                warning: Rgb(0xFC, 0xE1, 0x00),
            }
        } else {
            Self {
                dark,
                background: Rgb(0xF3, 0xF3, 0xF3),
                card: Rgb(0xFF, 0xFF, 0xFF),
                border: Rgb(0xE0, 0xE0, 0xE0),
                text: Rgb(0x1B, 0x1B, 0x1B),
                secondary: Rgb(0x5D, 0x5D, 0x5D),
                accent,
                on_accent,
                warning: Rgb(0x9D, 0x5D, 0x00),
            }
        }
    }

    fn high_contrast() -> Self {
        let system = |index: SYS_COLOR_INDEX| {
            let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
            Rgb(r, g, b)
        };
        let text = system(COLOR_WINDOWTEXT);
        Self {
            dark: text.is_light(),
            background: system(COLOR_WINDOW),
            card: system(COLOR_BTNFACE),
            border: system(COLOR_BTNTEXT),
            text,
            secondary: text,
            accent: system(COLOR_HIGHLIGHT),
            on_accent: system(COLOR_HIGHLIGHTTEXT),
            warning: text,
        }
    }
}

fn high_contrast() -> bool {
    let mut info =
        HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            Default::default(),
        )
    };
    result.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Standard,
    Accent,
    Glyph(&'static str),
    Check,
}

pub struct Style {
    pub theme: Theme,
    dpi: i32,
    pub body: Font,
    pub strong: Font,
    pub caption: Font,
    pub title: Font,
    pub glyph: Font,
    background: Brush,
    field: Brush,
}

impl Style {
    pub fn new(dpi: u32) -> Self {
        let theme = Theme::current();
        let dpi = dpi as i32;
        let font = |face, size: i32, weight| Font::new(face, size * dpi / 96, weight);
        Self {
            theme,
            dpi,
            body: font("Segoe UI Variable Text", 14, 400),
            strong: font("Segoe UI Variable Text", 14, 600),
            caption: font("Segoe UI Variable Small", 12, 400),
            title: font("Segoe UI Variable Display", 20, 600),
            glyph: font("Segoe Fluent Icons", 16, 400),
            background: Brush::new(theme.background),
            field: Brush::new(theme.card),
        }
    }

    pub fn scale(&self, value: i32) -> i32 {
        value * self.dpi / 96
    }

    pub fn apply_to_window(&self, window: HWND) {
        let dark = i32::from(self.theme.dark);
        let _ = unsafe {
            DwmSetWindowAttribute(
                window,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                size_of::<i32>() as u32,
            )
        };
    }

    pub fn apply_to_control(&self, control: HWND, field: bool) {
        let name = match (self.theme.dark, field) {
            (true, true) => w!("DarkMode_CFD"),
            (true, false) => w!("DarkMode_Explorer"),
            (false, true) => w!("CFD"),
            (false, false) => w!("Explorer"),
        };
        let _ = unsafe { SetWindowTheme(control, name, PCWSTR::null()) };
    }

    pub unsafe fn control_colours(&self, w: WPARAM, field: bool, secondary: bool) -> LRESULT {
        let (back, brush) = if field {
            (self.theme.card, &self.field)
        } else {
            (self.theme.background, &self.background)
        };
        let text = if secondary { self.theme.secondary } else { self.theme.text };
        let dc = HDC(w.0 as *mut _);
        unsafe {
            SetTextColor(dc, text.colorref());
            SetBkColor(dc, back.colorref());
        }
        LRESULT(brush.handle().0 as isize)
    }

    pub unsafe fn erase(&self, window: HWND, w: WPARAM) -> LRESULT {
        let mut area = RECT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(window, &mut area);
            Canvas::new(HDC(w.0 as *mut _)).fill(area, self.theme.background);
        }
        LRESULT(1)
    }

    pub unsafe fn draw_button(&self, l: LPARAM, look: Look, glyph: Option<&str>) -> LRESULT {
        let info = unsafe { &*(l.0 as *const NMCUSTOMDRAW) };
        if info.dwDrawStage != CDDS_PREPAINT {
            return LRESULT(CDRF_DODEFAULT as isize);
        }
        let canvas = unsafe { Canvas::new(info.hdc) };
        let control = info.hdr.hwndFrom;
        let theme = &self.theme;
        let hot = info.uItemState.contains(CDIS_HOT);
        let pressed = info.uItemState.contains(CDIS_SELECTED);
        let text = window_text(control);
        let area = info.rc;
        canvas.fill(area, theme.background);

        if look == Look::Check {
            let state = unsafe { SendMessageW(control, BM_GETCHECK, None, None) };
            self.draw_check(&canvas, area, &text, state.0 == BST_CHECKED.0 as isize, hot);
        } else {
            let radius = self.scale(4);
            let (fill, colour) = match look {
                Look::Accent if pressed => {
                    (theme.accent.mix(theme.background, 20), theme.on_accent)
                }
                Look::Accent if hot => (theme.accent.mix(theme.background, 10), theme.on_accent),
                Look::Accent => (theme.accent, theme.on_accent),
                Look::Glyph(_) if !hot && !pressed => (theme.background, theme.secondary),
                _ if pressed => (theme.card.mix(theme.text, 3), theme.secondary),
                _ if hot => (theme.card.mix(theme.text, 7), theme.text),
                _ => (theme.card, theme.text),
            };
            canvas.fill_round(area, radius, fill);
            if look == Look::Standard {
                canvas.stroke_round(area, radius, 1, theme.border);
            }
            let centred = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
            if let Look::Glyph(symbol) = look {
                canvas.text(symbol, area, &self.glyph, colour, centred);
            } else if let Some(glyph) = glyph {
                let symbol = RECT { right: area.left + self.scale(38), ..area };
                canvas.text(glyph, symbol, &self.glyph, colour, centred);
                let label = RECT { left: symbol.right - self.scale(4), ..area };
                canvas.text(&text, label, &self.body, colour, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
            } else {
                canvas.text(&text, area, &self.body, colour, centred | DT_END_ELLIPSIS);
            }
        }
        if info.uItemState.contains(CDIS_FOCUS) && info.uItemState.contains(CDIS_SHOWKEYBOARDCUES) {
            canvas.stroke_round(area, self.scale(4), self.scale(2), theme.text);
        }
        LRESULT(CDRF_SKIPDEFAULT as isize)
    }

    fn draw_check(&self, canvas: &Canvas, area: RECT, text: &str, checked: bool, hot: bool) {
        let theme = &self.theme;
        let size = self.scale(20);
        let top = (area.top + area.bottom - size) / 2;
        let square = RECT { left: area.left, top, right: area.left + size, bottom: top + size };
        if checked {
            canvas.fill_round(square, self.scale(4), theme.accent);
            let format = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
            canvas.text(glyph::CHECK, square, &self.glyph, theme.on_accent, format);
        } else {
            let fill = if hot { theme.card.mix(theme.text, 7) } else { theme.card };
            canvas.fill_round(square, self.scale(4), fill);
            canvas.stroke_round(square, self.scale(4), 1, theme.secondary);
        }
        let label = RECT { left: square.right + self.scale(8), ..area };
        canvas.text(text, label, &self.body, theme.text, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    }
}

fn window_text(window: HWND) -> String {
    let text = unsafe {
        let mut buffer = vec![0u16; GetWindowTextLengthW(window) as usize + 1];
        let length = GetWindowTextW(window, &mut buffer) as usize;
        String::from_utf16_lossy(&buffer[..length])
    };
    text.replace('&', "")
}

pub fn allow_dark_mode() {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const ALLOW_DARK: i32 = 1;
    unsafe {
        let Ok(library) = LoadLibraryExW(w!("uxtheme.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
        else {
            return;
        };
        if let Some(function) = GetProcAddress(library, PCSTR(SET_PREFERRED_APP_MODE as *const u8))
        {
            let function: extern "system" fn(i32) -> i32 = std::mem::transmute(function);
            function(ALLOW_DARK);
        }
    }
}
