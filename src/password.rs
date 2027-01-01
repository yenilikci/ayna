//! The password for viewers on the network.
//!
//! ayna makes it, so it is never weak. That is why a plain hash is enough to
//! keep: nobody can try 2^80 passwords.

use std::fs;
use std::io;
use std::path::Path;

use crate::win::crypto::{random, sha256};

/// 32 signs, without those that look alike.
const SIGNS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
const LENGTH: usize = 16;

/// What ayna remembers of the password.
pub(crate) struct Password {
    hash: [u8; 32],
}

impl Password {
    /// Loads the password in `file`.
    pub(crate) fn load(file: &Path) -> io::Result<Self> {
        let hash = fs::read(file)?.try_into().map_err(|_| {
            io::Error::other("the password file is damaged; make a new one with --new-password")
        })?;
        Ok(Self { hash })
    }

    /// Makes a new password and keeps its hash in `file`. Returns it in clear,
    /// which is the only chance to show it.
    pub(crate) fn make(file: &Path) -> io::Result<(Self, String)> {
        let mut bytes = [0; LENGTH];
        random(&mut bytes)?;
        let signs: Vec<char> = bytes
            .iter()
            .map(|byte| SIGNS[usize::from(byte % 32)].into())
            .collect();
        let groups: Vec<String> = signs
            .chunks(4)
            .map(|group| group.iter().collect())
            .collect();
        let text = groups.join("-");
        let hash = sha256(text.as_bytes())?;
        fs::write(file, hash)?;
        Ok((Self { hash }, text))
    }

    /// Whether `text` is the password. Takes as long for a wrong one.
    pub(crate) fn is(&self, text: &[u8]) -> bool {
        sha256(text).is_ok_and(|hash| {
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
        assert_eq!(text.len(), 19);
        assert!(!fs::read(&file).unwrap().starts_with(text.as_bytes()));

        fs::write(&file, b"short").unwrap();
        assert!(Password::load(&file).is_err());
        fs::remove_file(&file).unwrap();
        assert!(Password::load(&file).is_err());
    }
}
