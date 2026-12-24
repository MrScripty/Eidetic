pub mod ai;
pub mod contracts;
pub mod error;
pub mod project;
pub mod reference;
pub mod script;
pub mod story;
pub mod timeline;

mod template;

pub use error::{Error, Result};
pub use project::Project;
pub use template::{PAGE_MS, Template, structured_project};
