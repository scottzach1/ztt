//! `ztt`: the commands and the background process.
#![forbid(unsafe_code)]

mod appearance;
mod cli;
mod client;
mod daemon;
mod engine;
mod files;
mod font;
mod models;
mod orb;
mod pick;
mod programs;
mod recorder;
mod socket;
mod typist;
mod wake;
mod window;

use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    match cli::run(std::env::args_os().skip(1)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            eprintln!("ztt: {}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}
