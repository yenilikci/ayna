//! The screen, the mouse and the keyboard of Windows.
//!
//! The functions are declared here because the `windows` crates do not build
//! with the GNU toolchain unless binutils is installed.
#![allow(
    unsafe_code,
    reason = "only Windows can show the screen and press keys"
)]

mod clipboard;
pub(crate) mod crypto;
mod duplication;
mod sign;

use std::ffi::{CStr, c_void};
use std::io;
use std::net::IpAddr;
use std::net::{Shutdown, TcpStream};
use std::num::NonZeroUsize;
use std::ops::Range;
use std::os::windows::io::AsRawSocket;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::keys::Key;
use crate::rfb::{Cursor, Error, Size};
use crate::scale::{enlarge, scaled, shrink};
use crate::session::{Desktop, Input};
use crate::win::duplication::Duplication;
use crate::win::sign::Sign;

type Handle = *mut c_void;
type Visit = unsafe extern "system" fn(Handle, Handle, *const Rect, Handle) -> i32;

const SEARCH_SYSTEM32: u32 = 0x800;

/// How long to take slow pictures before trying the fast way again.
const RETRY: Duration = Duration::from_secs(2);

const PER_MONITOR_AWARE_V2: isize = -4;
const SM_XVIRTUALSCREEN: i32 = 76;
const SRCCOPY: u32 = 0x00cc_0020;
const BLACKNESS: u32 = 0x0000_0042;
const WHITENESS: u32 = 0x00ff_0062;
const CURSOR_SHOWING: u32 = 1;
const DI_NORMAL: u32 = 3;

const INPUT_MOUSE: u32 = 0;
const INPUT_KEYBOARD: u32 = 1;

const MOVE_ON_ALL_SCREENS: u32 = 0x0001 | 0x4000 | 0x8000;
const WHEEL: u32 = 0x0800;
const WHEEL_SIDEWAYS: u32 = 0x1000;
const WHEEL_STEP: i32 = 120;

const KEY_EXTENDED: u32 = 0x1;
const KEY_UP: u32 = 0x2;
const KEY_UNICODE: u32 = 0x4;
const KEY_SCAN_CODE: u32 = 0x8;

#[link(name = "user32")]
unsafe extern "system" {
    safe fn SetProcessDpiAwarenessContext(context: isize) -> i32;
    safe fn GetSystemMetrics(index: i32) -> i32;
    safe fn GetDC(window: Handle) -> Handle;
    safe fn ReleaseDC(window: Handle, dc: Handle) -> i32;
    fn GetCursorInfo(info: *mut CursorInfo) -> i32;
    fn GetIconInfo(icon: Handle, info: *mut IconInfo) -> i32;
    safe fn DrawIconEx(
        dc: Handle,
        x: i32,
        y: i32,
        icon: Handle,
        width: i32,
        height: i32,
        step: u32,
        brush: Handle,
        flags: u32,
    ) -> i32;
    fn EnumDisplayMonitors(dc: Handle, clip: *const Rect, visit: Visit, data: Handle) -> i32;
    fn SendInput(count: u32, inputs: *const RawInput, size: i32) -> u32;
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
    safe fn PatBlt(dc: Handle, x: i32, y: i32, width: i32, height: i32, operation: u32) -> i32;
    fn GetObjectW(object: Handle, size: i32, data: *mut Bitmap) -> i32;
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

/// `BITMAP`.
#[repr(C)]
struct Bitmap {
    kind: i32,
    width: i32,
    height: i32,
    row_bytes: i32,
    planes: u16,
    bits: u16,
    pixels: Handle,
}

/// `CURSORINFO`.
#[repr(C)]
struct CursorInfo {
    size: u32,
    flags: u32,
    cursor: Handle,
    x: i32,
    y: i32,
}

/// `ICONINFO`.
#[repr(C)]
struct IconInfo {
    is_icon: i32,
    hot_x: u32,
    hot_y: u32,
    mask: Handle,
    colour: Handle,
}

/// `INPUT`.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawInput {
    kind: u32,
    event: RawEvent,
}

#[repr(C)]
#[derive(Clone, Copy)]
union RawEvent {
    mouse: RawMouse,
    key: RawKey,
}

