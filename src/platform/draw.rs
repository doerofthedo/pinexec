use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush, DEFAULT_CHARSET,
    DRAW_TEXT_FORMAT, DT_NOPREFIX, DeleteObject, DrawTextW, FillRect, HBRUSH, HDC, HFONT,
    OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::Graphics::GdiPlus::{
    FillModeAlternate, GdipAddPathArc, GdipClosePathFigure, GdipCreateFromHDC, GdipCreatePath,
    GdipCreatePen1, GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteGraphics, GdipDeletePath,
    GdipDeletePen, GdipDrawPath, GdipFillPath, GdipSetSmoothingMode, GdiplusStartup,
    GdiplusStartupInput, GpPath, SmoothingModeAntiAlias, UnitPixel,
};
use windows::Win32::UI::WindowsAndMessaging::{DI_NORMAL, DrawIconEx};
use windows::core::HSTRING;

use super::icon::OwnedIcon;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn colorref(self) -> COLORREF {
        COLORREF(u32::from_le_bytes([self.0, self.1, self.2, 0]))
    }

    fn argb(self) -> u32 {
        u32::from_be_bytes([255, self.0, self.1, self.2])
    }

    pub fn is_light(self) -> bool {
        5 * u32::from(self.1) + 2 * u32::from(self.0) + u32::from(self.2) > 8 * 128
    }

    pub fn mix(self, other: Self, percent: u16) -> Self {
        let mix =
            |a: u8, b: u8| ((u16::from(a) * (100 - percent) + u16::from(b) * percent) / 100) as u8;
        Self(mix(self.0, other.0), mix(self.1, other.1), mix(self.2, other.2))
    }
}

pub struct Font(HFONT);

impl Font {
    pub fn new(face: &str, pixels: i32, weight: i32) -> Self {
        Self(unsafe {
            CreateFontW(
                -pixels,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                &HSTRING::from(face),
            )
        })
    }

    pub fn handle(&self) -> HFONT {
        self.0
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

pub struct Brush(HBRUSH);

impl Brush {
    pub fn new(colour: Rgb) -> Self {
        Self(unsafe { CreateSolidBrush(colour.colorref()) })
    }

    pub fn handle(&self) -> HBRUSH {
        self.0
    }
}

impl Drop for Brush {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

pub struct Canvas {
    dc: HDC,
}

impl Canvas {
    pub unsafe fn new(dc: HDC) -> Self {
        static GDI_PLUS: OnceLock<()> = OnceLock::new();
        GDI_PLUS.get_or_init(|| {
            let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
            let mut token = 0;
            unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
        });
        Self { dc }
    }

    pub fn fill(&self, area: RECT, colour: Rgb) {
        let brush = Brush::new(colour);
        unsafe { FillRect(self.dc, &area, brush.handle()) };
    }

    pub fn fill_round(&self, area: RECT, radius: i32, colour: Rgb) {
        self.round(area, radius, |graphics, path| {
            let mut brush = std::ptr::null_mut();
            unsafe {
                GdipCreateSolidFill(colour.argb(), &mut brush);
                GdipFillPath(graphics, brush.cast(), path);
                GdipDeleteBrush(brush.cast());
            }
        });
    }

    pub fn stroke_round(&self, area: RECT, radius: i32, width: i32, colour: Rgb) {
        self.round(area, radius, |graphics, path| {
            let mut pen = std::ptr::null_mut();
            unsafe {
                GdipCreatePen1(colour.argb(), width as f32, UnitPixel, &mut pen);
                GdipDrawPath(graphics, pen, path);
                GdipDeletePen(pen);
            }
        });
    }

    fn round(
        &self,
        area: RECT,
        radius: i32,
        draw: impl FnOnce(*mut windows::Win32::Graphics::GdiPlus::GpGraphics, *mut GpPath),
    ) {
        let (left, top) = (area.left as f32, area.top as f32);
        let (right, bottom) = (area.right as f32 - 1.0, area.bottom as f32 - 1.0);
        let d = (radius * 2) as f32;
        unsafe {
            let (mut graphics, mut path) = (std::ptr::null_mut(), std::ptr::null_mut());
            GdipCreateFromHDC(self.dc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipCreatePath(FillModeAlternate, &mut path);
            GdipAddPathArc(path, left, top, d, d, 180.0, 90.0);
            GdipAddPathArc(path, right - d, top, d, d, 270.0, 90.0);
            GdipAddPathArc(path, right - d, bottom - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, left, bottom - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
            draw(graphics, path);
            GdipDeletePath(path);
            GdipDeleteGraphics(graphics);
        }
    }

    pub fn text(
        &self,
        text: &str,
        mut area: RECT,
        font: &Font,
        colour: Rgb,
        format: DRAW_TEXT_FORMAT,
    ) {
        let mut text: Vec<u16> = text.encode_utf16().collect();
        if text.is_empty() {
            return;
        }
        unsafe {
            let old = SelectObject(self.dc, font.handle().into());
            SetBkMode(self.dc, TRANSPARENT);
            SetTextColor(self.dc, colour.colorref());
            DrawTextW(self.dc, &mut text, &mut area, format | DT_NOPREFIX);
            SelectObject(self.dc, old);
        }
    }

    pub fn icon(&self, icon: &OwnedIcon, x: i32, y: i32, size: i32) {
        let _ = unsafe { DrawIconEx(self.dc, x, y, icon.handle(), size, size, 0, None, DI_NORMAL) };
    }
}
