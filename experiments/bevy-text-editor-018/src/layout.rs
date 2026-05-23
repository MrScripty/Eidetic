use crate::document::{BlockKind, Document};

#[derive(Debug, Clone)]
pub struct LayoutCache {
    pub lines: Vec<LaidOutLine>,
    pub total_height: f32,
}

impl LayoutCache {
    pub fn visible_range(
        &self,
        scroll_y: f32,
        viewport_height: f32,
        overscan_lines: usize,
    ) -> VisibleLineRange {
        if self.lines.is_empty() {
            return VisibleLineRange { start: 0, end: 0 };
        }

        let overscan_px = DEFAULT_LINE_HEIGHT * overscan_lines as f32;
        let min_y = (scroll_y - overscan_px).max(0.0);
        let max_y = scroll_y + viewport_height + overscan_px;

        let start = self
            .lines
            .iter()
            .position(|line| line.y + line.line_height >= min_y)
            .unwrap_or(self.lines.len());
        let end = self
            .lines
            .iter()
            .position(|line| line.y > max_y)
            .unwrap_or(self.lines.len());

        VisibleLineRange {
            start,
            end: end.max(start),
        }
    }

    pub fn visible_lines(
        &self,
        scroll_y: f32,
        viewport_height: f32,
        overscan_lines: usize,
    ) -> &[LaidOutLine] {
        let range = self.visible_range(scroll_y, viewport_height, overscan_lines);
        &self.lines[range.start..range.end]
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LaidOutLine {
    pub block_index: usize,
    pub kind: BlockKind,
    pub text: String,
    pub char_start: usize,
    pub char_end: usize,
    pub x: f32,
    pub y: f32,
    pub line_height: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibleLineRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy)]
struct BlockLayoutStyle {
    indent_px: f32,
    max_chars: usize,
    blank_after: bool,
    line_height: f32,
}

const DEFAULT_LINE_HEIGHT: f32 = 18.0;

pub fn layout_document(document: &Document) -> LayoutCache {
    let mut lines = Vec::new();
    let mut y = 0.0;

    for (block_index, block) in document.blocks.iter().enumerate() {
        if block.kind == BlockKind::TitlePage {
            continue;
        }

        let style = style_for_kind(block.kind);
        for wrapped in wrap_text(&block.plain_text(), style.max_chars) {
            lines.push(LaidOutLine {
                block_index,
                kind: block.kind,
                text: wrapped.text,
                char_start: wrapped.char_start,
                char_end: wrapped.char_end,
                x: style.indent_px,
                y,
                line_height: style.line_height,
            });
            y += style.line_height;
        }

        if style.blank_after {
            y += style.line_height;
        }
    }

    LayoutCache {
        lines,
        total_height: y,
    }
}

fn style_for_kind(kind: BlockKind) -> BlockLayoutStyle {
    match kind {
        BlockKind::SceneHeading => BlockLayoutStyle {
            indent_px: 0.0,
            max_chars: 72,
            blank_after: false,
            line_height: DEFAULT_LINE_HEIGHT,
        },
        BlockKind::Character => BlockLayoutStyle {
            indent_px: 260.0,
            max_chars: 32,
            blank_after: false,
            line_height: DEFAULT_LINE_HEIGHT,
        },
        BlockKind::Dialogue => BlockLayoutStyle {
            indent_px: 170.0,
            max_chars: 44,
            blank_after: true,
            line_height: DEFAULT_LINE_HEIGHT,
        },
        BlockKind::Parenthetical => BlockLayoutStyle {
            indent_px: 210.0,
            max_chars: 34,
            blank_after: false,
            line_height: DEFAULT_LINE_HEIGHT,
        },
        BlockKind::Transition => BlockLayoutStyle {
            indent_px: 380.0,
            max_chars: 30,
            blank_after: true,
            line_height: DEFAULT_LINE_HEIGHT,
        },
        BlockKind::Centered => BlockLayoutStyle {
            indent_px: 210.0,
            max_chars: 42,
            blank_after: true,
            line_height: DEFAULT_LINE_HEIGHT,
        },
        BlockKind::TitlePage | BlockKind::Action => BlockLayoutStyle {
            indent_px: 0.0,
            max_chars: 70,
            blank_after: true,
            line_height: DEFAULT_LINE_HEIGHT,
        },
    }
}

struct WrappedLine {
    text: String,
    char_start: usize,
    char_end: usize,
}

fn wrap_text(text: &str, max_chars: usize) -> Vec<WrappedLine> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_start = 0usize;
    let mut current_end = 0usize;
    let mut cursor = 0usize;
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");

    for word in normalized.split(' ') {
        let word_start = cursor;
        let word_len = word.chars().count();
        let word_end = word_start + word_len;
        let separator = usize::from(!current.is_empty());
        if !current.is_empty()
            && current.chars().count() + separator + word.chars().count() > max_chars
        {
            lines.push(WrappedLine {
                text: current,
                char_start: current_start,
                char_end: current_end,
            });
            current = String::new();
        }

        if current.is_empty() {
            current_start = word_start;
        } else {
            current.push(' ');
        }
        current.push_str(word);
        current_end = word_end;
        cursor = word_end + 1;
    }

    if !current.is_empty() {
        lines.push(WrappedLine {
            text: current,
            char_start: current_start,
            char_end: current_end,
        });
    }

    if lines.is_empty() {
        lines.push(WrappedLine {
            text: String::new(),
            char_start: 0,
            char_end: 0,
        });
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Block;

    #[test]
    fn test_layout_document_applies_screenplay_indents() {
        let document = Document::new(
            "fixture",
            vec![
                Block::new(BlockKind::SceneHeading, "INT. HOUSE - NIGHT"),
                Block::new(BlockKind::Character, "MARA"),
                Block::new(BlockKind::Dialogue, "This is dialogue."),
            ],
        );

        let layout = layout_document(&document);

        assert_eq!(layout.lines[0].x, 0.0);
        assert_eq!(layout.lines[1].x, 260.0);
        assert_eq!(layout.lines[2].x, 170.0);
    }

    #[test]
    fn test_layout_document_wraps_long_action_text() {
        let document = Document::new(
            "fixture",
            vec![Block::new(BlockKind::Action, "word ".repeat(90).trim_end())],
        );

        let layout = layout_document(&document);

        assert!(layout.lines.len() > 1);
        assert!(layout.lines.iter().all(|line| line.text.len() <= 70));
    }

    #[test]
    fn test_visible_range_includes_overscan() {
        let document = Document::new(
            "fixture",
            (0..20)
                .map(|index| Block::new(BlockKind::Action, format!("Action {index}")))
                .collect(),
        );
        let layout = layout_document(&document);

        let range = layout.visible_range(54.0, 54.0, 1);

        assert!(range.start <= 1);
        assert!(range.end >= 4);
    }

    #[test]
    fn test_layout_line_records_character_ranges() {
        let document = Document::new(
            "fixture",
            vec![Block::new(BlockKind::Action, "alpha beta gamma")],
        );

        let layout = layout_document(&document);

        assert_eq!(layout.lines[0].char_start, 0);
        assert_eq!(layout.lines[0].char_end, 16);
    }
}
