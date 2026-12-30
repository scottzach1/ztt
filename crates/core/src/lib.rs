//! Everything about ztt that needs no Wayland, sockets, files, processes or clock.
#![forbid(unsafe_code)]

pub mod catalog;
pub mod config;
pub mod event;
pub mod history;
pub mod keys;
pub mod look;
pub mod message;
pub mod microphone;
pub mod orb;
pub mod session;
pub mod text;
pub mod volume;
