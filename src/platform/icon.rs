use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CENTER,
    DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, FW_SEMIBOLD,
    GdiFlush, GetDIBits, HBITMAP, HDC, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::UI::Shell::{
    SHDefExtractIconW, SHFILEINFOW, SHGFI_ICONLOCATION, SHGetFileInfoW, SHUpdateImageW,
    Shell_GetCachedImageIndexW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, GetIconInfo, HICON, ICONINFO, LR_DEFAULTCOLOR,
};
use windows::core::{PCWSTR, w};

use super::wide;
use crate::Result;

const SIZES: [i32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

pub struct OwnedIcon(HICON);

impl OwnedIcon {
    pub fn handle(&self) -> HICON {
        self.0
    }
}

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

pub fn badge_icon(text: &str, colour: [u8; 3], size: i32) -> Result<OwnedIcon> {
    let image = dib(size, &render(text, colour, size)?);
    let icon =
        unsafe { CreateIconFromResourceEx(&image, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR) };
    Ok(OwnedIcon(icon?))
}

pub fn location(path: &Path) -> Option<(PathBuf, i32)> {
    let mut info = SHFILEINFOW::default();
    let path = wide(path);
    let size = size_of::<SHFILEINFOW>() as u32;
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(path.as_ptr()),
            Default::default(),
            Some(&mut info),
            size,
            SHGFI_ICONLOCATION,
        )
    };
    let length = info.szDisplayName.iter().position(|c| *c == 0)?;
    let file = PathBuf::from(String::from_utf16(&info.szDisplayName[..length]).ok()?);
    (result != 0 && file.is_absolute()).then_some((file, info.iIcon))
}

pub fn extract(path: &Path, index: i32, size: i32) -> Option<OwnedIcon> {
    let path = wide(path);
    let mut icon = HICON::default();
    let result = unsafe {
        SHDefExtractIconW(PCWSTR(path.as_ptr()), index, 0, Some(&mut icon), None, size as u32)
    };
    (result.is_ok() && !icon.is_invalid()).then_some(OwnedIcon(icon))
}

pub fn convert(path: &Path, index: i32) -> Option<Vec<u8>> {
    let images = SIZES
        .iter()
        .map(|&size| Some((size, dib(size, &pixels(&extract(path, index, size)?, size)?))))
        .collect::<Option<Vec<_>>>()?;
    Some(assemble(images))
}

pub fn is_ico(content: &[u8]) -> bool {
    matches!(content, [0, 0, 1, 0, count_low, count_high, ..] if (*count_low, *count_high) != (0, 0))
}

pub fn notify_changed(path: &Path) {
    let path = wide(path);
    let path = PCWSTR(path.as_ptr());
    unsafe {
        let index = Shell_GetCachedImageIndexW(path, 0, 0);
        SHUpdateImageW(path, 0, 0, index);
    }
}

fn pixels(icon: &OwnedIcon, size: i32) -> Option<Vec<[u8; 4]>> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(icon.handle(), &mut info).ok()?;
        let dc = CreateCompatibleDC(None);
        let colour = read_bitmap(dc, info.hbmColor, size);
        let mask = read_bitmap(dc, info.hbmMask, size);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let (mut colour, mask) = (colour?, mask?);
        if colour.iter().all(|p| p[3] == 0) {
            for (pixel, mask) in colour.iter_mut().zip(mask) {
                pixel[3] = if mask[0] == 0 { 255 } else { 0 };
            }
        }
        Some(colour)
    }
}

