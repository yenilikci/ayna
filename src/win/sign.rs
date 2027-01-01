//! A sign on the screen while a viewer is connected, so that nobody is watched
//! without knowing.

use std::io;
use std::ptr::null_mut;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use super::{DeleteObject, GetDC, GetSystemMetrics, Handle, ReleaseDC, SelectObject};

/// On top, without a button on the taskbar, and never in the way: clicks go
/// through it, and it takes no keys.
const STYLE: u32 = 0x8 | 0x80 | 0x20 | 0x8_0000 | 0x0800_0000;
/// A window of its own with a border, and its text in the middle.
const KIND: u32 = 0x8000_0000 | 0x0080_0000 | 0x1 | 0x200;
const SET_FONT: u32 = 0x30;
const QUIT: u32 = 0x12;
const SHOW_WITHOUT_FOCUS: i32 = 4;
const USE_ALPHA: u32 = 2;
const SM_CXSCREEN: i32 = 0;
const BOLD: i32 = 600;
const CLEAR_TYPE: u32 = 5;

/// `MSG`.
#[repr(C)]
struct Event {
    window: Handle,
    kind: u32,
    first: usize,
    second: isize,
    time: u32,
    at: [i32; 2],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        style: u32,
        class: *const u16,
        text: *const u16,
        kind: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: Handle,
        menu: Handle,
        module: Handle,
        data: Handle,
    ) -> Handle;
    safe fn DestroyWindow(window: Handle) -> i32;
    safe fn GetDpiForSystem() -> u32;
    safe fn SetLayeredWindowAttributes(window: Handle, colour: u32, alpha: u8, flags: u32) -> i32;
    safe fn IsWindowVisible(window: Handle) -> i32;
    safe fn ShowWindow(window: Handle, how: i32) -> i32;
    fn SendMessageW(window: Handle, kind: u32, first: usize, second: isize) -> isize;
    fn GetMessageW(event: *mut Event, window: Handle, from: u32, to: u32) -> i32;
    fn DispatchMessageW(event: *const Event) -> isize;
    safe fn PostThreadMessageW(thread: u32, kind: u32, first: usize, second: isize) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        slope: i32,
        turn: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        signs: u32,
        precision: u32,
        clipping: u32,
        quality: u32,
        family: u32,
        name: *const u16,
    ) -> Handle;
    fn GetTextExtentPoint32W(dc: Handle, text: *const u16, length: i32, size: *mut [i32; 2])
    -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    safe fn GetCurrentThreadId() -> u32;
}

/// The sign. It goes when this goes.
#[derive(Debug)]
pub(super) struct Sign {
    /// The thread that owns the window, which Windows needs for its messages.
    thread: Option<JoinHandle<()>>,
    id: u32,
    window: Handle,
}

impl Sign {
    /// Shows `text` at the top of the main monitor.
    pub(super) fn show(text: &str) -> io::Result<Self> {
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let (sender, ready) = channel();
        let thread = thread::Builder::new().spawn(move || run(&text, &sender))?;
        let (id, window) = ready.recv().map_err(io::Error::other)??;
        Ok(Self {
            thread: Some(thread),
            id,
            window: window as Handle,
        })
    }

    /// Whether it is still there. Other programs can close or hide it.
    pub(super) fn is_visible(&self) -> bool {
        IsWindowVisible(self.window) != 0
    }
}

impl Drop for Sign {
    fn drop(&mut self) {
        PostThreadMessageW(self.id, QUIT, 0, 0);
        if let Some(thread) = self.thread.take() {
            // It only fails if the thread panicked, and then the window is gone too.
            let _ = thread.join();
        }
    }
}

/// Makes the window and keeps it until the thread is told to quit. `text` ends
/// with a zero. Tells `ready` the thread and the window.
fn run(text: &[u16], ready: &Sender<io::Result<(u32, usize)>>) {
    let font = make_font();
    let window = make_window(text, font);
    if window.is_null() {
        let _ = ready.send(Err(io::Error::last_os_error()));
        DeleteObject(font);
        return;
    }
    SetLayeredWindowAttributes(window, 0, 230, USE_ALPHA);
    ShowWindow(window, SHOW_WITHOUT_FOCUS);
    // The thread has had a queue for messages since it has a window.
    let names = (GetCurrentThreadId(), window as usize);
    if ready.send(Ok(names)).is_ok() {
        let mut event = Event {
            window: null_mut(),
            kind: 0,
            first: 0,
            second: 0,
            time: 0,
            at: [0; 2],
        };
        // SAFETY: `event` is writable, and has the size that Windows expects.
        while unsafe { GetMessageW(&raw mut event, null_mut(), 0, 0) } > 0 {
            // SAFETY: Windows has just filled `event`.
            unsafe { DispatchMessageW(&raw const event) };
        }
    }
    DestroyWindow(window);
    DeleteObject(font);
}

/// A number of pixels that looks as large on every monitor.
fn scaled(pixels: i32) -> i32 {
    pixels * i32::try_from(GetDpiForSystem()).unwrap_or(96) / 96
}

fn make_font() -> Handle {
    let name: Vec<u16> = "Segoe UI".encode_utf16().chain([0]).collect();
    // SAFETY: the name ends with a zero. Windows picks another font if it has
    // no such one.
    unsafe {
        CreateFontW(
            -scaled(14),
            0,
            0,
            0,
            BOLD,
            0,
            0,
            0,
            1,
            0,
            0,
            CLEAR_TYPE,
            0,
            name.as_ptr(),
        )
    }
}

fn make_window(text: &[u16], font: Handle) -> Handle {
    let screen = GetDC(null_mut());
    let before = SelectObject(screen, font);
    let mut size = [0; 2];
    let length = i32::try_from(text.len() - 1).unwrap_or(0);
    // SAFETY: `text` has `length` units before its zero, and `size` is writable.
    unsafe { GetTextExtentPoint32W(screen, text.as_ptr(), length, &raw mut size) };
    SelectObject(screen, before);
    ReleaseDC(null_mut(), screen);

    let (width, height) = (size[0] + scaled(32), size[1] + scaled(10));
    let left = (GetSystemMetrics(SM_CXSCREEN) - width) / 2;
    let class: Vec<u16> = "STATIC".encode_utf16().chain([0]).collect();
    // SAFETY: both texts end with a zero. The class belongs to Windows.
    let window = unsafe {
        CreateWindowExW(
            STYLE,
            class.as_ptr(),
            text.as_ptr(),
            KIND,
            left,
            0,
            width,
            height,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        )
    };
    if !window.is_null() {
        // SAFETY: the window is new, and the font lives longer than it.
        unsafe { SendMessageW(window, SET_FONT, font as usize, 0) };
    }
    window
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_there_only_while_it_is_needed() {
        unsafe extern "system" {
            fn FindWindowW(class: *const u16, text: *const u16) -> Handle;
        }
        let text = format!("ayna test {}", std::process::id());
        let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        // SAFETY: the text ends with a zero, and there may be no class.
        let is_there = || unsafe { !FindWindowW(std::ptr::null(), wide.as_ptr()).is_null() };
        assert!(!is_there());
        let sign = Sign::show(&text).unwrap();
        assert!(is_there() && sign.is_visible());
        drop(sign);
        assert!(!is_there());

        let sign = Sign::show(&text).unwrap();
        // SAFETY: closing needs no data.
        unsafe { SendMessageW(sign.window, 0x10, 0, 0) };
        assert!(!sign.is_visible());
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn structures_have_the_size_windows_expects() {
        assert_eq!(size_of::<Event>(), 48);
    }
}
