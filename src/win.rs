//! The screen of Windows.
//!
//! The functions are declared here because the `windows` crates do not build
//! with the GNU toolchain unless binutils is installed.
#![allow(unsafe_code, reason = "only Windows can show the screen")]

use std::ffi::c_void;
use std::io;
use std::ptr::null_mut;

use crate::rfb::{Error, Size};

type Handle = *mut c_void;

const PER_MONITOR_AWARE_V2: isize = -4;
const SM_XVIRTUALSCREEN: i32 = 76;
const SRCCOPY: u32 = 0x00cc_0020;

#[link(name = "user32")]
unsafe extern "system" {
    safe fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    safe fn GetSystemMetrics(index: i32) -> i32;
    safe fn GetDC(window: Handle) -> Handle;
    safe fn ReleaseDC(window: Handle, dc: Handle) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    safe fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn CreateDIBSection(
        dc: Handle,
        header: *const BitmapHeader,
        usage: u32,
        pixels: *mut *mut c_void,
        section: Handle,
        offset: u32,
    ) -> Handle;
    safe fn SelectObject(dc: Handle, object: Handle) -> Handle;
    safe fn BitBlt(
        to: Handle,
        to_x: i32,
        to_y: i32,
        width: i32,
        height: i32,
        from: Handle,
        from_x: i32,
        from_y: i32,
        operation: u32,
    ) -> i32;
    safe fn GdiFlush() -> i32;
    safe fn DeleteDC(dc: Handle) -> i32;
    safe fn DeleteObject(object: Handle) -> i32;
}

/// `BITMAPINFOHEADER`.
#[repr(C)]
#[derive(Default)]
struct BitmapHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image_size: u32,
    x_per_metre: i32,
    y_per_metre: i32,
    colours: u32,
    important_colours: u32,
}

/// Makes Windows give real pixels, whatever the display scaling. Call it before
/// anything else here.
pub(crate) fn use_real_pixels() {
    SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2);
}

/// The rectangle around all monitors: left, top, width and height. Left and top
/// are negative if a monitor is left of or above the main one.
fn all_monitors() -> [i32; 4] {
    [0, 1, 2, 3].map(|i| GetSystemMetrics(SM_XVIRTUALSCREEN + i))
}

/// The picture on all monitors.
#[derive(Debug)]
pub(crate) struct Screen {
    size: Size,
    area: [i32; 4],
    dc: Handle,
    bitmap: Handle,
    /// The pixels of `bitmap`, `length` bytes.
    pixels: *const u8,
    length: usize,
}

impl Screen {
    pub(crate) fn new() -> Result<Self, Error> {
        let area = all_monitors();
        let [_, _, width, height] = area;
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(io::Error::other("the screen is too large").into());
        };
        if w == 0 || h == 0 {
            return Err(io::Error::other("there is no screen").into());
        }
        let header = BitmapHeader {
            size: 40,
            width,
            // Negative: the first row is the top one.
            height: -height,
            planes: 1,
            bits: 32,
            ..BitmapHeader::default()
        };
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return Err(io::Error::last_os_error().into());
        }
        let mut pixels = null_mut();
        // SAFETY: `header` and `pixels` live through the call. 32-bit pixels
        // have no colour table, so Windows reads only the header.
        let bitmap =
            unsafe { CreateDIBSection(dc, &raw const header, 0, &raw mut pixels, null_mut(), 0) };
        if bitmap.is_null() || pixels.is_null() {
            let err = io::Error::last_os_error();
            DeleteDC(dc);
            return Err(err.into());
        }
        SelectObject(dc, bitmap);
        Ok(Self {
            size: Size {
                width: w,
                height: h,
            },
            area,
            dc,
            bitmap,
            pixels: pixels.cast(),
            length: usize::from(w) * usize::from(h) * 4,
        })
    }

    pub(crate) fn size(&self) -> Size {
        self.size
    }

    /// Fills `frame` with the pixels on the screen now. While Windows hides the
    /// screen, as it does for the lock screen, it gives the last picture.
    pub(crate) fn grab(&self, frame: &mut Vec<u8>) -> Result<(), Error> {
        if all_monitors() != self.area {
            return Err(Error::ScreenSize);
        }
        let [left, top, width, height] = self.area;
        let screen = GetDC(null_mut());
        // A failure leaves the last picture in the bitmap.
        BitBlt(self.dc, 0, 0, width, height, screen, left, top, SRCCOPY);
        GdiFlush();
        ReleaseDC(null_mut(), screen);
        // SAFETY: the bitmap has `length` bytes and lives as long as `self`.
        // Only BitBlt writes to it, and GdiFlush waited for that.
        let pixels = unsafe { std::slice::from_raw_parts(self.pixels, self.length) };
        frame.clear();
        frame.extend_from_slice(pixels);
        Ok(())
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        DeleteDC(self.dc);
        DeleteObject(self.bitmap);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn structures_have_the_size_windows_expects() {
        assert_eq!(size_of::<BitmapHeader>(), 40);
    }

    #[test]
    fn takes_a_picture_of_the_screen() {
        let screen = Screen::new().unwrap();
        let size = screen.size();
        let mut frame = Vec::new();
        screen.grab(&mut frame).unwrap();
        let pixels = usize::from(size.width) * usize::from(size.height);
        assert_eq!(frame.len(), pixels * 4);
    }
}
