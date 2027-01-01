//! The password for viewers on the network.
//!
//! ayna makes it, so it is never an easy one. It is short enough to type: at 32
//! tries a second, all that the guard allows, half of the 2^40 passwords take
//! more than 500 years. Who has the file with the hash can try much faster, so
//! that hash is slow and has a salt.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use crate::win::crypto::{random, sha256, slow_hash};

/// 32 signs, without those that look alike.
const SIGNS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
const LENGTH: usize = 8;
const SALT: usize = 16;
/// How often the hash is repeated. The file does not say it: with another
/// number, the passwords that people have would be wrong.
const ROUNDS: u64 = 600_000;

/// What ayna remembers of the password.
pub(crate) struct Password {
    salt: [u8; SALT],
    hash: [u8; 32],
    /// One try at a time, so that strangers cannot keep every processor busy.
    turn: Mutex<()>,
}

impl Password {
    /// Loads the password in `file`.
    pub(crate) fn load(file: &Path) -> io::Result<Self> {
        let data = fs::read(file)?;
        // Up to 0.6.0 the file was only the fast hash.
        if let Ok(fast) = data.as_slice().try_into() {
            return Self::keep(file, fast);
        }
        if let Some((salt, hash)) = data.split_first_chunk() {
            if let Ok(hash) = hash.try_into() {
                return Ok(Self {
                    salt: *salt,
                    hash,
                    turn: Mutex::new(()),
                });
            }
        }
        Err(io::Error::other(
            "the password file is damaged; make a new one with --new-password",
        ))
    }

    /// Keeps the password with this fast hash in `file`, as a slow hash.
    fn keep(file: &Path, fast: &[u8; 32]) -> io::Result<Self> {
        let mut salt = [0; SALT];
        random(&mut salt)?;
        let hash = slow_hash(fast, &salt, ROUNDS)?;
        fs::write(file, [&salt[..], &hash].concat())?;
        Ok(Self {
            salt,
            hash,
            turn: Mutex::new(()),
        })
    }

    /// Makes a new password and keeps its hash in `file`. Returns it in clear,
    /// which is the only chance to show it.
    pub(crate) fn make(file: &Path) -> io::Result<(Self, String)> {
        let mut bytes = [0; LENGTH];
        random(&mut bytes)?;
        let text: String = bytes
            .iter()
            .map(|byte| char::from(SIGNS[usize::from(byte % 32)]))
            .collect();
        Ok((Self::keep(file, &sha256(text.as_bytes())?)?, text))
    }

    /// Whether `text` is the password. Takes as long for a wrong one.
    pub(crate) fn is(&self, text: &[u8]) -> bool {
        let _turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let hash = sha256(text).and_then(|fast| slow_hash(&fast, &self.salt, ROUNDS));
        hash.is_ok_and(|hash| {
            let pairs = hash.iter().zip(&self.hash);
            pairs.fold(0, |differences, (a, b)| differences | (a ^ b)) == 0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_only_the_last_password() {
        let file = std::env::temp_dir().join(format!("ayna-test-password-{}", std::process::id()));
        let (_, old) = Password::make(&file).unwrap();
        let (_, text) = Password::make(&file).unwrap();
        let password = Password::load(&file).unwrap();
        assert!(password.is(text.as_bytes()));
        assert!(!password.is(old.as_bytes()));
        assert!(!password.is(b""));
        assert_eq!(text.len(), 8);
        assert!(!fs::read(&file).unwrap().starts_with(text.as_bytes()));

        fs::write(&file, b"short").unwrap();
        assert!(Password::load(&file).is_err());
        fs::remove_file(&file).unwrap();
        assert!(Password::load(&file).is_err());
    }

    #[test]
    fn slows_down_the_hash_of_an_older_ayna() {
        let file = std::env::temp_dir().join(format!("ayna-test-older-{}", std::process::id()));
        let fast = sha256(b"abcdefgh").unwrap();
        fs::write(&file, fast).unwrap();
        // The first time it changes the file, the second time it reads that.
        for _ in 0..2 {
            let password = Password::load(&file).unwrap();
            assert!(password.is(b"abcdefgh"));
            assert!(!password.is(b"abcdefgi"));
            let data = fs::read(&file).unwrap();
            assert_eq!(data.len(), SALT + 32);
            assert!(!data.windows(4).any(|part| part == &fast[..4]));
        }
        fs::remove_file(&file).unwrap();
    }
}
