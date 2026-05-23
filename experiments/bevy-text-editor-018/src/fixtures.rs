use std::{fs, path::PathBuf};

use crate::{
    document::Document,
    fountain::{parse_fountain, source_name_from_path},
};

#[derive(Debug, Clone)]
pub struct ScriptLibrary {
    entries: Vec<ScriptEntry>,
}

impl ScriptLibrary {
    pub fn discover(screenplays_dir: PathBuf) -> Self {
        let mut entries = fs::read_dir(screenplays_dir)
            .ok()
            .into_iter()
            .flat_map(|read_dir| read_dir.filter_map(Result::ok))
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "fountain")
            })
            .map(ScriptEntry::File)
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| left.name().cmp(&right.name()));
        entries.push(ScriptEntry::Generated {
            name: "Generated Stress Screenplay".to_string(),
            source: generated_screenplay_source(),
        });
        entries.push(ScriptEntry::Generated {
            name: "Generated Stress Novel".to_string(),
            source: generated_novel_source(),
        });

        Self { entries }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn load(&self, index: usize) -> Option<Document> {
        self.entries.get(index).map(ScriptEntry::load)
    }
}

#[derive(Debug, Clone)]
enum ScriptEntry {
    File(PathBuf),
    Generated { name: String, source: String },
}

impl ScriptEntry {
    fn name(&self) -> String {
        match self {
            Self::File(path) => source_name_from_path(path),
            Self::Generated { name, .. } => name.clone(),
        }
    }

    fn load(&self) -> Document {
        match self {
            Self::File(path) => fs::read_to_string(path)
                .map(|source| parse_fountain(source_name_from_path(path), &source))
                .unwrap_or_else(|_| parse_fountain("Unreadable fixture", FALLBACK_SOURCE)),
            Self::Generated { name, source } => parse_fountain(name, source),
        }
    }
}

pub fn fallback_document() -> Document {
    parse_fountain("Built-in sample", FALLBACK_SOURCE)
}

fn generated_screenplay_source() -> String {
    let mut source = String::from("Title: Generated Stress Screenplay\n\nFADE IN:\n\n");
    for sequence in 1..=180 {
        source.push_str(&format!(
            "INT. TEST LOCATION {sequence} - DAY #{sequence}#\n"
        ));
        source.push_str("The viewport test runs through a dense generated scene with repeated action lines, nested character beats, and enough text to exercise scrolling without using copyrighted fixture text.\n\n");
        source.push_str("MARA\n");
        source.push_str("(measured)\n");
        source.push_str("The renderer should recycle the same visible text entities while the document keeps getting longer.\n\n");
        source.push_str("ELI\n");
        source.push_str("If the entity count rises with the page count, the experiment has failed the important part.\n\n");
        source.push_str("> CUT TO:\n\n");
    }
    source.push_str("THE END.\n");
    source
}

fn generated_novel_source() -> String {
    let mut source = String::from("Title: Generated Stress Novel\n\n");
    for chapter in 1..=24 {
        source.push_str(&format!("> CHAPTER {chapter} <\n\n"));
        for paragraph in 1..=32 {
            source.push_str(&format!(
                "This generated manuscript paragraph {paragraph} in chapter {chapter} is intentionally long enough to force multiple wrapped visual lines in the Bevy text experiment. It repeats controlled prose-like material so the layout cache can be stressed without adding copyrighted novel text to the repository. The paragraph keeps moving through character names, places, and quiet action so scanning, scrolling, and caret placement have realistic line lengths to process.\n\n"
            ));
        }
    }
    source
}

const FALLBACK_SOURCE: &str = r#"Title: Built-in Sample

FADE IN:

INT. TEST ROOM - DAY
The editor experiment starts with a fallback script when local fixtures are absent.

MARA
(testing)
The window works. Now make the text useful.

> CUT TO:
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_script_library_includes_generated_fixtures_without_files() {
        let library = ScriptLibrary::discover(PathBuf::from("/definitely/not/present"));

        assert_eq!(library.len(), 2);
    }

    #[test]
    fn test_generated_novel_produces_large_document() {
        let document = parse_fountain("novel", &generated_novel_source());

        assert!(document.block_count() > 700);
    }
}