unsafe fn read_bitmap(dc: HDC, bitmap: HBITMAP, size: i32) -> Option<Vec<[u8; 4]>> {
    let mut out = vec![[0u8; 4]; (size * size) as usize];
    let mut info = bitmap_info(size);
    let rows = unsafe {
        GetDIBits(
            dc,
            bitmap,
            0,
            size as u32,
            Some(out.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };
    (rows == size).then_some(out)
}

fn bitmap_info(size: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size,
            biHeight: -size,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn badge(text: &str, colour: [u8; 3]) -> Result<Vec<u8>> {
    let images = SIZES
        .iter()
        .map(|&size| Ok((size, dib(size, &render(text, colour, size)?))))
        .collect::<Result<Vec<_>>>()?;
    Ok(assemble(images))
}

fn assemble(images: Vec<(i32, Vec<u8>)>) -> Vec<u8> {
    let mut file = Vec::new();
    file.extend([0u16, 1, images.len() as u16].iter().flat_map(|v| v.to_le_bytes()));
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, image) in &images {
        let size = *size as u8;
        file.extend([size, size, 0, 0, 1, 0, 32, 0]);
        file.extend((image.len() as u32).to_le_bytes());
        file.extend(offset.to_le_bytes());
        offset += image.len() as u32;
    }
    for (_, image) in images {
        file.extend(image);
    }
    file
}

fn dib(size: i32, top_down: &[[u8; 4]]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in [40, size, size * 2] {
        out.extend(field.to_le_bytes());
    }
    out.extend([1u8, 0, 32, 0]);
    out.extend([0u8; 24]);
    for row in top_down.rchunks(size as usize) {
        out.extend(row.iter().flatten());
    }
    let mask_row = (size as usize).div_ceil(32) * 4;
    out.extend(std::iter::repeat_n(0u8, mask_row * size as usize));
    out
}

fn render(text: &str, [r, g, b]: [u8; 3], size: i32) -> Result<Vec<[u8; 4]>> {
    let coverage = text_coverage(text, size)?;
    let pixels = coverage.into_iter().enumerate().map(|(i, ink)| {
        let (x, y) = (i as i32 % size, i as i32 / size);
        let mix = |c: u8| (c as f32 + (255.0 - c as f32) * ink as f32 / 255.0).round() as u8;
        [mix(b), mix(g), mix(r), (corner_alpha(x, y, size) * 255.0).round() as u8]
    });
    Ok(pixels.collect())
}

fn corner_alpha(x: i32, y: i32, size: i32) -> f32 {
    let half = size as f32 / 2.0;
    let radius = size as f32 * 0.2;
    let outside = |v: i32| ((v as f32 + 0.5 - half).abs() - (half - radius)).max(0.0);
    (radius - outside(x).hypot(outside(y)) + 0.5).clamp(0.0, 1.0)
}

fn text_coverage(text: &str, size: i32) -> Result<Vec<u8>> {
    let scale = if text.chars().count() > 1 { 0.58 } else { 0.78 };
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let info = bitmap_info(size);
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        let dc = CreateCompatibleDC(None);
        let font = CreateFontW(
            -(size as f32 * scale) as i32,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old_bitmap = SelectObject(dc, bitmap.into());
        let old_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let mut area = RECT { left: 0, top: 0, right: size, bottom: size };
        DrawTextW(dc, &mut text, &mut area, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        let _ = GdiFlush();
        let pixels = std::slice::from_raw_parts(bits.cast::<[u8; 4]>(), (size * size) as usize);
        let coverage = pixels.iter().map(|p| p[1]).collect();
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        Ok(coverage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_files_are_consistent() {
        let ico = badge("Ā", [0x17, 0x53, 0xA8]).unwrap();
        let u32_at = |at: usize| u32::from_le_bytes(ico[at..at + 4].try_into().unwrap()) as usize;
        let mut expected = 6 + 16 * SIZES.len();
        for i in 0..SIZES.len() {
            let entry = 6 + 16 * i;
            assert_eq!(u32_at(entry + 12), expected);
            expected += u32_at(entry + 8);
        }
        assert_eq!(ico.len(), expected);
    }

    #[test]
    fn program_icons_are_converted() {
        let explorer = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        assert!(is_ico(&convert(&explorer, 0).unwrap()));
        let icon = extract(&explorer, 0, 32).unwrap();
        assert!(pixels(&icon, 32).unwrap().iter().any(|p| p[3] == 255));
        assert!(convert(Path::new(r"C:\missing.exe"), 0).is_none());
    }

    #[test]
    fn drives_have_the_icon_that_explorer_shows() {
        let _com = crate::platform::Com::initialise().unwrap();
        let drive = format!(r"{}\", std::env::var("SystemDrive").unwrap());
        let (file, index) = location(Path::new(&drive)).unwrap();
        assert!(is_ico(&convert(&file, index).unwrap()));
        assert!(location(Path::new(r"C:\missing folder\x")).is_none());
    }

    #[test]
    fn badges_have_text_colour_and_transparent_corners() {
        let pixels = render("W", [0x17, 0x53, 0xA8], 64).unwrap();
        assert_eq!(pixels[0][3], 0);
        assert_eq!(pixels[64 * 32 + 1], [0xA8, 0x53, 0x17, 255]);
        assert!(pixels.contains(&[255, 255, 255, 255]));
    }
}
