//! What the story has settled, as each scene begins, for agents and the writer.
mod affected;
mod brief;
pub(crate) mod contradictions;
mod facts;
pub(crate) mod impact;
pub mod mcp;
mod names;
mod order;
pub(crate) mod plan;
pub(crate) mod read;
mod record;
mod render;
mod review;
mod scenes;
mod schema;
mod script;
pub mod service;
pub mod tools;

pub use affected::Affected;
pub use facts::{Fact, Named};
pub use order::Scene;
pub(crate) use order::StoryOrder;
pub use record::FactOutcome;
pub(crate) use schema::create_schema;

#[cfg(test)]
pub(crate) use render::statement;

#[cfg(test)]
pub(crate) fn all_facts(conn: &rusqlite::Connection) -> Vec<Fact> {
    facts::list(conn, "f.number > ?1 ORDER BY f.number", 0).unwrap()
}

#[cfg(test)]
pub(crate) mod tests;
