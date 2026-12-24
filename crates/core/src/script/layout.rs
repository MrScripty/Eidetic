//! The printed page. Every page break, page count, continuation and column in
//! Eidetic comes from here, so the editor and the PDF cannot disagree.
//!
//! Courier 12 point is 10 characters and 6 lines to the inch, so US Letter is a
//! grid of 85 by 66. Rows and columns below are positions on that grid.
use serde::Serialize;

use super::Element;
use crate::contracts::ScriptBlockKind as Kind;

/// First row of the script, one inch down.
const TOP: usize = 6;
/// Script rows on a page, leaving one inch at the top and bottom.
pub const ROWS: usize = 54;
const PAGE_NUMBER_ROW: usize = 3;
const PAGE_NUMBER_END: usize = 75;
const CUE_COLUMN: usize = 37;
/// Never leave a single line of a paragraph alone on a page.
const KEEP: usize = 2;

/// Left edge, width and blank rows above an element.
fn style(kind: &Kind) -> (usize, usize, usize) {
    match kind {
        Kind::SceneHeading => (15, 60, 2),
        Kind::Action | Kind::Shot | Kind::Note => (15, 60, 1),
        Kind::Character => (CUE_COLUMN, 38, 1),
        Kind::Parenthetical => (31, 25, 0),
        Kind::Dialogue => (25, 35, 0),
        Kind::Transition => (15, 60, 1),
    }
}

fn is_upper(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::SceneHeading | Kind::Character | Kind::Transition | Kind::Shot
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageLine {
    pub row: usize,
    pub column: usize,
    pub text: String,
    pub bold: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub lines: Vec<PageLine>,
}

/// Where a page starts, in terms the editor can draw.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PageBreak {
    /// Number of the page that starts here.
    pub page: usize,
    /// Index of the first element on the page.
    pub element: usize,
    /// Offset into that element, in UTF-16 units as JavaScript counts text.
    pub offset: usize,
    /// Speaker of a speech that continues over the break.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

/// Length of one scene in eighths of a page, as schedules count it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SceneLength {
    /// Index of the scene's heading, or 0 for text before the first heading.
    pub element: usize,
    pub page: usize,
    pub eighths: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Layout {
    #[serde(skip)]
    pub pages: Vec<Page>,
    pub page_count: usize,
    pub breaks: Vec<PageBreak>,
    /// Character cues that resume the same speaker after action.
    pub continued: Vec<usize>,
    pub scenes: Vec<SceneLength>,
}

struct Line {
    element: usize,
    offset: usize,
    text: String,
}

/// Lay out a script. Notes and blank elements never print.
pub fn layout(elements: &[Element]) -> Layout {
    let mut flow = Flow {
        elements,
        pages: vec![Page::default()],
        row: 0,
        breaks: Vec::new(),
        starts: vec![None; elements.len()],
    };
    let continued = continued_cues(elements);
    let printed: Vec<usize> = (0..elements.len())
        .filter(|index| {
            elements[*index].kind != Kind::Note && !elements[*index].text.trim().is_empty()
        })
        .collect();
    let mut position = 0;
    while position < printed.len() {
        let index = printed[position];
        match elements[index].kind {
            Kind::Character => {
                let body: Vec<usize> = printed[position + 1..]
                    .iter()
                    .copied()
                    .take_while(|next| {
                        matches!(elements[*next].kind, Kind::Parenthetical | Kind::Dialogue)
                    })
                    .collect();
                flow.speech(index, &body, continued.contains(&index));
                position += 1 + body.len();
            }
            Kind::SceneHeading | Kind::Shot => {
                let lines = wrap(elements, index);
                let following = printed.get(position + 1).map_or(0, |next| {
                    let (_, _, above) = style(&elements[*next].kind);
                    let length = match elements[*next].kind {
                        Kind::Character => 1 + KEEP,
                        _ => wrap(elements, *next).len().min(KEEP),
                    };
                    above + length
                });
                let (_, _, above) = style(&elements[index].kind);
                flow.keep(flow.above(above) + lines.len() + following);
                flow.place(&lines, above);
                position += 1;
            }
            _ => {
                flow.paragraph(index);
                position += 1;
            }
        }
    }
    let scenes = flow.scene_lengths();
    Layout {
        page_count: if printed.is_empty() {
            0
        } else {
            flow.pages.len()
        },
        pages: number(flow.pages),
        breaks: flow.breaks,
        continued,
        scenes,
    }
}

struct Flow<'a> {
    elements: &'a [Element],
    pages: Vec<Page>,
    /// Next free script row on the current page.
    row: usize,
    breaks: Vec<PageBreak>,
    /// Page and row where each printed element starts.
    starts: Vec<Option<(usize, usize)>>,
}