/// `MOUSEINPUT`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct RawMouse {
    x: i32,
    y: i32,
    data: i32,
    flags: u32,
    time: u32,
    extra: usize,
}

/// `KEYBDINPUT`.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct RawKey {
    virtual_key: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn setsockopt(socket: usize, level: i32, name: i32, value: *const i32, length: i32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(library: Handle, name: *const i8) -> Handle;
    fn CancelIoEx(file: usize, overlapped: Handle) -> i32;
    safe fn SetConsoleCtrlHandler(handler: extern "system" fn(u32) -> i32, add: i32) -> i32;
}

/// Turns an `HRESULT` into an error.
fn check(result: i32) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

/// Finds a function in a library of Windows. The libraries are not linked,
/// because the GNU toolchain has no import libraries for them.
///
/// # Safety
///
/// `F` must be the type of that function.
unsafe fn find<F: Copy>(library: &str, name: &CStr) -> io::Result<F> {
    const { assert!(size_of::<F>() == size_of::<Handle>()) };
    let library: Vec<u16> = library.encode_utf16().chain([0]).collect();
    // SAFETY: both names end with a zero. Only the folder of Windows is searched.
    let function = unsafe {
        let library = LoadLibraryExW(library.as_ptr(), null_mut(), SEARCH_SYSTEM32);
        if library.is_null() {
            return Err(io::Error::last_os_error());
        }
        GetProcAddress(library, name.as_ptr().cast())
    };
    if function.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the sizes are equal, and the caller knows the type. The library is
    // never unloaded.
    Ok(unsafe { std::mem::transmute_copy(&function) })
}

