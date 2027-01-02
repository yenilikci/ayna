//! What Windows does for encryption: random numbers, hashes and a certificate.
//!
//! Windows keeps the private key of the certificate for this user. ayna never
//! sees it, and only the certificate is in a file.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::path::Path;
use std::ptr::null_mut;

use schannel::RawPointer as _;
use schannel::cert_context::CertContext;

use super::{Handle, check, find};

const KEYS: &str = "Microsoft Software Key Storage Provider";
const X509: u32 = 1;
const NAME_TEXT: u32 = 3;
const OVERWRITE_KEY: u32 = 0x80;
/// Compare the key with the certificate, ask the user nothing, and use the
/// key storage above.
const COMPARE_SILENT_NCRYPT: u32 = 0x4 | 0x40 | 0x4_0000;
/// `NTE_BAD_KEYSET`, `NTE_NO_KEY` and `NTE_BAD_PUBLIC_KEY`: there is no such
/// key, or it belongs to another certificate.
const KEY_GONE: [i32; 3] = [-0x7ff6_ffea, -0x7ff6_fff3, -0x7ff6_ffeb];
const SYSTEM_RANDOM: u32 = 2;
/// A number that stands for SHA-256.
const SHA256: usize = 0x41;
/// A number that stands for HMAC with SHA-256.
const HMAC_SHA256: usize = 0xb1;
const YEARS: u16 = 10;
/// What comes before the 65 bytes of a P-256 key in a certificate.
const KEY_HEADER: [u8; 26] = [
    0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a,
    0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
];

/// `CRYPT_DATA_BLOB`.
#[repr(C)]
struct Blob {
    length: u32,
    data: *mut u8,
}

/// `CRYPT_ALGORITHM_IDENTIFIER`.
#[repr(C)]
struct Algorithm {
    id: *const i8,
    parameters: Blob,
}

/// `CERT_CONTEXT`.
#[repr(C)]
struct Certificate {
    encoding: u32,
    data: *const u8,
    length: u32,
    info: Handle,
    store: Handle,
}

/// `CRYPT_KEY_PROV_INFO`.
#[repr(C)]
struct KeyPlace {
    name: *const u16,
    storage: *const u16,
    kind: u32,
    flags: u32,
    parameter_count: u32,
    parameters: Handle,
    spec: u32,
}

/// `SYSTEMTIME`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct Time {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millisecond: u16,
}

#[link(name = "bcrypt")]
unsafe extern "system" {
    fn BCryptGenRandom(algorithm: Handle, buffer: *mut u8, length: u32, flags: u32) -> i32;
    fn BCryptHash(
        algorithm: usize,
        secret: *const u8,
        secret_length: u32,
        input: *const u8,
        input_length: u32,
        output: *mut u8,
        output_length: u32,
    ) -> i32;
    fn BCryptDeriveKeyPBKDF2(
        algorithm: usize,
        secret: *const u8,
        secret_length: u32,
        salt: *const u8,
        salt_length: u32,
        rounds: u64,
        output: *mut u8,
        output_length: u32,
        flags: u32,
    ) -> i32;
}

