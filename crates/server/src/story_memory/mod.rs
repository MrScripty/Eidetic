//! What the story has settled, as each scene begins, for agents and the writer.
mod affected;
mod brief;
mod facts;
pub mod mcp;
mod names;
mod order;
mod read;
mod record;
mod render;
mod scenes;
mod schema;
mod script;
pub mod service;
pub mod tools;

pub use affected::Affected;
pub use facts::{Fact, Named};
pub use order::Scene;
pub use record::FactOutcome;
pub(crate) use schema::create_schema;

#[cfg(test)]
pub(crate) mod tests;
