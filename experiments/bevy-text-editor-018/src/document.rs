use ropey::Rope;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    TitlePage,
    SceneHeading,
    Action,
    Character,
    Dialogue,
    Parenthetical,
    Transition,
    Centered,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub kind: BlockKind,
    pub text: Rope,
}

impl Block {
    pub fn new(kind: BlockKind, text: impl AsRef<str>) -> Self {
        Self {
            kind,
            text: Rope::from_str(text.as_ref()),
        }
    }

    pub fn plain_text(&self) -> String {
        self.text.to_string()
    }

    pub fn append_wrapped_line(&mut self, line: &str) {
        if self.text.len_chars() == 0 {
            self.text.insert(0, line);
            return;
        }

        let mut current = self.text.to_string();
        if current.ends_with('-') {
            current.push_str(line);
        } else {
            current.push(' ');
            current.push_str(line);
        }
        self.text = Rope::from_str(&current);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextPosition {
    pub block_index: usize,
    pub char_index: usize,
}

#[derive(Debug, Clone)]
pub struct Document {
    pub source_name: String,
    pub blocks: Vec<Block>,
}

impl Document {
    pub fn new(source_name: impl Into<String>, blocks: Vec<Block>) -> Self {
        Self {
            source_name: source_name.into(),
            blocks,
        }
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub fn first_editable_position(&self) -> Option<TextPosition> {
        self.blocks
            .iter()
            .position(|block| block.kind != BlockKind::TitlePage)
            .map(|block_index| TextPosition {
                block_index,
                char_index: 0,
            })
    }

    pub fn block_len_chars(&self, block_index: usize) -> usize {
        self.blocks
            .get(block_index)
            .map(|block| block.text.len_chars())
            .unwrap_or(0)
    }

    pub fn clamp_position(&self, position: TextPosition) -> TextPosition {
        if self.blocks.is_empty() {
            return TextPosition {
                block_index: 0,
                char_index: 0,
            };
        }

        let block_index = position.block_index.min(self.blocks.len() - 1);
        TextPosition {
            block_index,
            char_index: position.char_index.min(self.block_len_chars(block_index)),
        }
    }

    pub fn insert_text(&mut self, position: TextPosition, text: &str) -> TextPosition {
        let position = self.clamp_position(position);
        let Some(block) = self.blocks.get_mut(position.block_index) else {
            return position;
        };

        block.text.insert(position.char_index, text);
        TextPosition {
            block_index: position.block_index,
            char_index: position.char_index + text.chars().count(),
        }
    }

    pub fn delete_backward(&mut self, position: TextPosition) -> TextPosition {
        let position = self.clamp_position(position);
        if self.blocks.is_empty() {
            return position;
        }

        if position.char_index > 0 {
            let block = &mut self.blocks[position.block_index];
            block
                .text
                .remove(position.char_index - 1..position.char_index);
            return TextPosition {
                block_index: position.block_index,
                char_index: position.char_index - 1,
            };
        }

        if position.block_index == 0 {
            return position;
        }

        self.merge_block_into_previous(position.block_index)
    }

    pub fn delete_forward(&mut self, position: TextPosition) -> TextPosition {
        let position = self.clamp_position(position);
        if self.blocks.is_empty() {
            return position;
        }

        let block_len = self.block_len_chars(position.block_index);
        if position.char_index < block_len {
            let block = &mut self.blocks[position.block_index];
            block
                .text
                .remove(position.char_index..position.char_index + 1);
            return position;
        }

        if position.block_index + 1 >= self.blocks.len() {
            return position;
        }

        let next = self.blocks.remove(position.block_index + 1);
        self.blocks[position.block_index]
            .text
            .insert(block_len, &next.plain_text());
        position
    }

    pub fn split_block(&mut self, position: TextPosition) -> TextPosition {
        let position = self.clamp_position(position);
        let Some(block) = self.blocks.get_mut(position.block_index) else {
            return position;
        };

        let new_text = block.text.split_off(position.char_index);
        let new_kind = match block.kind {
            BlockKind::Character => BlockKind::Dialogue,
            kind => kind,
        };
        self.blocks.insert(
            position.block_index + 1,
            Block {
                kind: new_kind,
                text: new_text,
            },
        );

        TextPosition {
            block_index: position.block_index + 1,
            char_index: 0,
        }
    }

    pub fn move_left(&self, position: TextPosition) -> TextPosition {
        let position = self.clamp_position(position);
        if position.char_index > 0 {
            return TextPosition {
                block_index: position.block_index,
                char_index: position.char_index - 1,
            };
        }

        if position.block_index == 0 {
            return position;
        }

        let previous_block = position.block_index - 1;
        TextPosition {
            block_index: previous_block,
            char_index: self.block_len_chars(previous_block),
        }
    }

    pub fn move_right(&self, position: TextPosition) -> TextPosition {
        let position = self.clamp_position(position);
        if position.char_index < self.block_len_chars(position.block_index) {
            return TextPosition {
                block_index: position.block_index,
                char_index: position.char_index + 1,
            };
        }

        if position.block_index + 1 >= self.blocks.len() {
            return position;
        }

        TextPosition {
            block_index: position.block_index + 1,
            char_index: 0,
        }
    }

    fn merge_block_into_previous(&mut self, block_index: usize) -> TextPosition {
        let current = self.blocks.remove(block_index);
        let previous_index = block_index - 1;
        let previous_len = self.blocks[previous_index].text.len_chars();
        self.blocks[previous_index]
            .text
            .insert(previous_len, &current.plain_text());

        TextPosition {
            block_index: previous_index,
            char_index: previous_len,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_append_wrapped_line_collapses_pdf_line_breaks() {
        let mut block = Block::new(BlockKind::Action, "The hallway creaks");

        block.append_wrapped_line("under Gomez's footsteps.");

        assert_eq!(
            block.plain_text(),
            "The hallway creaks under Gomez's footsteps."
        );
    }

    #[test]
    fn test_append_wrapped_line_preserves_hyphenated_breaks() {
        let mut block = Block::new(BlockKind::Dialogue, "twenty-");

        block.append_wrapped_line("five years");

        assert_eq!(block.plain_text(), "twenty-five years");
    }

    #[test]
    fn test_insert_text_advances_position() {
        let mut document = Document::new("fixture", vec![Block::new(BlockKind::Action, "abc")]);

        let position = document.insert_text(
            TextPosition {
                block_index: 0,
                char_index: 1,
            },
            "XYZ",
        );

        assert_eq!(document.blocks[0].plain_text(), "aXYZbc");
        assert_eq!(
            position,
            TextPosition {
                block_index: 0,
                char_index: 4
            }
        );
    }

    #[test]
    fn test_split_character_creates_dialogue_block() {
        let mut document = Document::new("fixture", vec![Block::new(BlockKind::Character, "MARA")]);

        let position = document.split_block(TextPosition {
            block_index: 0,
            char_index: 4,
        });

        assert_eq!(document.blocks[0].plain_text(), "MARA");
        assert_eq!(document.blocks[1].kind, BlockKind::Dialogue);
        assert_eq!(
            position,
            TextPosition {
                block_index: 1,
                char_index: 0
            }
        );
    }

    #[test]
    fn test_backspace_at_block_start_merges_with_previous_block() {
        let mut document = Document::new(
            "fixture",
            vec![
                Block::new(BlockKind::Action, "first"),
                Block::new(BlockKind::Action, "second"),
            ],
        );

        let position = document.delete_backward(TextPosition {
            block_index: 1,
            char_index: 0,
        });

        assert_eq!(document.blocks.len(), 1);
        assert_eq!(document.blocks[0].plain_text(), "firstsecond");
        assert_eq!(
            position,
            TextPosition {
                block_index: 0,
                char_index: 5
            }
        );
    }
}
