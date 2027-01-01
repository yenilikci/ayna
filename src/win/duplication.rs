//! Desktop Duplication: Windows hands over the picture of each monitor from the
//! graphics card and says which parts changed.
//!
//! These are COM objects: a pointer to a table of functions, which are called by
//! their place in it. The places come from the headers of the Windows SDK.

use std::ffi::{CStr, c_void};
use std::io;
use std::ptr::{NonNull, null, null_mut};

use super::Handle;
use crate::rfb::Size;

const SEARCH_SYSTEM32: u32 = 0x800;
const SM_CMONITORS: i32 = 80;
const WAIT_TIMEOUT: i32 = i32::from_ne_bytes(0x887a_0027_u32.to_ne_bytes());
const D3D_DRIVER_TYPE_UNKNOWN: i32 = 0;
const D3D11_SDK_VERSION: u32 = 7;
const FORMAT_BGRA: u32 = 87;
const USAGE_STAGING: u32 = 3;
const CPU_ACCESS_READ: u32 = 0x2_0000;
const MAP_READ: u32 = 1;

static FACTORY: Guid = Guid(
    0x770a_ae78,
    0xf26f,
    0x4dba,
    [0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87],
);
static OUTPUT: Guid = Guid(
    0x00cd_dea8,
    0x939b,
    0x4b83,
    [0xa3, 0x40, 0xa6, 0x85, 0x22, 0x66, 0x66, 0xcc],
);
static TEXTURE: Guid = Guid(
    0x6f15_aaf2,
    0xd208,
    0x4e89,
    [0x9a, 0xb4, 0x48, 0x95, 0x35, 0xd3, 0x4f, 0x9c],
);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn GetProcAddress(library: Handle, name: *const i8) -> Handle;
}

type CreateFactory = unsafe extern "system" fn(*const Guid, *mut Handle) -> i32;
type CreateDevice = unsafe extern "system" fn(
    adapter: Handle,
    driver: i32,
    software: Handle,
    flags: u32,
    levels: *const u32,
    level_count: u32,
    sdk: u32,
    device: *mut Handle,
    level: *mut u32,
    context: *mut Handle,
) -> i32;

/// `GUID`.
#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

/// `RECT`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// `DXGI_OUTPUT_DESC`.
#[repr(C)]
#[derive(Default)]
struct OutputInfo {
    name: [u16; 32],
    place: Rect,
    attached: i32,
    rotation: u32,
    monitor: usize,
}

/// `DXGI_OUTDUPL_FRAME_INFO`.
#[repr(C)]
#[derive(Default)]
struct FrameInfo {
    last_present: i64,
    last_mouse: i64,
    frames: u32,
    joined: i32,
    protected: i32,
    pointer: [i32; 3],
    metadata_bytes: u32,
    shape_bytes: u32,
}

/// `DXGI_OUTDUPL_MOVE_RECT`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Move {
    from: [i32; 2],
    to: Rect,
}

/// `D3D11_TEXTURE2D_DESC`.
#[repr(C)]
struct TextureInfo {
    width: u32,
    height: u32,
    levels: u32,
    array: u32,
    format: u32,
    samples: u32,
    quality: u32,
    usage: u32,
    bind: u32,
    cpu_access: u32,
    other: u32,
}

/// `D3D11_BOX`.
#[repr(C)]
struct Box3 {
    left: u32,
    top: u32,
    front: u32,
    right: u32,
    bottom: u32,
    back: u32,
}

/// `D3D11_MAPPED_SUBRESOURCE`.
#[repr(C)]
struct Mapped {
    pixels: *const u8,
    row_bytes: u32,
    layer_bytes: u32,
}

/// Turns an `HRESULT` into an error.
fn check(result: i32) -> io::Result<()> {
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(())
}

/// A COM object that this owns one reference to.
#[derive(Debug)]
struct Com(NonNull<c_void>);

impl Com {
    /// Takes over the object that `make` writes to its argument.
    fn from(make: impl FnOnce(*mut Handle) -> i32) -> io::Result<Self> {
        let mut object = null_mut();
        check(make(&raw mut object))?;
        let object = NonNull::new(object).ok_or_else(|| io::Error::other("no object"))?;
        Ok(Self(object))
    }

    fn pointer(&self) -> Handle {
        self.0.as_ptr()
    }

