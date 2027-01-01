//! Compares note versions line by line and word by word and applies selected hunks.

mod apply;
mod hunks;
mod lines;
mod model;
mod myers;
mod rows;
#[cfg(test)]
mod tests;
mod words;

pub use apply::Conflict;
pub use hunks::{Diff, FRONTMATTER_HEADING, compare};
pub use model::{Hunk, Mode, Row, RowKind, Seg};
pub use rows::ALL_CONTEXT;
pub use words::words;
