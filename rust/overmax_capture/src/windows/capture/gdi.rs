use crate::window_tracker::WindowRect;
use overmax_frame::CapturedFrame;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, RGBQUAD,
    SRCCOPY,
};

/// Copies the screen with BitBlt. The bitmap is kept while the size stays the same.
#[derive(Default)]
pub struct GdiCaptureEngine {
    bitmap: Option<ScreenBitmap>,
}

/// A bitmap of one size and the device contexts to copy the screen into it.
struct ScreenBitmap {
    screen_dc: HDC,
    memory_dc: HDC,
    hbitmap: HBITMAP,
    bits: *mut u8,
    width: i32,
    height: i32,
}

unsafe impl Send for ScreenBitmap {}
unsafe impl Sync for ScreenBitmap {}

impl ScreenBitmap {
    fn new(width: i32, height: i32) -> Result<Self, String> {
        // Dropping a half-made value on an early return releases what exists so far:
        // the release functions do nothing with a null handle.
        let mut this = Self {
            screen_dc: null_mut(),
            memory_dc: null_mut(),
            hbitmap: null_mut(),
            bits: null_mut(),
            width,
            height,
        };
        unsafe {
            this.screen_dc = GetDC(null_mut());
            if this.screen_dc.is_null() {
                return Err("GetDC failed".to_string());
            }
            this.memory_dc = CreateCompatibleDC(this.screen_dc);
            if this.memory_dc.is_null() {
                return Err("CreateCompatibleDC failed".to_string());
            }
            let mut bits = null_mut();
            let info = bitmap_info(width, height);
            this.hbitmap = CreateDIBSection(
                this.memory_dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                null_mut(),
                0,
            );
            if this.hbitmap.is_null() || bits.is_null() {
                return Err("CreateDIBSection failed".to_string());
            }
            this.bits = bits.cast();
            if SelectObject(this.memory_dc, this.hbitmap).is_null() {
                return Err("SelectObject failed".to_string());
            }
        }
        Ok(this)
    }
}

impl Drop for ScreenBitmap {
    fn drop(&mut self) {
        unsafe {
            // The bitmap is selected into memory_dc, so the DC goes first.
            DeleteDC(self.memory_dc);
            DeleteObject(self.hbitmap);
            ReleaseDC(null_mut(), self.screen_dc);
        }
    }
}

impl GdiCaptureEngine {
    pub fn capture(
        &mut self,
        rect: WindowRect,
        out_frame: &mut CapturedFrame,
    ) -> Result<(), String> {
        if !rect.is_valid() {
            return Err("capture rect must have positive dimensions".to_string());
        }

        let same_size = |b: &ScreenBitmap| (b.width, b.height) == (rect.width, rect.height);
        let bitmap = match self.bitmap.take().filter(same_size) {
            Some(bitmap) => bitmap,
            None => ScreenBitmap::new(rect.width, rect.height)?,
        };
        let bitmap = self.bitmap.insert(bitmap);

        let ok = unsafe {
            BitBlt(
                bitmap.memory_dc,
                0,
                0,
                rect.width,
                rect.height,
                bitmap.screen_dc,
                rect.left,
                rect.top,
                SRCCOPY,
            )
        };
        if ok == 0 {
            return Err("BitBlt failed".to_string());
        }

        let len = (rect.width as usize) * (rect.height as usize) * 4;
        out_frame.width = rect.width;
        out_frame.height = rect.height;
        out_frame.bgra.resize(len, 0);
        // `bits` points at the bitmap's own width * height * 4 bytes.
        let pixels = unsafe { std::slice::from_raw_parts(bitmap.bits, len) };
        out_frame.bgra.copy_from_slice(pixels);
        Ok(())
    }
}
fn bitmap_info(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..BITMAPINFOHEADER::default()
        },
        bmiColors: [RGBQUAD::default(); 1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_capture_rect() {
        let rect = WindowRect {
            left: 0,
            top: 0,
            width: 0,
            height: 10,
        };
        let result = GdiCaptureEngine::default().capture(rect, &mut CapturedFrame::default());
        assert!(result.is_err());
    }
}
