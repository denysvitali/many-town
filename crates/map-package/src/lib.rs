//! What a package may say (`rules`), whether it holds (`check`), and how
//! many packages blend into one map (`towns`, `blend`, `compile`), whose
//! objects the site lists (`catalogue`).
//!
//! Packages are hostile input: nothing here executes them, follows a link in
//! them or asks the network.

pub mod blend;
pub mod catalogue;
mod check;
pub mod compile;
pub mod geo;
pub mod glb;
pub mod pbf;
pub mod regions;
pub mod render;
pub mod rules;
pub mod site;
pub mod towns;

pub use check::{check, Report, Summary};
pub use render::{render, RenderSummary};
