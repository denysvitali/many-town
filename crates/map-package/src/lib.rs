//! What a package may say (`rules`) and whether it holds (`check`).
//!
//! Packages are hostile input: nothing here executes them, follows a link in
//! them or asks the network.

mod check;
pub mod geo;
pub mod glb;
pub mod render;
pub mod rules;

pub use check::{check, Report, Summary};
pub use render::{render, RenderSummary};
