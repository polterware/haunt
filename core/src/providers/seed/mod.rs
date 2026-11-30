//! Seeding an empty database with the Haunt project and an empty one.
//!
//! Seeds an empty database with the Haunt project itself and one empty
//! project, so Haunt is managed with its own build.

mod defaults;
mod knowledge;
mod structure;

pub use defaults::{
    EMPTY_PROJECT_ID, Error, PROJECT_ID, PROJECT_NAME, Result, defaults, detect_root, polterware,
};
