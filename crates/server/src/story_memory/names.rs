//! Finding bible entries by the names people use for them.
use std::collections::{HashMap, HashSet};

use rusqlite::Connection;

use crate::history_store::HistoryStoreError;

/// Bible fields that hold other names for an entry, separated by commas,
/// semicolons or new lines.
const ALIAS_FIELDS: &str = "'alias', 'aliases', 'also_known_as', 'nickname', 'nicknames'";
/// Shortest single word that may stand for a longer name.
const MIN_SHORT_NAME: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub id: String,
    pub name: String,
    pub schema: String,
    /// The name, with `#2` and so on when several entries share it.
    pub shown: String,
    aliases: Vec<String>,
}

/// Every live bible entry the writer or model can name.
pub(crate) struct Cast {
    entries: Vec<Entry>,
    /// Plain form of a name or alias to the entries that use it.
    exact: HashMap<String, Vec<usize>>,
    /// Single word of a longer name to the entries that use it.
    words: HashMap<String, Vec<usize>>,
}

pub(crate) enum Lookup<'a> {
    Found(&'a Entry),
    /// Several entries fit; the caller lists them.
    Several(Vec<&'a Entry>),
    /// Nothing fits; the closest names, best first.
    Missing(Vec<&'a Entry>),
}

impl Cast {
    pub fn load(conn: &Connection) -> Result<Self, HistoryStoreError> {
        let mut statement = conn.prepare_cached(&format!(
            "SELECT n.id, n.name, n.schema_key,
                (SELECT group_concat(f.text_value, char(10))
                 FROM bible_graph_parts p JOIN bible_graph_fields f ON f.part_id = p.id
                 WHERE p.node_id = n.id AND p.deleted_event_id IS NULL
                   AND f.deleted_event_id IS NULL AND f.field_key IN ({ALIAS_FIELDS}))
             FROM bible_graph_nodes n
             WHERE n.deleted_event_id IS NULL AND n.system_owned = 0
             ORDER BY n.sort_order, n.name, n.id"
        ))?;
        let mut entries = statement
            .query_map([], |row| {
                Ok(Entry {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    shown: row.get(1)?,
                    schema: row.get(2)?,
                    aliases: row
                        .get::<_, Option<String>>(3)?
                        .unwrap_or_default()
                        .split([',', ';', '\n'])
                        .map(str::trim)
                        .filter(|alias| !alias.is_empty())
                        .map(str::to_owned)
                        .collect(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut same_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            add(&mut same_name, plain(&entry.name), index);
        }
        for shared in same_name.values().filter(|shared| shared.len() > 1) {
            for (place, index) in shared.iter().enumerate() {
                entries[*index].shown = format!("{} #{}", entries[*index].name, place + 1);
            }
        }
        let mut exact: HashMap<String, Vec<usize>> = HashMap::new();
        let mut words: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            for name in std::iter::once(&entry.name).chain(&entry.aliases) {
                let plain = plain(name);
                for word in plain.split(' ').filter(|word| *word != plain) {
                    add(&mut words, word.to_owned(), index);
                }
                add(&mut exact, plain, index);
            }
            // Errors list entries as "Mara #2 (character)", so take that back.
            for name in [
                entry.shown.clone(),
                format!("{} {}", entry.shown, entry.schema),
            ] {
                add(&mut exact, plain(&name), index);
            }
        }
        Ok(Self {
            entries,
            exact,
            words,
        })
    }

    pub fn get(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// Entries of one kind, in bible order.
    pub fn of_schema<'a>(&'a self, schema: &'a str) -> impl Iterator<Item = &'a Entry> {
        self.entries
            .iter()
            .filter(move |entry| entry.schema == schema)
    }

    /// Match a name on case, articles, punctuation, aliases and any one word of
    /// a longer name. A near spelling is accepted only when `forgiving`.
    pub fn find(&self, name: &str, forgiving: bool) -> Lookup<'_> {
        let wanted = plain(name);
        for index in [&self.exact, &self.words] {
            if let Some(found) = index.get(&wanted) {
                return match found.as_slice() {
                    [only] => Lookup::Found(&self.entries[*only]),
                    several => Lookup::Several(self.pick(several)),
                };
            }
        }
        // Several words of one name: "Detective Voss" for "Detective Mara Voss".
        let wanted_words: HashSet<&str> = wanted.split(' ').collect();
        if wanted_words.len() > 1 {
            let partial: Vec<usize> = (0..self.entries.len())
                .filter(|index| {
                    self.names(*index).any(|name| {
                        let name = plain(name);
                        let words: HashSet<&str> = name.split(' ').collect();
                        wanted_words.is_subset(&words)
                    })
                })
                .collect();
            match partial.as_slice() {
                [] => {}
                [only] => return Lookup::Found(&self.entries[*only]),
                several => return Lookup::Several(self.pick(several)),
            }
        }
        let mut close: Vec<(usize, usize)> = (0..self.entries.len())
            .filter_map(|index| {
                self.names(index)
                    .flat_map(|name| {
                        let name = plain(name);
                        let words: Vec<String> = name.split(' ').map(str::to_owned).collect();
                        std::iter::once(name).chain(words)
                    })
                    .map(|name| distance(&wanted, &name))
                    .min()
                    .map(|distance| (distance, index))
            })
            .filter(|(distance, _)| *distance <= wanted.chars().count().max(3) / 3)
            .collect();
        close.sort_unstable();
        let nearest: Vec<usize> = close
            .iter()
            .filter(|(distance, _)| *distance == close[0].0)
            .map(|(_, index)| *index)
            .collect();
        if let (true, [only]) = (forgiving, nearest.as_slice()) {
            return Lookup::Found(&self.entries[*only]);
        }
        close.truncate(5);
        Lookup::Missing(self.pick(&close.iter().map(|(_, index)| *index).collect::<Vec<_>>()))
    }

    /// Entries named in a text, in bible order. One word stands for a longer
    /// name only for characters, and only when no other entry shares it.
    pub fn mentioned(&self, text: &str) -> Vec<&Entry> {
        let text = format!(" {} ", plain(text));
        (0..self.entries.len())
            .filter(|index| {
                self.search_names(*index)
                    .iter()
                    .any(|name| text.contains(&format!(" {name} ")))
            })
            .map(|index| &self.entries[index])
            .collect()
    }

    /// The plain names that point to this entry alone, for searching text.
    pub fn search_names_of(&self, id: &str) -> Vec<String> {
        self.entries
            .iter()
            .position(|entry| entry.id == id)
            .map(|index| self.search_names(index))
            .unwrap_or_default()
    }

    fn search_names(&self, index: usize) -> Vec<String> {
        let mut names: Vec<String> = self
            .names(index)
            .map(plain)
            .filter(|name| !name.is_empty())
            .collect();
        if self.entries[index].schema == "character" {
            let short: Vec<String> = names
                .iter()
                .flat_map(|name| name.split(' '))
                .filter(|word| word.chars().count() >= MIN_SHORT_NAME)
                .filter(|word| {
                    !self.exact.contains_key(*word)
                        && self.words.get(*word).is_some_and(|found| found.len() == 1)
                })
                .map(str::to_owned)
                .collect();
            names.extend(short);
        }
        names
    }

    fn names(&self, index: usize) -> impl Iterator<Item = &str> {
        let entry = &self.entries[index];
        std::iter::once(entry.name.as_str()).chain(entry.aliases.iter().map(String::as_str))
    }

    fn pick(&self, indexes: &[usize]) -> Vec<&Entry> {
        indexes.iter().map(|index| &self.entries[*index]).collect()
    }
}

fn add(index: &mut HashMap<String, Vec<usize>>, key: String, entry: usize) {
    let entries = index.entry(key).or_default();
    if !entries.contains(&entry) {
        entries.push(entry);
    }
}

/// Lower case, no leading article, single spaces and no punctuation.
pub(crate) fn plain(text: &str) -> String {
    // "Mara's" and "Mara’s" are Mara.
    let text = text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    let text = text.replace("'s ", " ");
    let text = text.strip_suffix("'s").unwrap_or(&text);
    let mut words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.len() > 1 && matches!(words[0], "the" | "a" | "an") {
        words.remove(0);
    }
    words.join(" ")
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, left) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, right) in b.iter().enumerate() {
            let change = diagonal + usize::from(left != *right);
            diagonal = row[j + 1];
            row[j + 1] = change.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}
