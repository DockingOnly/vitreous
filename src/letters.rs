//! Words in white, drawn by Windows, to lay over a picture.

use crate::picture::{Pixel, SIZE};
use std::{mem, ptr::null_mut, slice};
use windows_sys::{
    Win32::{
        Foundation::SIZE as Extent,
        Graphics::Gdi::{
            ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection, CreateFontW,
            DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC, DeleteObject, FW_SEMIBOLD, GdiFlush, GetTextExtentPoint32W, HBITMAP, HDC, OUT_DEFAULT_PRECIS,
            SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
        },
    },
    w,
};

pub struct Letters {
    dc: HDC,
    bitmap: HBITMAP,
    sheet: *mut u8,       // its pixels, where Windows draws, four bytes each
    cover: Vec<u8>,       // how much of each pixel they cover
    lines: Vec<[usize; 4]>, // each one's first and last column and row, the last ones not in it
}

impl Drop for Letters {
    fn drop(&mut self) {
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

impl Letters {
    pub fn new() -> Letters {
        let mut about: BITMAPINFO = unsafe { mem::zeroed() };
        about.bmiHeader = BITMAPINFOHEADER {
            biSize: mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE as i32,
            biHeight: -(SIZE as i32),
            biPlanes: 1,
            biBitCount: 32,
            ..about.bmiHeader
        };
        let mut sheet = null_mut();
        let (dc, bitmap) = unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &about, DIB_RGB_COLORS, &mut sheet, null_mut(), 0);
            SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            (dc, bitmap)
        };
        assert!(!sheet.is_null(), "Windows gave nothing to draw letters on");
        Letters { dc, bitmap, sheet: sheet.cast(), cover: vec![0; SIZE * SIZE], lines: Vec::new() }
    }

    pub fn clear(&mut self) {
        unsafe { self.sheet.write_bytes(0, SIZE * SIZE * 4) };
        self.lines.clear();
    }

    /// Writes with the middle of the words at x and their top at y, in pixels, and says how wide they are.
    pub fn write(&mut self, words: &str, size: f32, x: f32, y: f32) -> f32 {
        let wide = self.with(words, size, |dc, letters, wide| unsafe {
            let left = (x - wide as f32 / 2.0).round() as i32;
            TextOutW(dc, left, y.round() as i32, letters.as_ptr(), letters.len() as i32);
            GdiFlush();
        });
        let (left, right) = ((x - wide / 2.0) as usize, (x + wide / 2.0) as usize + 2);
        let line = [left, right.min(SIZE), y as usize, ((y + size) as usize + 1).min(SIZE)];
        let sheet = unsafe { slice::from_raw_parts(self.sheet, SIZE * SIZE * 4) };
        for from in (line[2]..line[3]).flat_map(|y| y * SIZE + line[0]..y * SIZE + line[1]) {
            self.cover[from] = sheet[from * 4];
        }
        self.lines.push(line);
        wide
    }

    pub fn wide(&self, words: &str, size: f32) -> f32 {
        self.with(words, size, |_, _, _| ())
    }

    /// Whatever needs the font, the letters and their width in pixels.
    fn with(&self, words: &str, size: f32, then: impl FnOnce(HDC, &[u16], i32)) -> f32 {
        let letters: Vec<u16> = words.encode_utf16().collect();
        let mut extent = Extent { cx: 0, cy: 0 };
        unsafe {
            let (weight, face) = (FW_SEMIBOLD as i32, w!("Segoe UI Semibold"));
            let (set, quality) = (DEFAULT_CHARSET as u32, ANTIALIASED_QUALITY as u32);
            let (out, clip) = (OUT_DEFAULT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32);
            let font = CreateFontW(size.round() as i32, 0, 0, 0, weight, 0, 0, 0, set, out, clip, quality, 0, face);
            let before = SelectObject(self.dc, font);
            GetTextExtentPoint32W(self.dc, letters.as_ptr(), letters.len() as i32, &mut extent);
            then(self.dc, &letters, extent.cx);
            SelectObject(self.dc, before);
            DeleteObject(font);
        }
        extent.cx as f32
    }

    /// Lays them over a picture in a colour, as much there as `there` says.
    pub fn lay(&self, color: [f32; 3], there: f32, picture: &mut [Pixel]) {
        let there = (there * 257.0) as i32; // of 65535, for each step of the cover
        let color = color.map(|c| c as i32);
        for &[left, right, top, end] in &self.lines {
            for row in (top..end).map(|y| y * SIZE + left..y * SIZE + right) {
                for (to, cover) in picture[row.clone()].iter_mut().zip(&self.cover[row]) {
                    for c in 0..3 {
                        to[c] = (i32::from(to[c]) + (((color[c] - i32::from(to[c])) * i32::from(*cover) * there) >> 16)) as u8;
                    }
                }
            }
        }
    }
}
