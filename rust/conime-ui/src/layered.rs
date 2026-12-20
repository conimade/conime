//! Flicker-free presentation helpers for the layered popup windows.
//!
//! Every frame is drawn into a 32-bit top-down DIB and committed with a
//! single `UpdateLayeredWindow(ULW_ALPHA)` call. The popup only ever shows
//! fully painted frames; fades simply change the constant alpha passed to
//! that atomic call, so DWM never observes a half-painted or stale surface.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows_sys::Win32::Foundation::{HWND, POINT, SIZE};
use windows_sys::Win32::Graphics::Gdi::{
    CreateDIBSection, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    HBITMAP, HDC, AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

/// Creates a top-down 32-bpp DIB section and returns its bitmap and pixel
/// buffer (BGRA bytes in memory, alpha in the high byte).
pub unsafe fn create_dib(
    reference: HDC,
    width: i32,
    height: i32,
) -> (HBITMAP, *mut c_void) {
    if width <= 0 || height <= 0 {
        return (ptr::null_mut(), ptr::null_mut());
    }
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: -height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: 0,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let mut bits: *mut c_void = ptr::null_mut();
    let bitmap = CreateDIBSection(reference, &info, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
    if bitmap.is_null() {
        return (ptr::null_mut(), ptr::null_mut());
    }
    (bitmap, bits)
}

/// Number of transparent pixels at the left and right of `y` for a shape
/// whose top and/or bottom corners are rounded.
pub fn corner_inset(
    width: i32,
    height: i32,
    radius: i32,
    round_top: bool,
    round_bottom: bool,
    y: i32,
) -> i32 {
    let r = radius.max(0).min(width).min(height);
    if r <= 0 || y < 0 || y >= height {
        return 0;
    }
    let near_top = y < r;
    let near_bottom = y >= height - r;
    if !((near_top && round_top) || (near_bottom && round_bottom)) {
        return 0;
    }
    let rf = r as f64;
    let yc = y as f64 + 0.5;
    let center = if near_top {
        rf
    } else {
        height as f64 - rf
    };
    let dy = (yc - center).abs();
    let inset = if dy >= rf {
        r
    } else {
        let dx = (rf * rf - dy * dy).sqrt();
        (rf - dx).ceil() as i32
    };
    inset.clamp(0, width)
}

/// Writes the per-pixel alpha channel for an opaque rounded rectangle.
/// Pixels inside the shape get alpha 255, the cut-off corner pixels become
/// fully transparent (zeroed premultiplied BGRA). RGB bytes written by GDI
/// inside the shape are left untouched.
pub unsafe fn apply_rounded_alpha(
    bits: *mut c_void,
    width: i32,
    height: i32,
    radius: i32,
    round_top: bool,
    round_bottom: bool,
) {
    if bits.is_null() || width <= 0 || height <= 0 {
        return;
    }
    let pixels = bits as *mut u32;
    for y in 0..height {
        let row = pixels.add((y * width) as usize);
        let inset = corner_inset(width, height, radius, round_top, round_bottom, y);
        if inset * 2 >= width {
            for x in 0..width {
                *row.add(x as usize) = 0;
            }
            continue;
        }
        for x in 0..inset {
            *row.add(x as usize) = 0;
        }
        for x in inset..(width - inset) {
            *row.add(x as usize) |= 0xFF00_0000;
        }
        for x in (width - inset)..width {
            *row.add(x as usize) = 0;
        }
    }
}

/// Commits the finished DIB frame at `(x, y)` with the given global opacity
/// in one atomic layered-window update.
pub unsafe fn present_layered(
    hwnd: HWND,
    mem_dc: HDC,
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    opacity: f64,
) -> bool {
    if hwnd.is_null() || mem_dc.is_null() || width <= 0 || height <= 0 {
        return false;
    }
    let screen_dc = GetDC(ptr::null_mut());
    if screen_dc.is_null() {
        return false;
    }
    let destination = POINT { x, y };
    let size = SIZE { cx: width, cy: height };
    let source = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: opacity.round().clamp(0.0, 255.0) as u8,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    let updated = UpdateLayeredWindow(
        hwnd,
        screen_dc,
        &destination,
        &size,
        mem_dc,
        &source,
        0,
        &blend,
        ULW_ALPHA,
    );
    ReleaseDC(ptr::null_mut(), screen_dc);
    updated != 0
}

#[cfg(test)]
mod tests {
    use super::corner_inset;

    #[test]
    fn corners_are_transparent_only_where_rounded() {
        assert!(corner_inset(100, 100, 12, true, true, 0) > 0);
        assert_eq!(corner_inset(100, 100, 12, true, true, 50), 0);
        assert!(corner_inset(100, 100, 12, true, true, 99) > 0);
        assert_eq!(corner_inset(100, 100, 12, false, true, 0), 0);
        assert!(corner_inset(100, 100, 12, false, true, 99) > 0);
        assert_eq!(corner_inset(100, 100, 12, true, false, 99), 0);
        assert_eq!(corner_inset(100, 100, 0, true, true, 0), 0);
    }

    #[test]
    fn corner_inset_never_exceeds_width() {
        let w = 20;
        for y in 0..40 {
            let inset = corner_inset(w, 40, 30, true, true, y);
            assert!((0..=w).contains(&inset));
        }
    }
}
