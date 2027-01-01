//! The text on the clipboard of Windows.

use std::ptr::null_mut;
use std::thread;
use std::time::Duration;

use super::Handle;
use crate::clipboard::LONGEST;

const UNICODE_TEXT: u32 = 13;
const MOVEABLE: u32 = 2;

#[link(name = "user32")]
unsafe extern "system" {
    safe fn GetClipboardSequenceNumber() -> u32;
    safe fn OpenClipboard(window: Handle) -> i32;
    safe fn CloseClipboard() -> i32;
    safe fn EmptyClipboard() -> i32;
    safe fn GetClipboardData(format: u32) -> Handle;
    fn SetClipboardData(format: u32, memory: Handle) -> Handle;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    safe fn GlobalAlloc(flags: u32, size: usize) -> Handle;
    fn GlobalLock(memory: Handle) -> *mut u16;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalSize(memory: Handle) -> usize;
    fn GlobalFree(memory: Handle) -> Handle;
}

/// A number that changes whenever somebody copies something.
pub(super) fn version() -> u32 {
    GetClipboardSequenceNumber()
}

/// The clipboard while no other program can use it.
struct Open;

impl Open {
    fn new() -> Option<Self> {
        // The program that has just copied something may still have it open.
        for _ in 0..10 {
            if OpenClipboard(null_mut()) != 0 {
                return Some(Self);
            }
            thread::sleep(Duration::from_millis(5));
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        CloseClipboard();
    }
}

/// The text, if there is any and it is not too long.
pub(super) fn text() -> Option<String> {
    let _open = Open::new()?;
    let memory = GetClipboardData(UNICODE_TEXT);
    if memory.is_null() {
        return None;
    }
    // SAFETY: the memory belongs to the clipboard, which stays open. Nobody
    // changes it, and it has the size that Windows says.
    let text = unsafe {
        let start = GlobalLock(memory);
        if start.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(start, GlobalSize(memory) / 2);
        let end = units.iter().position(|unit| *unit == 0);
        let units = &units[..end.unwrap_or(units.len())];
        let text = (units.len() <= LONGEST).then(|| String::from_utf16_lossy(units));
        GlobalUnlock(memory);
        text
    };
    text.filter(|text| text.len() <= LONGEST)
}

/// Replaces what is on the clipboard. Does nothing if another program does not
/// let go of it.
pub(super) fn set_text(text: &str) {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let Some(_open) = Open::new() else { return };
    let memory = GlobalAlloc(MOVEABLE, units.len() * 2);
    if memory.is_null() {
        return;
    }
    // SAFETY: the memory is new and has room for `units`. The clipboard owns it
    // once it has taken it; if it did not, nobody else has it.
    unsafe {
        let start = GlobalLock(memory);
        if !start.is_null() {
            start.copy_from_nonoverlapping(units.as_ptr(), units.len());
            GlobalUnlock(memory);
            EmptyClipboard();
            if !SetClipboardData(UNICODE_TEXT, memory).is_null() {
                return;
            }
        }
        GlobalFree(memory);
    }
}
