//! A small VNC server for Windows that only this computer can reach

#[cfg(not(windows))]
compile_error!("ayna runs only on Windows");

mod areas;
mod keys;
mod pixels;
mod rfb;
mod session;
mod win;
mod wire;
mod zrle;

use std::convert::Infallible;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::process::ExitCode;

use clap::Parser;

use crate::rfb::Error;
use crate::session::Desktop as _;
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
    // One viewer at a time: the next one waits until this one leaves.
    loop {
        let (stream, viewer) = listener.accept()?;
        println!("{viewer} connected");
        // An error ends this session, not the server.
        match show_screen(stream) {
            Ok(()) => println!("{viewer} left"),
            Err(err) => println!("{viewer} was disconnected: {err}"),
        }
    }
}

fn show_screen(stream: TcpStream) -> Result<(), Error> {
    let wire = session::admit(stream)?;
    let mut screen = Screen::new()?;
    session::serve(wire, screen.size(), &mut screen)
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