/// Makes reading fail about 20 seconds after the other side is gone without a
/// word, as when its network is lost. Otherwise Windows would never notice.
pub(crate) fn notice_silence(stream: &TcpStream) -> io::Result<()> {
    const SOCKET: i32 = 0xffff;
    const TCP: i32 = 6;
    let socket = usize::try_from(stream.as_raw_socket()).map_err(io::Error::other)?;
    // Ask after 10 quiet seconds, then every 2 seconds, and give up after 5
    // questions. The last one turns it on.
    for (level, name, value) in [(TCP, 3, 10), (TCP, 17, 2), (TCP, 16, 5), (SOCKET, 8, 1)] {
        // SAFETY: the socket is open, and the value is an `i32` of 4 bytes.
        if unsafe { setsockopt(socket, level, name, &raw const value, 4) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// Makes Windows give real pixels, whatever the display scaling. Call it before
/// anything else here.
pub(crate) fn use_real_pixels() {
    SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2);
}

/// Ends a connection, even while another thread waits to send something to a
/// viewer that is gone: that alone takes seconds.
pub(crate) fn hang_up(stream: &TcpStream) {
    // Both fail if there is nothing to end.
    let _ = stream.shutdown(Shutdown::Both);
    if let Ok(socket) = usize::try_from(stream.as_raw_socket()) {
        // SAFETY: the socket is open, as `stream` has it. Null means all that waits.
        unsafe { CancelIoEx(socket, null_mut()) };
    }
}

/// Runs `task` when somebody ends the program with Ctrl+C or closes its
/// window. The program ends after it.
pub(crate) fn before_exit(task: impl Fn() + Send + Sync + 'static) -> io::Result<()> {
    static TASK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
    extern "system" fn run(_: u32) -> i32 {
        if let Some(task) = TASK.get() {
            task();
        }
        // Not handled, so Windows ends the program.
        0
    }
    let _ = TASK.set(Box::new(task));
    if SetConsoleCtrlHandler(run, 1) == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The rectangle around all monitors: left, top, width and height. Left and top
/// are negative if a monitor is left of or above the main one.
fn all_monitors() -> [i32; 4] {
    [0, 1, 2, 3].map(|i| GetSystemMetrics(SM_XVIRTUALSCREEN + i))
}

/// `RECT`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// The rectangle of each monitor, from left to right.
fn monitors() -> Vec<Rect> {
    unsafe extern "system" fn visit(_: Handle, _: Handle, place: *const Rect, list: Handle) -> i32 {
        // SAFETY: Windows passes a rectangle, and the list from below.
        unsafe { (*list.cast::<Vec<Rect>>()).push(*place) };
        1
    }
    let mut list: Vec<Rect> = Vec::new();
    // SAFETY: Windows calls `visit` only during the call, when `list` lives.
    unsafe { EnumDisplayMonitors(null_mut(), std::ptr::null(), visit, (&raw mut list).cast()) };
    list.sort_by_key(|place| (place.left, place.top));
    list
}

/// The rectangle to show: one monitor, or all of them.
fn shown_area(monitor: Option<NonZeroUsize>) -> Result<[i32; 4], Error> {
    let Some(number) = monitor else {
        return Ok(all_monitors());
    };
    let list = monitors();
    let Some(place) = list.get(number.get() - 1) else {
        return Err(Error::Monitor(number, list.len()));
    };
    Ok([
        place.left,
        place.top,
        place.right - place.left,
        place.bottom - place.top,
    ])
}

/// A picture in memory that Windows can draw on.
#[derive(Debug)]
struct Canvas {
    size: Size,
    dc: Handle,
    bitmap: Handle,
    /// The pixels of `bitmap`, `length` bytes.
    pixels: *mut u8,
    length: usize,
}

impl Canvas {
    fn new(width: i32, height: i32) -> io::Result<Self> {
        let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(io::Error::other("the picture is too large"));
        };
        if w == 0 || h == 0 {
            return Err(io::Error::other("there is no picture"));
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
            return Err(io::Error::last_os_error());
        }
        let mut pixels = null_mut();
        // SAFETY: `header` and `pixels` live through the call. 32-bit pixels
        // have no colour table, so Windows reads only the header.
        let bitmap =
            unsafe { CreateDIBSection(dc, &raw const header, 0, &raw mut pixels, null_mut(), 0) };
        if bitmap.is_null() || pixels.is_null() {
            let err = io::Error::last_os_error();
            DeleteDC(dc);
            return Err(err);
        }
        SelectObject(dc, bitmap);
        Ok(Self {
            size: Size {
                width: w,
                height: h,
            },
            dc,
            bitmap,
            pixels: pixels.cast(),
            length: usize::from(w) * usize::from(h) * 4,
        })
    }

    fn pixels(&self) -> &[u8] {
        GdiFlush();
        // SAFETY: the bitmap has `length` bytes and lives as long as `self`.
        // Only the drawing functions write to it, and GdiFlush waited for them.
        unsafe { std::slice::from_raw_parts(self.pixels, self.length) }
    }

    fn pixels_mut(&mut self) -> &mut [u8] {
        GdiFlush();
        // SAFETY: as above, and `self` is borrowed for as long as the slice.
        unsafe { std::slice::from_raw_parts_mut(self.pixels, self.length) }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        DeleteDC(self.dc);
        DeleteObject(self.bitmap);
    }
}

/// The picture on one monitor or on all of them.
#[derive(Debug)]
pub(crate) struct Screen {
    /// The one to show, counted from the left, or all of them.
    monitor: Option<NonZeroUsize>,
    area: [i32; 4],
    canvas: Canvas,
    /// How large the picture for the viewer is, in percent.
    scale: u16,
    small_size: Size,
    /// The smaller picture. Empty at 100 percent, where the canvas is used.
    small: Vec<u8>,
    /// The fast way to take pictures. Windows ends it when it shows the lock
    /// screen or changes a monitor, and some computers do not have it.
    duplication: Option<Duplication>,
    retry_at: Instant,
    /// The pointer that was seen last. Null is a hidden one.
    cursor: Option<Handle>,
    /// The version of the clipboard that was seen last.
    clipboard: u32,
    sign: Option<Sign>,
}

impl Screen {
    pub(crate) fn new(monitor: Option<NonZeroUsize>, scale: u16) -> Result<Self, Error> {
        let area = shown_area(monitor)?;
        let canvas = Canvas::new(area[2], area[3])?;
        let small_size = scaled(canvas.size, scale);
        let pixels = usize::from(small_size.width) * usize::from(small_size.height);
        Ok(Self {
            monitor,
            area,
            canvas,
            scale,
            small_size,
            small: vec![0; if scale < 100 { pixels * 4 } else { 0 }],
            duplication: None,
            retry_at: Instant::now(),
            cursor: None,
            clipboard: clipboard::version(),
            sign: None,
        })
    }

    /// Says on the screen who sees it. Without this sign there is no session.
    pub(crate) fn with_sign(mut self, viewer: IpAddr) -> Result<Self, Error> {
        let text = format!("ayna: {viewer} sees this screen and can control it");
        self.sign = Some(Sign::show(&text)?);
        Ok(self)
    }

    /// Takes a new picture, in its full size. While Windows hides the screen, as it
    /// does for the lock screen, it gives the last one. Returns the rows that can
    /// be new.
    fn capture(&mut self) -> Result<Range<u16>, Error> {
        if self.sign.as_ref().is_some_and(|sign| !sign.is_visible()) {
            return Err(io::Error::other("somebody closed the sign on the screen").into());
        }
        // A monitor that sleeps can be away for a while.
        let Ok(area) = shown_area(self.monitor) else {
            return Ok(0..0);
        };
        if area != self.area {
            *self = Self {
                clipboard: self.clipboard,
                sign: self.sign.take(),
                ..Self::new(self.monitor, self.scale)?
            };
        }
        if let Some(duplication) = &mut self.duplication {
            let size = self.canvas.size;
            match duplication.update(self.canvas.pixels_mut(), size) {
                Ok(changed) => return Ok(changed),
                Err(_) => self.duplication = None,
            }
        } else if Instant::now() >= self.retry_at {
            self.duplication = Duplication::new(self.area, self.monitor.is_some()).ok();
            self.retry_at = Instant::now() + RETRY;
        }
        // The fast way starts with what changes next, so this is needed first.
        self.draw();
        Ok(0..self.canvas.size.height)
    }

    /// Takes a picture the slow way, which works everywhere.
    fn draw(&self) {
        let [left, top, width, height] = self.area;
        let screen = GetDC(null_mut());
        // A failure leaves the last picture on the canvas.
        BitBlt(
            self.canvas.dc,
            0,
            0,
            width,
            height,
            screen,
            left,
            top,
            SRCCOPY,
        );
        ReleaseDC(null_mut(), screen);
    }
}

impl Desktop for Screen {
    fn look(&mut self) -> Result<Range<u16>, Error> {
        let rows = self.capture()?;
        if rows.is_empty() || self.small.is_empty() {
            return Ok(rows);
        }
        let (pixels, size) = (self.canvas.pixels(), self.canvas.size);
        let small = &mut self.small;
        Ok(shrink(pixels, size, small, self.small_size, &rows))
    }

    fn size(&self) -> Size {
        self.small_size
    }

    fn pixels(&self) -> &[u8] {
        if self.small.is_empty() {
            self.canvas.pixels()
        } else {
            &self.small
        }
    }

    fn cursor(&mut self) -> Option<Cursor> {
        let mut info = CursorInfo {
            size: size_of::<CursorInfo>().try_into().ok()?,
            flags: 0,
            cursor: null_mut(),
            x: 0,
            y: 0,
        };
        // SAFETY: `info` is writable and has the size it says.
        if unsafe { GetCursorInfo(&raw mut info) } == 0 {
            return None;
        }
        if info.flags != CURSOR_SHOWING {
            info.cursor = null_mut();
        }
        if self.cursor.replace(info.cursor) == Some(info.cursor) {
            return None;
        }
        if info.cursor.is_null() {
            return Some(Cursor::default());
        }
        draw_cursor(info.cursor)
    }

    fn send(&mut self, mut input: Input) {
        if let Input::Pointer { x, y, .. } = &mut input {
            let (small, size) = (self.small_size, self.canvas.size);
            *x = enlarge(*x, small.width, size.width);
            *y = enlarge(*y, small.height, size.height);
        }
        send(input, self.area);
    }

    fn show(&mut self, monitor: usize) {
        let monitor = NonZeroUsize::new(monitor);
        // The next look at the screen notices the new area.
        if shown_area(monitor).is_ok() {
            self.monitor = monitor;
        }
    }

    fn copied(&mut self) -> bool {
        let version = clipboard::version();
        std::mem::replace(&mut self.clipboard, version) != version
    }

    fn clipboard(&mut self) -> Option<String> {
        clipboard::text()
    }

    fn set_clipboard(&mut self, text: &str) {
        clipboard::set_text(text);
        // The viewer knows this one.
        self.clipboard = clipboard::version();
    }
}

/// Draws a pointer on black and on white, which shows what is transparent.
/// Returns `None` if its program has just removed it.
fn draw_cursor(cursor: Handle) -> Option<Cursor> {
    let mut info = IconInfo {
        is_icon: 0,
        hot_x: 0,
        hot_y: 0,
        mask: null_mut(),
        colour: null_mut(),
    };
    // SAFETY: `info` is writable.
    if unsafe { GetIconInfo(cursor, &raw mut info) } == 0 {
        return None;
    }
    let mut mask = Bitmap {
        kind: 0,
        width: 0,
        height: 0,
        row_bytes: 0,
        planes: 0,
        bits: 0,
        pixels: null_mut(),
    };
    // SAFETY: `mask` is writable and has the size of a BITMAP.
    unsafe {
        GetObjectW(
            info.mask,
            size_of::<Bitmap>().try_into().ok()?,
            &raw mut mask,
        )
    };
    // Windows made these two for us. Without colours, the mask has two halves.
    let halves = if info.colour.is_null() { 2 } else { 1 };
    DeleteObject(info.mask);
    DeleteObject(info.colour);

    let (width, height) = (mask.width, mask.height / halves);
    let canvas = Canvas::new(width, height).ok()?;
    let [black, white] = [BLACKNESS, WHITENESS].map(|background| {
        PatBlt(canvas.dc, 0, 0, width, height, background);
        DrawIconEx(
            canvas.dc,
            0,
            0,
            cursor,
            width,
            height,
            0,
            null_mut(),
            DI_NORMAL,
        );
        canvas.pixels().to_vec()
    });
    let (pixels, visible) = cut_out(&black, &white, canvas.size.width.into());
    Some(Cursor {
        size: canvas.size,
        hot_spot: (info.hot_x.try_into().ok()?, info.hot_y.try_into().ok()?),
        pixels,
        visible,
    })
}

/// Finds a pointer in two pictures of it, one on black and one on white. Viewers
/// cannot invert what is below, so inverted pixels, as in the text pointer,
/// become black with a white edge.
fn cut_out(black: &[u8], white: &[u8], width: usize) -> (Vec<u8>, Vec<bool>) {
    // How much of the background shows: all of it is 765, and -765 is inverted.
    let clear: Vec<i32> = black
        .chunks_exact(4)
        .zip(white.chunks_exact(4))
        .map(|(b, w)| (0..3).map(|i| i32::from(w[i]) - i32::from(b[i])).sum())
        .collect();
    let inverted = |at: Option<usize>| at.and_then(|at| clear.get(at)).is_some_and(|c| *c < -382);
    let mut pixels = Vec::with_capacity(black.len());
    let mut visible = Vec::with_capacity(clear.len());
    for ((at, clear), colour) in clear.iter().enumerate().zip(black.chunks_exact(4)) {
        let column = at % width;
        let edge = inverted(at.checked_sub(width))
            || inverted(at.checked_add(width))
            || column > 0 && inverted(at.checked_sub(1))
            || column + 1 < width && inverted(at.checked_add(1));
        let (colour, shows) = if inverted(Some(at)) {
            ([0; 3], true)
        } else if *clear <= 382 {
            // Take the black background out of the colour.
            let solid = (765 - clear).clamp(1, 765);
            let whole = |part: u8| u8::try_from(i32::from(part) * 765 / solid).unwrap_or(u8::MAX);
            ([colour[0], colour[1], colour[2]].map(whole), true)
        } else {
            ([255; 3], edge)
        };
        pixels.extend(colour);
        pixels.push(0);
        visible.push(shows);
    }
    (pixels, visible)
}

/// Does what the viewer did. Windows ignores it while a window of an
/// administrator is in front, and does not say so.
fn send(input: Input, area: [i32; 4]) {
    let inputs: Vec<RawInput> = match input {
        Input::Pointer { x, y, before, now } => mouse([x, y], [before, now], area, all_monitors())
            .into_iter()
            .map(|mouse| RawInput {
                kind: INPUT_MOUSE,
                event: RawEvent { mouse },
            })
            .collect(),
        Input::Key { key, down } => keyboard(key, down)
            .into_iter()
            .map(|key| RawInput {
                kind: INPUT_KEYBOARD,
                event: RawEvent { key },
            })
            .collect(),
    };
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "at most nine small structures"
    )]
    let (count, size) = (inputs.len() as u32, size_of::<RawInput>() as i32);
    // SAFETY: `inputs` has `count` structures of `size` bytes, and `kind` says
    // which part of each union is set.
    unsafe { SendInput(count, inputs.as_ptr(), size) };
}

