//! Fountain, the plain-text screenplay format (<https://fountain.io/syntax/>).
//! The same rules read AI passages and pasted text, which arrive as plain
//! screenplay text without element types.
use super::{Element, Imported};
use crate::contracts::ScriptBlockKind as Kind;

/// Read a whole Fountain file, including its title page.
pub fn read(text: &str) -> Imported {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut result = Imported::default();
    let (title, body) = title_page(&text, &mut result);
    result.title = title;
    let body = remove_boneyard(body, &mut result);
    parse(&body, &mut result, true);
    result
}

/// Read screenplay text that has no title page or hidden text. Every word is
/// kept as written, so a saved passage can be compared with its source.
pub fn read_passage(text: &str) -> Vec<Element> {
    let mut result = Imported::default();
    parse(&text.replace("\r\n", "\n"), &mut result, false);
    result.elements
}

fn title_page<'a>(text: &'a str, result: &mut Imported) -> (Option<String>, &'a str) {
    let first = text.lines().next().unwrap_or_default();
    let is_title = first.split_once(':').is_some_and(|(key, _)| {
        [
            "title",
            "credit",
            "author",
            "authors",
            "source",
            "draft date",
            "contact",
            "notes",
        ]
        .contains(&key.trim().to_lowercase().as_str())
    });
    if !is_title {
        return (None, text);
    }
    let (page, body) = text.split_once("\n\n").unwrap_or((text, ""));
    let mut title = Vec::new();
    let mut in_title = false;
    for line in page.lines() {
        let indented = line.starts_with([' ', '\t']);
        match line.split_once(':') {
            Some((key, value)) if !indented => {
                in_title = key.trim().eq_ignore_ascii_case("title");
                if in_title {
                    title.push(value.trim());
                } else {
                    result.notice("Only the title was read from the title page.");
                }
            }
            _ if in_title => title.push(line.trim()),
            _ => {}
        }
    }
    let title = plain(&title.join(" "), result).trim().to_owned();
    ((!title.is_empty()).then_some(title), body)
}

fn remove_boneyard(text: &str, result: &mut Imported) -> String {
    let mut kept = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("/*") {
        let Some(length) = rest[start..].find("*/") else {
            break;
        };
        kept.push_str(&rest[..start]);
        rest = &rest[start + length + 2..];
        result.notice("Text hidden with /* */ was left out.");
    }
    kept.push_str(rest);
    kept
}

