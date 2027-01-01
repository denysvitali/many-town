//! The site writes numbered HTML pages with the same cards and links the
//! browser uses for search results. Only the viewer needs model details.
pub mod catalogue;
pub mod link;
pub mod orbit;

#[cfg(target_arch = "wasm32")]
mod draw;
#[cfg(target_arch = "wasm32")]
mod page;