#[link(name = "crypt32")]
unsafe extern "system" {
    fn CertStrToNameW(
        encoding: u32,
        text: *const u16,
        kind: u32,
        reserved: Handle,
        name: *mut u8,
        length: *mut u32,
        error: *mut *const u16,
    ) -> i32;
    fn CertCreateSelfSignCertificate(
        key: usize,
        name: *const Blob,
        flags: u32,
        place: *const KeyPlace,
        algorithm: *const Algorithm,
        start: *const Time,
        end: *const Time,
        extensions: Handle,
    ) -> *const Certificate;
    fn CertFreeCertificateContext(certificate: *const Certificate) -> i32;
    fn CryptAcquireCertificatePrivateKey(
        certificate: *const c_void,
        flags: u32,
        parameters: Handle,
        key: *mut usize,
        spec: *mut u32,
        must_free: *mut i32,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    safe fn GetSystemTime(time: &mut Time);
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// An object of the key storage.
struct Stored(usize);

impl Drop for Stored {
    fn drop(&mut self) {
        type Free = unsafe extern "system" fn(usize) -> i32;
        // SAFETY: this is the type of the function, and the object is not used again.
        if let Ok(free) = unsafe { find::<Free>("ncrypt.dll", c"NCryptFreeObject") } {
            // SAFETY: as above.
            unsafe { free(self.0) };
        }
    }
}

/// Fills `buffer` with numbers that nobody can guess.
pub(crate) fn random(buffer: &mut [u8]) -> io::Result<()> {
    let length = u32::try_from(buffer.len()).map_err(io::Error::other)?;
    // SAFETY: `buffer` has `length` writable bytes.
    check(unsafe { BCryptGenRandom(null_mut(), buffer.as_mut_ptr(), length, SYSTEM_RANDOM) })
}

pub(crate) fn sha256(data: &[u8]) -> io::Result<[u8; 32]> {
    let length = u32::try_from(data.len()).map_err(io::Error::other)?;
    let mut hash = [0; 32];
    // SAFETY: both lengths are those of the slices, and there is no secret.
    check(unsafe {
        BCryptHash(
            SHA256,
            std::ptr::null(),
            0,
            data.as_ptr(),
            length,
            hash.as_mut_ptr(),
            32,
        )
    })?;
    Ok(hash)
}

/// A hash that takes long on purpose: PBKDF2 with HMAC-SHA-256.
pub(crate) fn slow_hash(data: &[u8; 32], salt: &[u8], rounds: u64) -> io::Result<[u8; 32]> {
    let length = u32::try_from(salt.len()).map_err(io::Error::other)?;
    let mut hash = [0; 32];
    // SAFETY: all lengths are those of the slices.
    check(unsafe {
        BCryptDeriveKeyPBKDF2(
            HMAC_SHA256,
            data.as_ptr(),
            32,
            salt.as_ptr(),
            length,
            rounds,
            hash.as_mut_ptr(),
            32,
            0,
        )
    })?;
    Ok(hash)
}

/// Loads the certificate in `file`. Makes a new one, with a new key called
/// `key`, if there is none or if its key is gone. Any other problem is an error:
/// a new certificate has another pin, which people would have to check again.
pub(crate) fn certificate(file: &Path, key: &str) -> io::Result<CertContext> {
    match fs::read(file) {
        Ok(data) => match with_key(&data, key) {
            Err(err)
                if err
                    .raw_os_error()
                    .is_some_and(|code| KEY_GONE.contains(&code)) => {}
            Err(err) => {
                let file = file.display();
                let message = format!("{err}. If this stays so, delete {file} to get a new one");
                return Err(io::Error::new(err.kind(), message));
            }
            found => return found,
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    let data = make_certificate(key)?;
    fs::write(file, &data)?;
    with_key(&data, key)
}

/// The hash of the public key in a certificate of ayna.
pub(crate) fn key_hash(certificate: &CertContext) -> io::Result<[u8; 32]> {
    let data = certificate.to_der();
    let key = data
        .windows(KEY_HEADER.len() + 65)
        .find(|part| part.starts_with(&KEY_HEADER))
        .ok_or_else(|| io::Error::other("the certificate has no key that ayna knows"))?;
    sha256(key)
}

/// Reads a certificate and ties it to its private key. Fails if they do not
/// belong together.
fn with_key(data: &[u8], key: &str) -> io::Result<CertContext> {
    let certificate = CertContext::new(data)?;
    certificate
        .set_key_prov_info()
        .container(key)
        .provider(KEYS)
        .silent(true)
        .set()?;
    let (mut handle, mut spec, mut must_free) = (0, 0, 0);
    // SAFETY: the certificate lives through the call, and the results are writable.
    let found = unsafe {
        CryptAcquireCertificatePrivateKey(
            certificate.as_ptr(),
            COMPARE_SILENT_NCRYPT,
            null_mut(),
            &raw mut handle,
            &raw mut spec,
            &raw mut must_free,
        )
    };
    if found == 0 {
        return Err(io::Error::last_os_error());
    }
    if must_free != 0 {
        drop(Stored(handle));
    }
    Ok(certificate)
}

fn make_key(name: &str) -> io::Result<Stored> {
    type Open = unsafe extern "system" fn(*mut usize, *const u16, u32) -> i32;
    type Create =
        unsafe extern "system" fn(usize, *mut usize, *const u16, *const u16, u32, u32) -> i32;
    type Finish = unsafe extern "system" fn(usize, u32) -> i32;
    // SAFETY: the types are those of the documentation.
    let (open, create, finish) = unsafe {
        (
            find::<Open>("ncrypt.dll", c"NCryptOpenStorageProvider")?,
            find::<Create>("ncrypt.dll", c"NCryptCreatePersistedKey")?,
            find::<Finish>("ncrypt.dll", c"NCryptFinalizeKey")?,
        )
    };
    let mut storage = Stored(0);
    // SAFETY: the name ends with a zero, and the result is writable.
    check(unsafe { open(&raw mut storage.0, wide(KEYS).as_ptr(), 0) })?;
    let mut key = Stored(0);
    let (algorithm, name) = (wide("ECDSA_P256"), wide(name));
    // SAFETY: as above. The storage is open.
    check(unsafe {
        create(
            storage.0,
            &raw mut key.0,
            algorithm.as_ptr(),
            name.as_ptr(),
            0,
            OVERWRITE_KEY,
        )
    })?;
    // SAFETY: the key was just created.
    check(unsafe { finish(key.0, 0) })?;
    Ok(key)
}

/// Makes a certificate with the name of this computer, signed by itself.
fn make_certificate(key_name: &str) -> io::Result<Vec<u8>> {
    let key = make_key(key_name)?;
    let computer = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "ayna".into());
    let text = wide(&format!("CN=\"{}\"", computer.replace('"', "")));
    let mut name = [0; 512];
    let mut length = 512;
    // SAFETY: the text ends with a zero, and `name` has `length` writable bytes.
    let named = unsafe {
        CertStrToNameW(
            X509,
            text.as_ptr(),
            NAME_TEXT,
            null_mut(),
            name.as_mut_ptr(),
            &raw mut length,
            null_mut(),
        )
    };
    if named == 0 {
        return Err(io::Error::last_os_error());
    }
    let name = Blob {
        length,
        data: name.as_mut_ptr(),
    };
    let algorithm = Algorithm {
        // ECDSA with SHA-256.
        id: c"1.2.840.10045.4.3.2".as_ptr().cast(),
        parameters: Blob {
            length: 0,
            data: null_mut(),
        },
    };
    let mut now = Time::default();
    GetSystemTime(&mut now);
    let month = Time {
        year: now.year,
        month: now.month,
        // Every month has this day.
        day: 1,
        ..Time::default()
    };
    // The clock of the viewer may be behind.
    let start = Time {
        year: now.year - 1,
        ..month
    };
    // shortcut: nothing renews the certificate; when YEARS are over, the viewer
    // warns, and deleting the file makes a new one.
    let end = Time {
        year: now.year + YEARS,
        ..month
    };
    let (key_name, storage) = (wide(key_name), wide(KEYS));
    let place = KeyPlace {
        name: key_name.as_ptr(),
        storage: storage.as_ptr(),
        kind: 0,
        flags: 0,
        parameter_count: 0,
        parameters: null_mut(),
        spec: 0,
    };
    // SAFETY: every pointer is to a value that lives through the call.
    let certificate = unsafe {
        CertCreateSelfSignCertificate(
            key.0,
            &raw const name,
            0,
            &raw const place,
            &raw const algorithm,
            &raw const start,
            &raw const end,
            null_mut(),
        )
    };
    if certificate.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the certificate has `length` bytes of data until it is freed.
    unsafe {
        let data = std::slice::from_raw_parts((*certificate).data, (*certificate).length as usize);
        let data = data.to_vec();
        CertFreeCertificateContext(certificate);
        Ok(data)
    }
}

/// Removes a key that a test made.
#[cfg(test)]
pub(crate) fn delete_key(certificate: &CertContext) {
    type Delete = unsafe extern "system" fn(usize, u32) -> i32;
    let (mut handle, mut spec, mut must_free) = (0, 0, 0);
    // SAFETY: as in `with_key`. Deleting also frees the key.
    unsafe {
        CryptAcquireCertificatePrivateKey(
            certificate.as_ptr(),
            COMPARE_SILENT_NCRYPT,
            null_mut(),
            &raw mut handle,
            &raw mut spec,
            &raw mut must_free,
        );
        find::<Delete>("ncrypt.dll", c"NCryptDeleteKey").unwrap()(handle, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes() {
        let hash = sha256(b"abc").unwrap();
        assert_eq!(hash[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(hash[28..], [0xf2, 0x00, 0x15, 0xad]);
    }

    #[test]
    fn hashes_slowly() {
        // The same as in Node.js: pbkdf2Sync(Buffer.alloc(32, 7), "salt", 4096, 32, "sha256").
        let hash = slow_hash(&[7; 32], b"salt", 4096).unwrap();
        assert_eq!(hash[..4], [0xfa, 0x36, 0x66, 0xb2]);
        assert_eq!(hash[28..], [0x1a, 0xca, 0x79, 0x55]);
    }

    #[test]
    fn random_numbers_differ() {
        let (mut a, mut b) = ([0; 16], [0; 16]);
        random(&mut a).unwrap();
        random(&mut b).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn keeps_a_certificate_until_its_key_is_gone() {
        let key = format!("ayna-test-{}", std::process::id());
        let file = std::env::temp_dir().join(&key);
        let first = certificate(&file, &key).unwrap();
        let again = certificate(&file, &key).unwrap();
        assert_eq!(first.to_der(), again.to_der());
        assert_eq!(key_hash(&first).unwrap(), key_hash(&again).unwrap());

        delete_key(&first);
        let new = certificate(&file, &key).unwrap();
        assert_ne!(first.to_der(), new.to_der());
        // Another problem does not cost the key.
        fs::write(&file, "damaged").unwrap();
        assert!(certificate(&file, &key).is_err());
        assert!(with_key(new.to_der(), &key).is_ok());
        // The file of another key.
        fs::write(&file, first.to_der()).unwrap();
        assert!(with_key(first.to_der(), &key).is_err());
        let newest = certificate(&file, &key).unwrap();
        assert_ne!(first.to_der(), newest.to_der());
        delete_key(&newest);
        fs::remove_file(&file).unwrap();
    }
}