fn parse(text: &str, result: &mut Imported, markup: bool) {
    let lines: Vec<&str> = text.split('\n').collect();
    let blank = |index: usize| lines.get(index).is_none_or(|line| line.trim().is_empty());
    let mut speaking = false;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();
        let after_blank = index == 0 || blank(index - 1);
        index += 1;
        if trimmed.is_empty() {
            // Two spaces keep a blank line inside a speech.
            if speaking && line.len() >= 2 && !blank(index) {
                append(result, "");
            } else {
                speaking = false;
            }
            continue;
        }
        if markup && trimmed.starts_with("[[") {
            let mut note = trimmed.to_owned();
            while !note.contains("]]") && index < lines.len() {
                note.push('\n');
                note.push_str(lines[index].trim());
                index += 1;
            }
            let note = note.replace("[[", "").replace("]]", "");
            push(result, Kind::Note, note.trim(), false);
            speaking = false;
            continue;
        }
        if speaking {
            let last = result.elements.last().map(|element| element.kind.clone());
            if trimmed.starts_with('(') && trimmed.ends_with(')') {
                push(result, Kind::Parenthetical, trimmed, markup);
            } else if !markup && is_cue(trimmed) && !blank(index) {
                push(result, Kind::Character, trimmed, markup);
            } else if last == Some(Kind::Dialogue) {
                let text = trimmed.trim_start_matches(if markup { "~" } else { "\0" });
                let text = if markup {
                    plain(text, result)
                } else {
                    text.into()
                };
                append(result, &text);
            } else {
                push(result, Kind::Dialogue, trimmed, markup);
            }
            continue;
        }
        if markup {
            if trimmed.len() >= 3 && trimmed.chars().all(|value| value == '=') {
                result.notice("Forced page breaks were left out. Eidetic sets pages itself.");
                continue;
            }
            if let Some(section) = trimmed.strip_prefix('#') {
                push(
                    result,
                    Kind::Note,
                    section.trim_start_matches('#').trim(),
                    true,
                );
                result.notice("Sections and synopses were kept as notes.");
                continue;
            }
            if let Some(synopsis) = trimmed.strip_prefix('=') {
                push(result, Kind::Note, synopsis.trim(), true);
                result.notice("Sections and synopses were kept as notes.");
                continue;
            }
            if let Some(forced) = trimmed.strip_prefix('.')
                && !forced.starts_with('.')
            {
                let heading = without_number(forced, result);
                push(result, Kind::SceneHeading, heading, true);
                continue;
            }
            if let Some(centred) = trimmed.strip_prefix('>') {
                match centred.strip_suffix('<') {
                    Some(centred) => {
                        push(result, Kind::Action, centred.trim(), true);
                        result.notice("Centred text was kept as action.");
                    }
                    None => push(result, Kind::Transition, centred.trim(), true),
                }
                continue;
            }
            if let Some(cue) = trimmed.strip_prefix('@') {
                push_cue(result, cue);
                speaking = true;
                continue;
            }
        }
        let forced_action = markup && trimmed.starts_with('!');
        if forced_action {
            push_action(result, line, after_blank, markup);
        } else if after_blank && is_heading(trimmed) {
            let heading = if markup {
                without_number(trimmed, result)
            } else {
                trimmed
            };
            push(result, Kind::SceneHeading, heading, markup);
        } else if after_blank && is_transition(trimmed) && blank(index) {
            push(result, Kind::Transition, trimmed, markup);
        } else if after_blank && is_cue(trimmed) && !blank(index) {
            push_cue(result, trimmed);
            speaking = true;
        } else {
            push_action(result, line, after_blank, markup);
        }
    }
}

fn push_action(result: &mut Imported, line: &str, after_blank: bool, markup: bool) {
    let line = if markup {
        let line = line.trim_end();
        let line = line.trim_start().strip_prefix('!').unwrap_or(line);
        plain(line.trim_start_matches('~'), result)
    } else {
        line.trim().to_owned()
    };
    let last = result.elements.last();
    if !after_blank && last.is_some_and(|last| last.kind == Kind::Action) {
        append(result, &line);
    } else {
        push(result, Kind::Action, &line, false);
    }
}

fn push(result: &mut Imported, kind: Kind, text: &str, markup: bool) {
    let text = if markup {
        plain(text, result)
    } else {
        text.to_owned()
    };
    if !text.trim().is_empty() {
        result.elements.push(Element::new(kind, text));
    }
}

fn push_cue(result: &mut Imported, cue: &str) {
    let name = cue.trim_end().trim_end_matches('^').trim();
    if name.len() < cue.trim().len() {
        result.notice("Side-by-side dialogue was kept as one speech after the other.");
    }
    push(result, Kind::Character, name, false);
}

fn append(result: &mut Imported, line: &str) {
    if let Some(last) = result.elements.last_mut() {
        last.text.push('\n');
        last.text.push_str(line);
    }
}

pub fn is_heading(line: &str) -> bool {
    let line = line.to_uppercase();
    [
        "INT./EXT", "INT/EXT", "EXT./INT", "EXT/INT", "I/E", "INT", "EXT", "EST",
    ]
    .iter()
    .any(|prefix| {
        line.strip_prefix(prefix)
            .is_some_and(|rest| rest.starts_with(['.', ' ']))
    })
}

fn is_transition(line: &str) -> bool {
    is_upper(line) && line.ends_with("TO:")
}

fn is_cue(line: &str) -> bool {
    let name = line.split('(').next().unwrap_or_default();
    line.chars().count() <= 50
        && is_upper(name)
        && !line.ends_with([':', '.', '!', '?', ','])
        && !is_heading(line)
}

