# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.7.1] - 2027-01-02

### Fixed

- Ending ayna with Ctrl+C, or by closing its window, releases the keys and mouse buttons that the viewer holds. Before, they could stay pressed.
- A viewer that connects again after its network was lost gets the screen at once. Before, it could wait for 10 seconds.
- ayna makes a new certificate only if the key of the old one is gone. Before, any problem with it, even a short one, gave ayna another pin without a word. Now it says what is wrong and does not start.

## [0.7.0] - 2027-01-02

### Security

- The file with the hash of the password is much harder to guess the password from: the hash has a salt and is slow (PBKDF2, 600,000 rounds). Your password stays the same. ayna changes the file when it starts, and older versions cannot read it after that.
- Passwords are checked one at a time, so that strangers on the network cannot keep every processor busy.

## [0.6.0] - 2027-01-01

### Changed

- Text takes about a third less data, and what is scrolled up or down takes about a tenth: the viewer copies what it has already.
- ayna uses less of the processor: it looks only at the rows that changed, and where Windows does not say what changed, it looks twice a second instead of 30 times while nothing happens.

## [0.5.0] - 2027-01-01

### Added

- Ctrl+Alt+Shift and a digit shows another monitor, or all of them for 0, while a viewer is connected.
- `--scale` makes the picture smaller, for viewers that cannot make it fit their window.

### Changed

- New passwords have 8 signs instead of 16, and no dashes. Older ones still work.
- The session ends if something closes or hides the sign on the screen.

### Fixed

- A viewer no longer loses the session now and then while much of the screen changes. The last bytes of an update could stay behind.
- A viewer whose network is lost is let go after about 20 seconds, and its keys are released.
- Text that is selected in the console no longer keeps new viewers out.
- Connections that are reset at once no longer slow down other viewers.
- A crash while a viewer comes in no longer takes its place at the door for good.

## [0.4.0] - 2027-01-01

### Added

- Text on the clipboard is shared in both directions, in any language.
- `--monitor` shows only one monitor.
- A sign on the screen says who is connected.

## [0.3.0] - 2027-01-01

### Added

- `--listen` opens ayna to other computers, always with TLS and a password that ayna makes. `--new-password` makes another one.

### Changed

- A new viewer takes the place of the last one instead of waiting for it.

### Fixed

- A viewer that stays at the door, or leaves too early, no longer stops others from connecting.

## [0.2.1] - 2027-01-01

### Changed

- Taking a picture of the screen is much faster and uses less of the CPU, because Windows now says what changed (Desktop Duplication). Where that does not work, ayna takes pictures as before.

## [0.2.0] - 2027-01-01

### Added

- The viewer shows the mouse pointer of this computer.
- The viewer follows when the screen size changes.

### Changed

- Only the parts of the screen that changed are sent, compressed with ZRLE if the viewer knows it.

## [0.1.0] - 2027-01-01

### Added

- A VNC server for Windows that shows all monitors and takes the mouse and the keyboard. It listens only on `127.0.0.1`.
