//! A small VNC server for Windows that only this computer can reach

#[cfg(not(windows))]
compile_error!("ayna runs only on Windows");

mod areas;
mod keys;
#[cfg_attr(not(test), expect(dead_code, reason = "the next change uses it"))]
mod password;
mod pixels;
mod rfb;
mod server;
mod session;
mod win;
mod wire;
mod zrle;

use std::convert::Infallible;
use std::net::{Ipv4Addr, TcpListener};
use std::process::ExitCode;

use clap::Parser;

use crate::rfb::Error;
use crate::server::Server;
use crate::win::Screen;

/// A small VNC server for Windows that only this computer can reach
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// The port to listen on.
    #[arg(long, default_value_t = 5900)]
    port: u16,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let Err(err) = run(cli.port);
    eprintln!("error: {err}");
    ExitCode::FAILURE
}

fn run(port: u16) -> Result<Infallible, Error> {
    win::use_real_pixels();
    // There is no password and no encryption, so never listen on a network.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
    println!(
        "Listening on {}. Press Ctrl+C to stop.",
        listener.local_addr()?
    );
    println!("There is no password: any program or user on this computer can connect.");
    Server::default().run(&listener, Screen::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