/// Points at a place in `area`, which is a part of `all`, and changes the
/// buttons from `before` to `now`.
fn mouse(at: [u16; 2], [before, now]: [u8; 2], area: [i32; 4], all: [i32; 4]) -> Vec<RawMouse> {
    // Windows wants 0 to 65535 across all monitors, and rounds down.
    let scale = |i: usize| {
        let place = i64::from(area[i]) - i64::from(all[i]) + i64::from(at[i]);
        let length = i64::from(all[i + 2].max(1));
        let place = (place * 65536 + length - 1) / length;
        u16::try_from(place.max(0)).unwrap_or(u16::MAX).into()
    };
    let mut events = vec![RawMouse {
        x: scale(0),
        y: scale(1),
        flags: MOVE_ON_ALL_SCREENS,
        ..RawMouse::default()
    }];
    // For each bit: the flags and data of a press, and the flags of a release.
    let buttons = [
        (0x0002, 0, 0x0004),
        (0x0020, 0, 0x0040),
        (0x0008, 0, 0x0010),
        (WHEEL, WHEEL_STEP, 0),
        (WHEEL, -WHEEL_STEP, 0),
        (WHEEL_SIDEWAYS, -WHEEL_STEP, 0),
        (WHEEL_SIDEWAYS, WHEEL_STEP, 0),
        (0x0080, 1, 0x0100),
    ];
    for (bit, (press, data, release)) in buttons.into_iter().enumerate() {
        if (before ^ now) & (1 << bit) == 0 {
            continue;
        }
        let flags = if now & (1 << bit) == 0 {
            release
        } else {
            press
        };
        if flags != 0 {
            events.push(RawMouse {
                data,
                flags,
                ..RawMouse::default()
            });
        }
    }
    events
}

