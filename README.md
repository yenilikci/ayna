# ayna

[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

A small VNC server for Windows, encrypted on the network. See it at [yenilikci.github.io/ayna](https://yenilikci.github.io/ayna/).

ayna is young: expect rough edges, and please [report](https://github.com/yenilikci/ayna/issues) them.

## Install

Download the `.zip` for 64-bit Windows from the [latest release](https://github.com/yenilikci/ayna/releases/latest) and unpack it. The program is not signed, so Windows may warn about an unknown publisher.

Or build it with Rust:

```sh
cargo install --locked ayna
```

Give `ayna.exe` a folder of its own, not the one for downloads. Windows loads some libraries from the folder of a program first, so a bad file next to it would run as part of ayna.

## Usage

```sh
ayna                    # only this computer can connect, at 127.0.0.1:5900
ayna --listen 0.0.0.0   # other computers can connect, with a password
ayna --monitor 1        # show only the first monitor from the left
ayna --scale 50         # make the picture half as wide and high
```

Press Ctrl+C to stop. To try it on the same computer, connect a VNC viewer such as [TigerVNC](https://tigervnc.org) in view-only mode:

```sh
vncviewer -ViewOnly 127.0.0.1::5900
```

Without `-ViewOnly`, each key you type in the viewer comes back to the viewer, again and again.

### More than one monitor

ayna shows all monitors side by side, or the one you choose with `--monitor`. While you are connected, hold Ctrl+Alt+Shift and press a digit above the letters:

- `1` to `9` shows only that monitor, counted from the left.
- `0` shows all of them.

Use the left Alt, which is the left Option on a Mac. This needs a viewer that sends scan codes and follows a new screen size, as TigerVNC does.

### From another computer

1. Start `ayna --listen 0.0.0.0`, or give the address of one network card instead of `0.0.0.0`. The first time, ayna shows a password. Write it down: ayna keeps only a slow, salted hash of it. `--new-password` makes another one.
2. Windows asks whether ayna may use the network. Allow it only for the kind of network you are on.
3. Connect with TigerVNC to the address of the computer. It does not know the certificate, which ayna made itself, and asks. Say yes only if it shows the same `pin-sha256` as ayna. Any user name will do.

Do not open the port to the internet: use a VPN there. ayna is young, and nobody else has checked its security yet.

### From a browser

[Apache Guacamole](https://guacamole.apache.org) shows ayna in a browser, so the other side needs no viewer. Tried with Guacamole 1.6.0.

1. Run Guacamole in Docker on the same computer, and start `ayna` without `--listen`.
2. Add a VNC connection to `host.docker.internal`, port `5900`, without a password.

ayna asks for no password there, so Guacamole is the only door: give it a strong password and HTTPS, and do not open the port of `guacd` (4822). Guacamole cannot connect to `ayna --listen`, because it does not support X509Plain.

You can type any letter, but the clipboard of Guacamole carries only Western European ones: `ğ`, `ş`, `ı` and `€` become `?`.

## What to expect

- It shows all monitors as one picture, or only the one you choose, with the mouse pointer. It takes the mouse and the keyboard.
- While somebody is connected, a sign at the top of the main monitor says who. There is no option to hide it, and the session ends if something closes it. It tells you about a viewer, but does not stop one: who controls the computer can also run programs on it.
- On the network, only viewers with TLS and the password come in (VeNCrypt with X509Plain, as in TigerVNC). There is no option to turn that off. Viewers that know only the old VNC password cannot connect.
- **On `127.0.0.1` there is no password.** No other computer can connect there, but every program and user on this computer can, and so can programs in Docker containers on it. Do not run it on a computer you share.
- One viewer at a time. A new one takes the place of the last one. One that is gone without a word, as when its network is lost, is let go after about 20 seconds.
- Somebody on your network without the password cannot come in, but can keep new viewers out by holding all 32 places at the door. A viewer that is in stays in.
- It sends only the parts of the screen that changed, compressed with ZRLE if the viewer knows it. What is scrolled up or down is not sent again: the viewer copies it. A 2560x1440 page of text takes about 80 KB, and 11 KB for each step while it scrolls.
- It takes pictures with Desktop Duplication, where Windows says what changed. On a 5120x1440 desktop that takes about 1.5 ms after a small change, and ayna 0.5 used 5 to 11% of a CPU core with a viewer connected. Later versions do less.
- Where Desktop Duplication does not work, such as with a turned monitor, it copies the whole screen each time, which took 45 to 65 ms on the same desktop. While nothing changes, it does so only about twice a second, so what then changes by itself can show up half a second late. Your mouse and keyboard bring back the full speed at once.
- Windows does not let a normal program show the lock screen or the administrator prompt (UAC), and ignores the viewer's mouse and keyboard while a window of an administrator is in front.
- TigerVNC does not make a large picture fit its window. `--scale` does that on this side, from 10 to 100 percent, and there is less to send. Small letters get harder to read.
- If the screen size changes, the viewer follows. One that cannot is disconnected and has to connect again.
- Text that you copy on one side can be pasted on the other, in any language. Files and pictures are not shared. Viewers that do not know the extended clipboard get only Western European letters. TigerVNC ignores more than 256 KB unless you raise its `MaxCutText`; ayna shares up to 10 MB.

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
