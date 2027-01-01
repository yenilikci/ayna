//! A small VNC server for Windows that only this computer can reach

mod keys;
mod pixels;
mod rfb;
mod session;
mod win;

use std::process::ExitCode;

use clap::Parser;

/// A small VNC server for Windows that only this computer can reach
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Who to greet.
    #[arg(default_value = "world")]
    name: String,
}

/// Errors this program reports to the user.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("name must not be empty")]
    EmptyName,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match greeting(&cli.name) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn greeting(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(Error::EmptyName);
    }
    Ok(format!("Hello, {name}!"))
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
    fn greets_by_name() {
        assert_eq!(greeting("Rust").unwrap(), "Hello, Rust!");
    }

    #[test]
    fn rejects_an_empty_name() {
        assert!(matches!(greeting("  "), Err(Error::EmptyName)));
    }
}