impl Flow<'_> {
    /// Space above an element, which is dropped at the top of a page.
    fn above(&self, rows: usize) -> usize {
        if self.row == 0 { 0 } else { rows }
    }

    fn keep(&mut self, rows: usize) {
        if self.row > 0 && self.row + rows > ROWS {
            self.new_page();
        }
    }

    fn new_page(&mut self) {
        self.pages.push(Page::default());
        self.row = 0;
    }

    fn page_break(&mut self, line: &Line, speaker: Option<String>) {
        self.breaks.push(PageBreak {
            page: self.pages.len(),
            element: line.element,
            offset: line.offset,
            speaker,
        });
    }

    fn write(&mut self, column: usize, text: String, bold: bool) {
        let row = TOP + self.row;
        if let Some(page) = self.pages.last_mut() {
            page.lines.push(PageLine {
                row,
                column,
                text,
                bold,
            });
        }
        self.row += 1;
    }

    fn place(&mut self, lines: &[Line], above: usize) {
        self.row += self.above(above);
        for line in lines {
            let kind = &self.elements[line.element].kind;
            let (mut column, width, _) = style(kind);
            let text = if is_upper(kind) {
                line.text.to_uppercase()
            } else {
                line.text.clone()
            };
            if self.row == 0 && self.pages.len() > 1 {
                let started = self.breaks.last().map(|page| page.page);
                if started != Some(self.pages.len()) {
                    self.page_break(line, None);
                }
            }
            if self.starts[line.element].is_none() {
                self.starts[line.element] = Some((self.pages.len(), self.row));
            }
            if *kind == Kind::Transition {
                column += width.saturating_sub(text.chars().count());
            }
            self.write(column, text, *kind == Kind::SceneHeading);
        }
    }

    fn paragraph(&mut self, index: usize) {
        let mut lines = wrap(self.elements, index);
        let (_, _, above) = style(&self.elements[index].kind);
        loop {
            let room = ROWS.saturating_sub(self.row + self.above(above));
            if lines.len() <= room {
                self.place(&lines, above);
                return;
            }
            let split = room.min(lines.len().saturating_sub(KEEP));
            if split >= KEEP {
                let rest = lines.split_off(split);
                self.place(&lines, above);
                lines = rest;
            }
            self.new_page();
        }
    }

    /// A cue is never separated from its words. A speech that does not fit
    /// breaks with (MORE), and its speaker is named again on the next page.
    fn speech(&mut self, cue: usize, body: &[usize], continued: bool) {
        let name = self.elements[cue].text.trim().to_uppercase();
        let shown = if continued {
            continued_name(&name)
        } else {
            name.clone()
        };
        let mut lines: Vec<Line> = body
            .iter()
            .flat_map(|index| wrap(self.elements, *index))
            .collect();
        let mut first = true;
        loop {
            let above = self.above(1);
            let room = ROWS.saturating_sub(self.row + above);
            let fits = lines.len() < room;
            let split = if fits {
                Some(lines.len())
            } else {
                self.speech_split(&lines, room)
            };
            let Some(split) = split else {
                self.new_page();
                continue;
            };
            self.row += above;
            if first {
                if self.row == 0 && self.pages.len() > 1 {
                    self.page_break(
                        &Line {
                            element: cue,
                            offset: 0,
                            text: String::new(),
                        },
                        None,
                    );
                }
                self.starts[cue] = Some((self.pages.len(), self.row));
                self.write(CUE_COLUMN, shown.clone(), false);
            } else {
                if let Some(line) = lines.first() {
                    let (element, offset) = (line.element, line.offset);
                    self.breaks.push(PageBreak {
                        page: self.pages.len(),
                        element,
                        offset,
                        speaker: Some(continued_name(&name)),
                    });
                }
                self.write(CUE_COLUMN, continued_name(&name), false);
            }
            let rest = lines.split_off(split);
            self.place(&lines, 0);
            if rest.is_empty() {
                return;
            }
            self.write(CUE_COLUMN, "(MORE)".into(), false);
            self.new_page();
            lines = rest;
            first = false;
        }
    }

    /// Most speech lines that may stay above a break, with room for the cue and
    /// (MORE). A direction in parentheses stays with the words it describes.
    fn speech_split(&self, lines: &[Line], room: usize) -> Option<usize> {
        let most = room.saturating_sub(2).min(lines.len().saturating_sub(KEEP));
        let on_empty_page = self.row == 0;
        (KEEP..=most)
            .rev()
            .find(|split| self.elements[lines[split - 1].element].kind == Kind::Dialogue)
            // One speech longer than a page has to break somewhere.
            .or_else(|| on_empty_page.then(|| most.max(1)))
    }

    fn scene_lengths(&self) -> Vec<SceneLength> {
        let place = |(page, row): (usize, usize)| (page - 1) * ROWS + row;
        let end = place((self.pages.len(), self.row));
        let mut starts: Vec<(usize, (usize, usize))> = Vec::new();
        for (index, start) in self.starts.iter().enumerate() {
            let Some(start) = start else { continue };
            if starts.is_empty() || self.elements[index].kind == Kind::SceneHeading {
                starts.push((index, *start));
            }
        }
        (0..starts.len())
            .map(|scene| {
                let (element, start) = starts[scene];
                let stop = starts.get(scene + 1).map_or(end, |next| place(next.1));
                let rows = stop.saturating_sub(place(start));
                SceneLength {
                    element,
                    page: start.0,
                    eighths: (rows * 8).div_ceil(ROWS).max(1),
                }
            })
            .collect()
    }
}