fn keyboard(key: Key, down: bool) -> Vec<RawKey> {
    let up = if down { 0 } else { KEY_UP };
    let extend = |extended| if extended { KEY_EXTENDED } else { 0 };
    match key {
        Key::Scan { code, extended } => vec![RawKey {
            scan: code.into(),
            flags: KEY_SCAN_CODE | extend(extended) | up,
            ..RawKey::default()
        }],
        Key::Virtual { code, extended } => vec![RawKey {
            virtual_key: code.into(),
            flags: extend(extended) | up,
            ..RawKey::default()
        }],
        Key::Text(text) => text
            .encode_utf16(&mut [0; 2])
            .iter()
            .flat_map(|unit| {
                [KEY_UNICODE, KEY_UNICODE | KEY_UP].map(|flags| RawKey {
                    scan: *unit,
                    flags,
                    ..RawKey::default()
                })
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [i32; 4] = [0, 0, 1920, 1080];

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn structures_have_the_size_windows_expects() {
        assert_eq!(size_of::<BitmapHeader>(), 40);
        assert_eq!(size_of::<RawMouse>(), 32);
        assert_eq!(size_of::<RawKey>(), 24);
        assert_eq!(size_of::<RawInput>(), 40);
        assert_eq!(size_of::<Bitmap>(), 32);
        assert_eq!(size_of::<CursorInfo>(), 24);
        assert_eq!(size_of::<IconInfo>(), 32);
    }

    #[test]
    fn takes_a_picture_of_the_screen() {
        let list = monitors();
        for number in 0..=list.len() {
            let mut screen = Screen::new(NonZeroUsize::new(number), 100).unwrap();
            let size = screen.size();
            assert_eq!(screen.look().unwrap(), 0..screen.size().height);
            let pixels = usize::from(size.width) * usize::from(size.height);
            assert_eq!(screen.pixels().len(), pixels * 4);
        }
        let missing = Screen::new(NonZeroUsize::new(list.len() + 1), 100);
        assert!(matches!(missing, Err(Error::Monitor(..))));
    }

    #[test]
    fn points_into_one_monitor() {
        // Two monitors, the main one on the right.
        let all = [-1920, -200, 4480, 1640];
        let left = [-1920, 0, 1920, 1080];
        for (x, y) in [(0, 0), (1, 1), (1919, 1079)] {
            let event = mouse([x, y], [0, 0], left, all)[0];
            assert_eq!(i64::from(event.x) * 4480 / 65536, i64::from(x));
            assert_eq!(i64::from(event.y) * 1640 / 65536, i64::from(y) + 200);
        }
    }

    #[test]
    fn draws_the_arrow_of_windows() {
        #[link(name = "user32")]
        unsafe extern "system" {
            safe fn LoadCursorW(module: Handle, name: usize) -> Handle;
        }
        // The arrow, and the text pointer, which inverts.
        for name in [32512, 32513] {
            let cursor = draw_cursor(LoadCursorW(null_mut(), name)).unwrap();
            let pixels = usize::from(cursor.size.width) * usize::from(cursor.size.height);
            assert_eq!(cursor.pixels.len(), pixels * 4);
            let visible = cursor.visible.iter().filter(|visible| **visible).count();
            assert!(visible > 10 && visible < pixels, "{visible} of {pixels}");
            assert!(cursor.hot_spot.0 < cursor.size.width);
        }
    }

    #[test]
    fn cuts_out_every_kind_of_pixel() {
        // Transparent, solid, half transparent, transparent, inverted, transparent.
        let black = [
            [0; 4],
            [9, 8, 7, 0],
            [100, 0, 0, 0],
            [0; 4],
            [255; 4],
            [0; 4],
        ]
        .concat();
        let white = [
            [255; 4],
            [9, 8, 7, 0],
            [227, 127, 127, 0],
            [255; 4],
            [0; 4],
            [255; 4],
        ]
        .concat();
        let (pixels, visible) = cut_out(&black, &white, 6);
        assert_eq!(visible, [false, true, true, true, true, true]);
        assert_eq!(pixels[4..8], [9, 8, 7, 0]);
        assert_eq!(pixels[8..12], [199, 0, 0, 0]);
        // A white edge on both sides of the black pixel.
        assert_eq!(
            pixels[12..],
            [255, 255, 255, 0, 0, 0, 0, 0, 255, 255, 255, 0]
        );
    }

    #[test]
    fn every_pixel_can_be_pointed_at() {
        for width in [1, 2, 800, 1366, 1920, 5120, u16::MAX] {
            let all = [0, 0, width.into(), 1];
            for x in (0..width).step_by(7).chain([width - 1]) {
                let place = i64::from(mouse([x, 0], [0, 0], all, all)[0].x);
                assert_eq!(place * i64::from(width) / 65536, x.into(), "{x} of {width}");
            }
        }
    }

    #[test]
    fn buttons_are_pressed_and_released_once() {
        let flags = |before, now| -> Vec<u32> {
            let events = mouse([0, 0], [before, now], ALL, ALL);
            events[1..].iter().map(|event| event.flags).collect()
        };
        assert_eq!(flags(0, 0b001), [0x0002]);
        assert_eq!(flags(0b001, 0b001), []);
        assert_eq!(flags(0b001, 0b100), [0x0004, 0x0008]);
        // The wheel turns when its button goes down, not when it comes up.
        assert_eq!(flags(0, 0b1000), [WHEEL]);
        assert_eq!(flags(0b1000, 0), []);
    }

    #[test]
    fn types_characters_outside_the_basic_plane() {
        let flags = |text| -> Vec<u32> {
            let events = keyboard(Key::Text(text), true);
            events.iter().map(|event| event.flags).collect()
        };
        assert_eq!(flags('ğ'), [KEY_UNICODE, KEY_UNICODE | KEY_UP]);
        assert_eq!(flags('🪞').len(), 4);
    }
}
