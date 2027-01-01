//! Turns the keys a client sends into keys Windows knows.

/// A key that does nothing. Without one between them, Windows takes Alt and Shift
/// for its own shortcut, which changes the keyboard layout.
pub(crate) const NOTHING: Key = Key::Virtual {
    code: 0xe8,
    extended: false,
};

/// A key to press on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Key {
    /// A place on the keyboard. The keyboard layout of Windows decides what it types.
    Scan { code: u8, extended: bool },
    /// A Windows virtual key.
    Virtual { code: u8, extended: bool },
    /// A character, whatever the keyboard layout. It is typed, not held.
    Text(char),
}

/// Finds the key for a scan code in the RFB form, where the high bit stands
/// for the prefix 0xe0.
pub(crate) fn from_scan_code(code: u32) -> Option<Key> {
    match u8::try_from(code).ok()? {
        0 | 0x80 => None,
        // Print Screen and Pause have scan codes of several bytes.
        0x54 | 0xb7 => Some(Key::Virtual {
            code: 0x2c,
            extended: true,
        }),
        0xc6 => Some(Key::Virtual {
            code: 0x13,
            extended: false,
        }),
        code => Some(Key::Scan {
            code: code & 0x7f,
            extended: code & 0x80 != 0,
        }),
    }
}

/// Finds the key for an X11 key symbol, for clients that send no scan codes.
/// In a `shortcut`, such as Ctrl+C, letters and digits are keys, not text.
pub(crate) fn from_keysym(keysym: u32, shortcut: bool) -> Option<Key> {
    let low = keysym.to_le_bytes()[0];
    let (code, extended) = match keysym {
        0xff08 | 0xff09 | 0xff0d | 0xff1b => (low, false),
        0xff13 => (0x13, false),                                  // Pause
        0xff14 => (0x91, false),                                  // Scroll Lock
        0xff50 => (0x24, true),                                   // Home
        0xff51..=0xff54 => (low - 0x51 + 0x25, true),             // Left, Up, Right, Down
        0xff55 => (0x21, true),                                   // Page Up
        0xff56 => (0x22, true),                                   // Page Down
        0xff57 => (0x23, true),                                   // End
        0xff61 => (0x2c, true),                                   // Print Screen
        0xff63 => (0x2d, true),                                   // Insert
        0xff67 => (0x5d, true),                                   // Menu
        0xff7f => (0x90, true),                                   // Num Lock
        0xff8d => (0x0d, true),                                   // Enter on the number pad
        0xffaa | 0xffab | 0xffad | 0xffae => (low - 0x40, false), // * + - . there
        0xffaf => (0x6f, true),                                   // / there
        0xffb0..=0xffb9 => (low - 0xb0 + 0x60, false),            // 0 to 9 there
        0xffbe..=0xffd5 => (low - 0xbe + 0x70, false),            // F1 to F24
        0xffe1 => (0xa0, false),                                  // Left Shift
        0xffe2 => (0xa1, false),                                  // Right Shift
        0xffe3 => (0xa2, false),                                  // Left Ctrl
        0xffe4 => (0xa3, true),                                   // Right Ctrl
        0xffe5 => (0x14, false),                                  // Caps Lock
        0xffe9 => (0xa4, false),                                  // Left Alt
        0xffea | 0xfe03 => (0xa5, true),                          // Right Alt, AltGr
        0xffe7 | 0xffeb => (0x5b, true),                          // Left Windows key
        0xffe8 | 0xffec => (0x5c, true),                          // Right Windows key
        0xffff => (0x2e, true),                                   // Delete
        _ => {
            let text = text(keysym)?;
            if !(shortcut && text.is_ascii_alphanumeric()) {
                return Some(Key::Text(text));
            }
            (low.to_ascii_uppercase(), false)
        }
    };
    Some(Key::Virtual { code, extended })
}

/// Whether holding `key` makes the next letter a shortcut: Ctrl, Alt or Windows,
/// but not `AltGr`, which types characters.
pub(crate) fn makes_shortcuts(key: Key) -> bool {
    matches!(
        key,
        Key::Virtual {
            code: 0xa2..=0xa4 | 0x5b | 0x5c,
            ..
        }
    )
}

/// The digit of `key` if, with the keys in `held`, it is `Ctrl+Alt+Shift` and a digit
/// above the letters. The right Alt does not count: it is `AltGr`, which types
/// characters.
pub(crate) fn chosen_monitor(key: Key, held: &[Key]) -> Option<usize> {
    // Without Shift, TigerVNC would keep it for itself.
    let digit = match key {
        Key::Scan {
            code: code @ 2..=11,
            extended: false,
        } => (code - 1) % 10,
        Key::Virtual {
            code: code @ b'0'..=b'9',
            extended: false,
        } => code - b'0',
        _ => return None,
    };
    let holds = |scan_codes: &[u8], virtual_keys: &[u8]| {
        held.iter().any(|key| match key {
            Key::Scan { code, .. } => scan_codes.contains(code),
            Key::Virtual { code, .. } => virtual_keys.contains(code),
            Key::Text(_) => false,
        })
    };
    let alt_gr = held.iter().any(|key| {
        matches!(
            key,
            Key::Scan {
                code: 0x38,
                extended: true
            } | Key::Virtual { code: 0xa5, .. }
        )
    });
    let all = holds(&[0x1d], &[0xa2, 0xa3])
        && holds(&[0x38], &[0xa4])
        && holds(&[0x2a, 0x36], &[0xa0, 0xa1]);
    (all && !alt_gr).then_some(digit.into())
}