fn number(mut pages: Vec<Page>) -> Vec<Page> {
    // By convention the first page of a script is not numbered.
    for (index, page) in pages.iter_mut().enumerate().skip(1) {
        let text = format!("{}.", index + 1);
        page.lines.insert(
            0,
            PageLine {
                row: PAGE_NUMBER_ROW,
                column: PAGE_NUMBER_END - text.len(),
                text,
                bold: false,
            },
        );
    }
    pages
}

/// The speaker without extensions such as (V.O.).
pub fn speaker(cue: &str) -> String {
    cue.split('(')
        .next()
        .unwrap_or_default()
        .trim()
        .to_uppercase()
}

fn continued_name(name: &str) -> String {
    if name.to_uppercase().contains("CONT'D") || name.to_uppercase().contains("CONT’D") {
        name.to_owned()
    } else {
        format!("{name} (CONT'D)")
    }
}

/// The same person speaking again after action, within one scene.
fn continued_cues(elements: &[Element]) -> Vec<usize> {
    let mut last = String::new();
    let mut continued = Vec::new();
    for (index, element) in elements.iter().enumerate() {
        match element.kind {
            Kind::SceneHeading | Kind::Transition => last.clear(),
            Kind::Character if !element.text.trim().is_empty() => {
                let name = speaker(&element.text);
                let marked = element.text.to_uppercase().replace('’', "'");
                if name == last && !name.is_empty() && !marked.contains("CONT'D") {
                    continued.push(index);
                }
                last = name;
            }
            _ => {}
        }
    }
    continued
}

/// Break text into lines at spaces, as a browser does in a fixed-width column.
fn wrap(elements: &[Element], element: usize) -> Vec<Line> {
    let (_, width, _) = style(&elements[element].kind);
    let mut lines = Vec::new();
    let mut offset = 0;
    for paragraph in elements[element].text.split('\n') {
        let chars: Vec<char> = paragraph.chars().collect();
        let units = |range: std::ops::Range<usize>| -> usize {
            chars[range].iter().map(|value| value.len_utf16()).sum()
        };
        let mut start = 0;
        loop {
            let rest = chars.len() - start;
            let mut end = start + rest.min(width);
            if rest > width && chars[end] != ' ' {
                // Move a word that would be cut to the next line. A word longer
                // than the column is cut, because it fits nowhere.
                if let Some(space) = (start + 1..end)
                    .rev()
                    .find(|at| chars[*at] == ' ' || (chars[*at] == '-' && *at + 1 < end))
                {
                    end = space + 1;
                }
            }
            let mut next = end;
            while next < chars.len() && chars[next] == ' ' {
                next += 1;
            }
            lines.push(Line {
                element,
                offset: offset + units(0..start),
                text: chars[start..end]
                    .iter()
                    .collect::<String>()
                    .trim_end()
                    .to_owned(),
            });
            if next >= chars.len() {
                break;
            }
            start = next;
        }
        offset += units(0..chars.len()) + 1;
    }
    while lines.last().is_some_and(|line| line.text.is_empty()) {
        lines.pop();
    }
    lines
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