    /// The function at `place` in the table.
    ///
    /// # Safety
    ///
    /// `F` must be the type of that function.
    unsafe fn function<F: Copy>(&self, place: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<Handle>()) };
        // SAFETY: a COM object starts with a pointer to its table, which lives
        // as long as the object. The caller knows the type.
        unsafe {
            let table = *self.0.as_ptr().cast::<*const F>();
            *table.add(place)
        }
    }

    /// `IUnknown::QueryInterface`: another view of the same object.
    fn view(&self, kind: &Guid) -> io::Result<Self> {
        type Function = unsafe extern "system" fn(Handle, *const Guid, *mut Handle) -> i32;
        // SAFETY: every COM object has this function in this place.
        Self::from(|out| unsafe { self.function::<Function>(0)(self.pointer(), kind, out) })
    }

    /// Calls the function at `place`, which makes the object with this number.
    ///
    /// # Safety
    ///
    /// The function must take a number and a place for an object.
    unsafe fn numbered(&self, place: usize, number: u32) -> io::Result<Self> {
        type Function = unsafe extern "system" fn(Handle, u32, *mut Handle) -> i32;
        // SAFETY: the caller knows that the function has this type.
        Self::from(|out| unsafe { self.function::<Function>(place)(self.pointer(), number, out) })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        type Function = unsafe extern "system" fn(Handle) -> u32;
        // SAFETY: this is `IUnknown::Release`, and this reference is not used again.
        unsafe { self.function::<Function>(2)(self.pointer()) };
    }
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

/// The pictures of all monitors.
#[derive(Debug)]
pub(super) struct Duplication {
    monitors: Vec<Monitor>,
}

impl Duplication {
    /// Starts for the monitors in `area`, which is left, top, width and height.
    /// Fails if it does not work for each of them.
    pub(super) fn new(area: [i32; 4]) -> io::Result<Self> {
        // SAFETY: the types are those of the documentation.
        let (create_factory, create_device) = unsafe {
            (
                find::<CreateFactory>("dxgi.dll", c"CreateDXGIFactory1")?,
                find::<CreateDevice>("d3d11.dll", c"D3D11CreateDevice")?,
            )
        };
        // SAFETY: the arguments live through the call.
        let factory = Com::from(|out| unsafe { create_factory(&raw const FACTORY, out) })?;
        let mut monitors = Vec::new();
        // SAFETY: this is `IDXGIFactory1::EnumAdapters1`. It fails after the last one.
        for adapter in (0..).map_while(|i| unsafe { factory.numbered(12, i) }.ok()) {
            let mut device = None;
            // SAFETY: this is `IDXGIAdapter::EnumOutputs`. It fails after the last one.
            for output in (0..).map_while(|i| unsafe { adapter.numbered(7, i) }.ok()) {
                let Some(place) = place_of(&output, area)? else {
                    continue;
                };
                let device = match &mut device {
                    Some(device) => device,
                    none => none.insert(Device::new(create_device, &adapter)?),
                };
                monitors.push(Monitor::new(device, &output, place)?);
            }
        }
        // A monitor that is missing here, as some USB ones are, would stay black.
        let count = usize::try_from(super::GetSystemMetrics(SM_CMONITORS));
        if count.is_ok_and(|count| monitors.len() < count) || monitors.is_empty() {
            return Err(io::Error::other("not every monitor can be duplicated"));
        }
        Ok(Self { monitors })
    }

    /// Copies what changed to `picture`, which shows all monitors and has this
    /// `size`. Returns whether anything did.
    pub(super) fn update(&mut self, picture: &mut [u8], size: Size) -> io::Result<bool> {
        let mut changed = false;
        for monitor in &mut self.monitors {
            changed |= monitor.update(picture, size)?;
        }
        Ok(changed)
    }
}

/// The place of a monitor in the picture of `area`, or `None` if it is off.
fn place_of(output: &Com, area: [i32; 4]) -> io::Result<Option<Rect>> {
    type Function = unsafe extern "system" fn(Handle, *mut OutputInfo) -> i32;
    let mut info = OutputInfo::default();
    // SAFETY: this is `IDXGIOutput::GetDesc`, and `info` is writable.
    check(unsafe { output.function::<Function>(7)(output.pointer(), &raw mut info) })?;
    if info.attached == 0 {
        return Ok(None);
    }
    let [left, top, width, height] = area;
    let place = Rect {
        left: info.place.left - left,
        top: info.place.top - top,
        right: info.place.right - left,
        bottom: info.place.bottom - top,
    };
    let inside = 0 <= place.left
        && place.left < place.right
        && place.right <= width
        && 0 <= place.top
        && place.top < place.bottom
        && place.bottom <= height;
    // shortcut: a turned monitor has a turned picture; turn it back when someone
    // with such a monitor finds the slower way too slow.
    if !inside || info.rotation > 1 {
        return Err(io::Error::other("the monitor is turned or out of place"));
    }
    Ok(Some(place))
}

/// A graphics card that is ready for work.
#[derive(Debug)]
struct Device {
    device: Com,
    context: Com,
}

