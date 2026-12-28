//! Shared Rune prompt for the private, one-use approval pipe.
//! No workspace, editor, MCP transport or publication code runs here.
#![forbid(unsafe_code)]

mod confirm;
pub use confirm::run;
