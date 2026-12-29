//! The `workspace` skill without the agent runtime: which paths a request may carry (`paths`) and
//! how the answers of the client are shown to the model (`format`).
//!
//! The files are on the user's machine: the CLI checks every request (working directory boundary,
//! secrets, limits, script guard) and logs every change.

pub mod format;
pub mod paths;