fn is_upper(text: &str) -> bool {
    text.chars().any(char::is_alphabetic) && !text.chars().any(char::is_lowercase)
}

fn without_number<'a>(heading: &'a str, result: &mut Imported) -> &'a str {
    let heading = heading.trim();
    if let Some(start) = heading.strip_suffix('#').and_then(|text| text.rfind('#')) {
        result.notice("Scene numbers were left out.");
        return heading[..start].trim_end();
    }
    heading
}

/// Remove emphasis markers and escapes. Eidetic stores plain text.
fn plain(text: &str, result: &mut Imported) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut drop = vec![false; chars.len()];
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '\\' if chars
                .get(index + 1)
                .is_some_and(|next| "*_\\".contains(*next)) =>
            {
                drop[index] = true;
                index += 2;
                continue;
            }
            mark @ ('*' | '_') => {
                let run = chars[index..]
                    .iter()
                    .take_while(|value| **value == mark)
                    .count();
                let opens = chars
                    .get(index + run)
                    .is_some_and(|next| !next.is_whitespace());
                let close = (index + run + 1..chars.len()).find(|at| {
                    chars[*at] == mark
                        && !chars[at - 1].is_whitespace()
                        && chars[at - 1] != '\\'
                        && chars[*at..]
                            .iter()
                            .take_while(|value| **value == mark)
                            .count()
                            >= run
                });
                if opens && !drop[index] {
                    if let Some(close) = close {
                        drop[index..index + run].fill(true);
                        drop[close..close + run].fill(true);
                        result.notice("Bold, italic and underline were removed.");
                    }
                }
                index += run;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    chars
        .iter()
        .zip(drop)
        .filter_map(|(value, drop)| (!drop).then_some(*value))
        .collect()
}

/// Write a script as Fountain. Reading the result back gives the same elements.
pub fn write(title: &str, elements: &[Element]) -> String {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = format!("Title: {}\n", escape(&title));
    let mut previous: Option<&Kind> = None;
    for element in elements {
        let text = element.text.trim();
        if text.is_empty() {
            continue;
        }
        let in_speech = matches!(
            previous,
            Some(Kind::Character | Kind::Parenthetical | Kind::Dialogue)
        );
        let speech = matches!(element.kind, Kind::Parenthetical | Kind::Dialogue);
        if !(speech && in_speech) {
            out.push('\n');
        }
        let line = match element.kind {
            Kind::SceneHeading => {
                let text = one_line(text).to_uppercase();
                if is_heading(&text) {
                    text
                } else {
                    format!(".{text}")
                }
            }
            Kind::Character => {
                let text = one_line(text);
                if is_cue(&text) {
                    text
                } else {
                    format!("@{text}")
                }
            }
            Kind::Parenthetical if in_speech => one_line(text),
            Kind::Dialogue if in_speech => text
                .lines()
                .map(|line| {
                    if line.trim().is_empty() {
                        "  ".to_owned()
                    } else {
                        escape(line.trim())
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Kind::Transition => {
                let text = one_line(text).to_uppercase();
                if is_transition(&text) {
                    text
                } else {
                    format!("> {text}")
                }
            }
            Kind::Note => format!("[[{}]]", text.replace("]]", "] ]")),
            Kind::Action | Kind::Shot | Kind::Dialogue | Kind::Parenthetical => action(text),
        };
        out.push_str(&line);
        out.push('\n');
        previous = Some(&element.kind);
    }
    out
}

fn one_line(text: &str) -> String {
    escape(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Action that could be mistaken for another element is marked as action.
fn action(text: &str) -> String {
    text.split('\n')
        .map(|line| {
            let first = line.trim_start().chars().next();
            let ambiguous = first.is_some_and(|first| ".@>#=~![".contains(first))
                || is_heading(line)
                || is_transition(line)
                || is_cue(line);
            if ambiguous {
                format!("!{}", escape(line))
            } else {
                escape(line)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('*', "\\*")
        .replace('_', "\\_")
}

#[cfg(test)]
#[path = "fountain_tests.rs"]
mod tests;
