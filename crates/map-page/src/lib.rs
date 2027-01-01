//! The page around the map. fsdviz's explorer owns the canvas, this the input,
//! the buttons and the status line. `crates/site` builds and wraps it.
pub mod gesture;
pub mod pace;
#[cfg(target_arch = "wasm32")]
mod page;
pub mod places;

#[cfg(any(target_arch = "wasm32", test))]
mod orbit;
