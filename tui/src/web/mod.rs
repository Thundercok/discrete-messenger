//! The web bridge (`--web`).

pub mod auth;
pub mod server;
pub mod state;
pub mod wire;

pub use server::run;