impl Device {
    fn new(create: CreateDevice, adapter: &Com) -> io::Result<Self> {
        let mut context = null_mut();
        let device = Com::from(|device| {
            // SAFETY: the pointers are null where that is allowed, and writable
            // where something is returned.
            unsafe {
                create(
                    adapter.pointer(),
                    D3D_DRIVER_TYPE_UNKNOWN,
                    null_mut(),
                    0,
                    null(),
                    0,
                    D3D11_SDK_VERSION,
                    device,
                    null_mut(),
                    &raw mut context,
                )
            }
        })?;
        let context = Com::from(|out| {
            // SAFETY: `out` is writable.
            unsafe { *out = context };
            0
        })?;
        Ok(Self { device, context })
    }
}

/// One monitor.
#[derive(Debug)]
struct Monitor {
    duplication: Com,
    context: Com,
    /// A texture that the processor can read.
    staging: Com,
    place: Rect,
    /// Set until the first picture, which is copied whole.
    first: bool,
}

impl Monitor {
    fn new(device: &Device, output: &Com, place: Rect) -> io::Result<Self> {
        type Duplicate = unsafe extern "system" fn(Handle, Handle, *mut Handle) -> i32;
        type CreateTexture = unsafe extern "system" fn(
            Handle,
            *const TextureInfo,
            *const c_void,
            *mut Handle,
        ) -> i32;
        type AddRef = unsafe extern "system" fn(Handle) -> u32;

        let output = output.view(&OUTPUT)?;
        let card = device.device.pointer();
        // SAFETY: this is `IDXGIOutput1::DuplicateOutput`, and `card` is a device.
        let duplication = Com::from(|out| unsafe {
            output.function::<Duplicate>(22)(output.pointer(), card, out)
        })?;
        let info = TextureInfo {
            width: unsigned(place.right - place.left),
            height: unsigned(place.bottom - place.top),
            levels: 1,
            array: 1,
            format: FORMAT_BGRA,
            samples: 1,
            quality: 0,
            usage: USAGE_STAGING,
            bind: 0,
            cpu_access: CPU_ACCESS_READ,
            other: 0,
        };
        // SAFETY: this is `ID3D11Device::CreateTexture2D`, and `info` lives
        // through the call.
        let staging = Com::from(|out| unsafe {
            device.device.function::<CreateTexture>(5)(card, &raw const info, null(), out)
        })?;
        let context = Com::from(|out| {
            // SAFETY: this is `IUnknown::AddRef`, for the second owner in `out`.
            unsafe {
                device.context.function::<AddRef>(1)(device.context.pointer());
                *out = device.context.pointer();
            }
            0
        })?;
        Ok(Self {
            duplication,
            context,
            staging,
            place,
            first: true,
        })
    }

    fn update(&mut self, picture: &mut [u8], size: Size) -> io::Result<bool> {
        type Acquire = unsafe extern "system" fn(Handle, u32, *mut FrameInfo, *mut Handle) -> i32;
        type Release = unsafe extern "system" fn(Handle) -> i32;

        let mut info = FrameInfo::default();
        let pointer = self.duplication.pointer();
        // SAFETY: this is `IDXGIOutputDuplication::AcquireNextFrame`. It does not
        // wait, and both results are writable.
        let frame = Com::from(|out| unsafe {
            self.duplication.function::<Acquire>(8)(pointer, 0, &raw mut info, out)
        });
        let frame = match frame {
            Err(err) if err.raw_os_error() == Some(WAIT_TIMEOUT) => return Ok(false),
            frame => frame?,
        };
        // Without a time, only the mouse pointer moved.
        let changed = if info.last_present == 0 {
            Ok(false)
        } else {
            self.copy(&frame, &info, picture, size)
        };
        drop(frame);
        // SAFETY: this is `IDXGIOutputDuplication::ReleaseFrame`, for the frame above.
        check(unsafe { self.duplication.function::<Release>(14)(pointer) })?;
        changed
    }