fn text(keysym: u32) -> Option<char> {
    let code = match keysym {
        0x20..=0xff | 0x20ac => keysym,
        // The letters of Turkish that are not in Latin-1.
        0x01aa => 0x15e, // Ş
        0x01ba => 0x15f, // ş
        0x02a9 => 0x130, // İ
        0x02ab => 0x11e, // Ğ
        0x02b9 => 0x131, // ı
        0x02bb => 0x11f, // ğ
        0x0100_0000..=0x0110_ffff => keysym - 0x0100_0000,
        _ => return None,
    };
    char::from_u32(code).filter(|c| !c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_scan_codes() {
        assert_eq!(
            from_scan_code(0x1e),
            Some(Key::Scan {
                code: 0x1e,
                extended: false
            })
        );
        // AltGr, which Turkish keyboards need for @ and €.
        assert_eq!(
            from_scan_code(0xb8),
            Some(Key::Scan {
                code: 0x38,
                extended: true
            })
        );
        assert_eq!(
            from_scan_code(0xc6),
            Some(Key::Virtual {
                code: 0x13,
                extended: false
            })
        );
        for unknown in [0, 0x80, 0x100, u32::MAX] {
            assert_eq!(from_scan_code(unknown), None);
        }
    }

    #[test]
    fn types_turkish_letters_sent_either_way() {
        let old = [0xfe, 0x1ba, 0x2b9, 0x2bb, 0x2a9, 0x1aa, 0x2ab].map(|k| from_keysym(k, false));
        assert_eq!(
            old,
            ['þ', 'ş', 'ı', 'ğ', 'İ', 'Ş', 'Ğ'].map(|c| Some(Key::Text(c)))
        );
        for letter in "ğüşıöçİ@€\\".chars() {
            let keysym = 0x0100_0000 + u32::from(letter);
            assert_eq!(from_keysym(keysym, false), Some(Key::Text(letter)));
        }
    }

    #[test]
    fn a_letter_is_a_key_only_in_a_shortcut() {
        assert_eq!(from_keysym(0x63, false), Some(Key::Text('c')));
        let key = Key::Virtual {
            code: b'C',
            extended: false,
        };
        assert_eq!(from_keysym(0x63, true), Some(key));
        let altgr = from_keysym(0xfe03, false).unwrap();
        assert!(!makes_shortcuts(altgr));
        assert!(makes_shortcuts(from_keysym(0xffe3, false).unwrap()));
    }

    #[test]
    fn finds_keys_that_type_nothing() {
        let cases = [
            (0xff0d, 0x0d, false),
            (0xff54, 0x28, true),
            (0xffae, 0x6e, false),
            (0xffb9, 0x69, false),
            (0xffd5, 0x87, false),
        ];
        for (keysym, code, extended) in cases {
            assert_eq!(
                from_keysym(keysym, false),
                Some(Key::Virtual { code, extended })
            );
        }
    }

    #[test]
    fn finds_the_monitor_to_show() {
        let scan = |code| from_scan_code(code).unwrap();
        let [ctrl, alt, shift, alt_gr] = [0x1d, 0x38, 0x36, 0xb8].map(scan);
        let held = [ctrl, alt, shift];
        assert_eq!(chosen_monitor(scan(2), &held), Some(1));
        assert_eq!(chosen_monitor(scan(10), &held), Some(9));
        assert_eq!(chosen_monitor(scan(11), &held), Some(0));
        assert_eq!(chosen_monitor(scan(12), &held), None);
        assert_eq!(chosen_monitor(scan(0x1e), &held), None);
        for held in [
            &[ctrl, alt][..],
            &[ctrl, shift],
            &[alt, shift],
            &[ctrl, alt_gr, shift],
            &[ctrl, alt, alt_gr, shift],
        ] {
            assert_eq!(chosen_monitor(scan(2), held), None);
        }
        let held = [0xffe3, 0xffe9, 0xffe1].map(|keysym| from_keysym(keysym, false).unwrap());
        let three = from_keysym('3'.into(), true).unwrap();
        assert_eq!(chosen_monitor(three, &held), Some(3));
    }

    #[test]
    fn ignores_symbols_that_are_not_text() {
        for keysym in [0, 0x1f, 0x7f, 0x0100_0007, 0x0100_d800, 0xff00, u32::MAX] {
            assert_eq!(from_keysym(keysym, false), None, "{keysym:#x}");
        }
    }
}
