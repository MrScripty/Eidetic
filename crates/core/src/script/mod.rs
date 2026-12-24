use serde::{Deserialize, Serialize};

use crate::contracts::ScriptBlockKind;

pub mod fdx;
pub mod fountain;
pub mod layout;
pub mod merge;

/// One screenplay element: the unit a writer types, prints and exchanges.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Element {
    pub kind: ScriptBlockKind,
    pub text: String,
}

impl Element {
    pub(crate) fn new(kind: ScriptBlockKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            text: text.into(),
        }
    }
}

/// A script read from another application.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Imported {
    pub title: Option<String>,
    pub elements: Vec<Element>,
    /// What the file contained that Eidetic cannot represent, for the writer.
    pub notices: Vec<String>,
}

impl Imported {
    pub(crate) fn notice(&mut self, message: &str) {
        if !self.notices.iter().any(|notice| notice == message) {
            self.notices.push(message.into());
        }
    }
}