    fn copy(
        &mut self,
        frame: &Com,
        info: &FrameInfo,
        picture: &mut [u8],
        size: Size,
    ) -> io::Result<bool> {
        type CopyPart =
            unsafe extern "system" fn(Handle, Handle, u32, u32, u32, u32, Handle, u32, *const Box3);
        type Map = unsafe extern "system" fn(Handle, Handle, u32, u32, u32, *mut Mapped) -> i32;
        type Unmap = unsafe extern "system" fn(Handle, Handle, u32);

        let (width, height) = (
            self.place.right - self.place.left,
            self.place.bottom - self.place.top,
        );
        let whole = Rect {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        let mut parts = if self.first {
            vec![whole]
        } else {
            self.changed_parts(info)?
        };
        // Never trust a number that is used to write to memory.
        for part in &mut parts {
            part.left = part.left.clamp(0, width);
            part.right = part.right.clamp(part.left, width);
            part.top = part.top.clamp(0, height);
            part.bottom = part.bottom.clamp(part.top, height);
        }
        parts.retain(|part| part.left < part.right && part.top < part.bottom);
        if parts.is_empty() {
            return Ok(false);
        }

        let texture = frame.view(&TEXTURE)?;
        let (context, staging) = (self.context.pointer(), self.staging.pointer());
        for part in &parts {
            let [left, top, right, bottom] =
                [part.left, part.top, part.right, part.bottom].map(unsigned);
            let area = Box3 {
                left,
                top,
                front: 0,
                right,
                bottom,
                back: 1,
            };
            // SAFETY: this is `ID3D11DeviceContext::CopySubresourceRegion`. Both
            // textures have the size of the monitor, and the part is inside.
            unsafe {
                self.context.function::<CopyPart>(46)(
                    context,
                    staging,
                    0,
                    left,
                    top,
                    0,
                    texture.pointer(),
                    0,
                    &raw const area,
                );
            }
        }
        let mut mapped = Mapped {
            pixels: null(),
            row_bytes: 0,
            layer_bytes: 0,
        };
        // SAFETY: this is `ID3D11DeviceContext::Map`. It waits for the copies.
        check(unsafe {
            self.context.function::<Map>(14)(context, staging, 0, MAP_READ, 0, &raw mut mapped)
        })?;
        let picture_row = usize::from(size.width) * 4;
        for part in &parts {
            let length = offset(part.right - part.left) * 4;
            for y in part.top..part.bottom {
                let from = offset(y) * mapped.row_bytes as usize + offset(part.left) * 4;
                let to = offset(self.place.top + y) * picture_row
                    + offset(self.place.left + part.left) * 4;
                // SAFETY: the texture is mapped until `Unmap` below, and the row
                // of this part is inside it.
                let row = unsafe { std::slice::from_raw_parts(mapped.pixels.add(from), length) };
                picture[to..to + length].copy_from_slice(row);
            }
        }
        // SAFETY: this is `ID3D11DeviceContext::Unmap`, and nothing uses the
        // mapped pixels after it.
        unsafe { self.context.function::<Unmap>(15)(context, staging, 0) };
        self.first = false;
        Ok(true)
    }

    /// Asks which parts of the monitor changed.
    fn changed_parts(&self, info: &FrameInfo) -> io::Result<Vec<Rect>> {
        // SAFETY: these are `IDXGIOutputDuplication::GetFrameMoveRects` and
        // `GetFrameDirtyRects`, which fill their lists with these types.
        let (moves, mut parts) = unsafe {
            (
                self.list::<Move>(10, info.metadata_bytes)?,
                self.list::<Rect>(9, info.metadata_bytes)?,
            )
        };
        // What moved has changed where it is now. Where it was is in the list too.
        parts.extend(moves.iter().map(|moved| moved.to));
        Ok(parts)
    }

    /// Calls the function at `place`, which fills a list of up to `bytes` bytes.
    ///
    /// # Safety
    ///
    /// The function must take the size of a list of `T`, the list, and a place
    /// for the size that it used. Every value of `T` must be valid.
    unsafe fn list<T: Copy + Default>(&self, place: usize, bytes: u32) -> io::Result<Vec<T>> {
        type Function = unsafe extern "system" fn(Handle, u32, Handle, *mut u32) -> i32;
        let mut list = vec![T::default(); bytes as usize / size_of::<T>()];
        let size = u32::try_from(list.len() * size_of::<T>()).map_err(io::Error::other)?;
        let mut used = 0;
        // SAFETY: the list has `size` writable bytes, and the caller knows the
        // function.
        check(unsafe {
            self.duplication.function::<Function>(place)(
                self.duplication.pointer(),
                size,
                list.as_mut_ptr().cast(),
                &raw mut used,
            )
        })?;
        list.truncate(used as usize / size_of::<T>());
        Ok(list)
    }
}

/// A number that is known not to be negative.
fn unsigned(number: i32) -> u32 {
    u32::try_from(number).unwrap_or(0)
}

/// The same, as a place in memory.
fn offset(number: i32) -> usize {
    unsigned(number) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn structures_have_the_size_windows_expects() {
        assert_eq!(size_of::<Guid>(), 16);
        assert_eq!(size_of::<OutputInfo>(), 96);
        assert_eq!(size_of::<FrameInfo>(), 48);
        assert_eq!(size_of::<Move>(), 24);
        assert_eq!(size_of::<TextureInfo>(), 44);
        assert_eq!(size_of::<Mapped>(), 16);
    }
}
