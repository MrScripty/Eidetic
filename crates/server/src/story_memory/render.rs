//! Short plain lines for people and models. No database id may appear here.
use eidetic_core::contracts::{StoryFactKind, StoryFactSource, StoryFactStance};

use super::facts::Fact;

/// `F31 Mara holds brass key (since S4, writer)`
pub(crate) fn fact_line(fact: &Fact) -> String {
    let since = match (fact.kind, fact.from_scene) {
        (_, None) => "from the start".to_owned(),
        (StoryFactKind::Event, Some(scene)) => format!("in S{scene}"),
        (_, Some(scene)) => format!("since S{scene}"),
    };
    let until = fact
        .until_scene
        .map(|scene| format!(", until S{scene}"))
        .unwrap_or_default();
    // Where it is said matters only when that is not where it starts.
    let stated = fact
        .stated_scene
        .filter(|scene| Some(*scene) != fact.from_scene)
        .map(|scene| format!(", said in S{scene}"))
        .unwrap_or_default();
    format!(
        "F{} {} ({since}{until}{stated}, {})",
        fact.number,
        statement(fact),
        source_word(fact.source)
    )
}

pub(crate) fn source_word(source: StoryFactSource) -> &'static str {
    match source {
        StoryFactSource::Writer => "writer",
        StoryFactSource::Ai => "AI",
        StoryFactSource::Imported => "imported",
    }
}

/// The fact as a clause, without its handle or timing.
pub(crate) fn statement(fact: &Fact) -> String {
    let who = &fact.subject.name;
    let object = fact.object.as_ref().map(|object| object.name.as_str());
    let words = fact.value.as_deref();
    // Kinds whose value may be a bible entry show its current name.
    let value = object.or(words).unwrap_or_default();
    let text = words.or(object).unwrap_or_default();
    let not = |plain: &'static str, negated: &'static str| {
        if fact.negated { negated } else { plain }
    };
    let clause = match fact.kind {
        StoryFactKind::Location => format!("{who} {} at {value}", not("is", "is not")),
        StoryFactKind::Holds => format!("{who} {} {value}", not("holds", "does not hold")),
        StoryFactKind::Life => format!("{who} {} {text}", not("is", "is not")),
        StoryFactKind::Knows => format!("{who} {}: {text}", not("knows", "does not know")),
        StoryFactKind::Goal => format!("{who} {}: {text}", not("wants", "no longer wants")),
        StoryFactKind::Relationship => format!(
            "{who} to {}: {}{text}",
            object.unwrap_or("someone"),
            not("", "not ")
        ),
        StoryFactKind::Event => format!("{who}: {}{text}", not("", "did not happen: ")),
        StoryFactKind::Health
        | StoryFactKind::Restraint
        | StoryFactKind::Condition
        | StoryFactKind::Appearance
        | StoryFactKind::Trait => {
            format!("{who}, {}: {}{text}", fact.kind.as_str(), not("", "not "))
        }
    };
    match (&fact.holder, fact.stance) {
        (Some(holder), Some(stance)) => {
            let verb = match stance {
                StoryFactStance::Believes => "believes",
                StoryFactStance::Claims => "claims",
                StoryFactStance::Intends => "intends",
            };
            format!("{} {verb}: {clause}", holder.name)
        }
        _ => clause,
    }
}

/// Cut long text at a word, marking that it was cut.
pub(crate) fn clip(text: &str, max_chars: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max_chars {
        return text;
    }
    let cut: String = text.chars().take(max_chars).collect();
    let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
    format!("{cut} ...")
}

/// A rough size for budgets. A real tokenizer may differ by a third or more.
pub(crate) fn estimated_tokens(text: &str) -> usize {
    text.chars().count().div_ceil(4)
}
