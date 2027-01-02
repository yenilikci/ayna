//! A small VNC server for Windows, encrypted on the network

#[cfg(not(windows))]
compile_error!("ayna runs only on Windows");

mod areas;
mod clipboard;
mod guard;
mod keys;
mod moves;
mod password;
mod pixels;
#[cfg(test)]
mod random;
mod rfb;
mod scale;
mod server;
mod session;
mod win;
mod wire;
mod zrle;

use std::convert::Infallible;
use std::net::{IpAddr, Ipv4Addr, TcpListener};
use std::num::NonZeroUsize;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;

use crate::guard::Guard;
use crate::rfb::Error;
use crate::server::Server;
use crate::win::Screen;

/// A small VNC server for Windows, encrypted on the network
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// The port to listen on.
    #[arg(long, default_value_t = 5900)]
    port: u16,
    /// The address to listen on. Any but this computer's own needs encryption and a password.
    #[arg(long, default_value_t = Ipv4Addr::LOCALHOST.into())]
    listen: IpAddr,
    /// Make a new password for viewers on the network.
    #[arg(long, requires = "listen")]
    new_password: bool,
    /// Show only this monitor, counted from the left. Without it, ayna shows all.
    #[arg(long, value_name = "NUMBER")]
    monitor: Option<NonZeroUsize>,
    /// Make the picture smaller, to this percentage.
    #[arg(long, value_name = "PERCENT", default_value_t = 100, value_parser = clap::value_parser!(u16).range(10..=100))]
    scale: u16,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Err(err) = run(&cli);
    eprintln!("error: {err}");
    ExitCode::FAILURE
}

fn run(cli: &Cli) -> Result<Infallible, Error> {
    win::use_real_pixels();
    let (monitor, scale) = (cli.monitor, cli.scale);
    // Better to fail now than when a viewer comes.
    Screen::new(monitor, scale)?;
    let listener = TcpListener::bind((cli.listen, cli.port))?;
    println!(
        "Listening on {}. Press Ctrl+C to stop.",
        listener.local_addr()?
    );
    // Never listen on a network without a guard.
    let guard = if cli.listen.is_loopback() {
        println!("There is no password: any program or user on this computer can connect.");
        None
    } else {
        Some(hire_guard(cli.new_password)?)
    };
    let server = Arc::new(Server::new(guard));
    let stopped = Arc::clone(&server);
    win::before_exit(move || stopped.stop())?;
    server.run(&listener, move |viewer| {
        Screen::new(monitor, scale)?.with_sign(viewer)
    })
}

fn hire_guard(new_password: bool) -> Result<Guard, Error> {
    let data = std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| std::io::Error::other("LOCALAPPDATA is not set"))?;
    let (guard, password) = Guard::load(&Path::new(&data).join("ayna"), "ayna", new_password)?;
    if let Some(password) = password {
        println!("The password is {password}");
        println!("Write it down: ayna does not show it again. Any user name will do.");
    }
    println!("When the viewer asks about the certificate, it must show:");
    println!("pin-sha256=\"{}\"", guard.pin()?);
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn listens_only_on_this_computer_unless_told() {
        assert!(Cli::parse_from(["ayna"]).listen.is_loopback());
        for address in ["0.0.0.0", "::", "192.168.1.5"] {
            let cli = Cli::parse_from(["ayna", "--listen", address]);
            assert!(!cli.listen.is_loopback());
        }
        assert!(Cli::try_parse_from(["ayna", "--new-password"]).is_err());
    }
}
