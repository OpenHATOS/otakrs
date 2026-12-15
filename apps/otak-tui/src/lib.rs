//! `otak-tui` terminal interface backed by [`otak_client::ClientState`].

mod app;

pub use app::{Tab, TuiApp, render};
