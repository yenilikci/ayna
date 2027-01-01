# ayna

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A small VNC server for Windows that only this computer can reach

## Install

```sh
cargo install --locked --git https://github.com/yenilikci/ayna
```

## Usage

```sh
ayna                # listens on 127.0.0.1:5900
ayna --port 5901
```

Press Ctrl+C to stop. To try it on the same computer, connect a VNC viewer such as [TigerVNC](https://tigervnc.org) in view-only mode:

```sh
vncviewer -ViewOnly 127.0.0.1::5900
```

Without `-ViewOnly`, each key you type in the viewer comes back to the viewer, again and again.

To connect from another computer, use an SSH tunnel. This needs an SSH server on the computer that runs ayna:

```sh
ssh -L 5900:127.0.0.1:5900 user@computer
```

The viewer then connects to `127.0.0.1:5900` on your side.

## What to expect

- It shows all monitors as one picture with the mouse pointer, and takes the mouse and the keyboard.
- **There is no password.** ayna listens only on `127.0.0.1`, so no other computer can connect directly, but every program and user on this computer can. Do not run it on a computer you share.
- One viewer at a time. The next one waits until the first one leaves.
- It sends only the parts of the screen that changed, compressed with ZRLE if the viewer knows it.
- It takes pictures with Desktop Duplication, where Windows says what changed. On a 5120x1440 desktop that takes about 1.5 ms after a small change, and ayna used 5 to 11% of a CPU core with a viewer connected.
- Where Desktop Duplication does not work, such as with a turned monitor, it copies the whole screen each time. That took 45 to 65 ms on the same desktop, and a third of a CPU core.
- Windows does not let a normal program show the lock screen or the administrator prompt (UAC), and ignores the viewer's mouse and keyboard while a window of an administrator is in front.
- If the screen size changes, the viewer follows. One that cannot is disconnected and has to connect again.
- The clipboard is not shared.

Viewers that send scan codes, as TigerVNC does, use the keyboard layout of this computer. For other viewers ayna types the character they send.

## Development

Requires [rustup](https://rustup.rs). The toolchain version comes from `rust-toolchain.toml`.

```sh
cargo fmt --all
scripts/check.sh   # every check; it says what to install if a tool is missing
```

On Windows, run the script from Git Bash. See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow.

## Security

Please report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
