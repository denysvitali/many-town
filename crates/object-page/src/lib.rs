//! The page of the map's objects. `crates/site` writes the list as plain
//! HTML, so that it can be read without this. `page` searches it and opens an
//! object, which `link` finds, `draw` shows its model, and `orbit` is the way
//! around it.
pub mod link;
pub mod orbit;

#[cfg(target_arch = "wasm32")]
mod draw;
#[cfg(target_arch = "wasm32")]
mod page;
