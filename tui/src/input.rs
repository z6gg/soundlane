use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextField {
    value: String,
    cursor: usize,
}

impl TextField {
    pub fn new() -> Self {
        Self {
            value: String::new(),
            cursor: 0,
        }
    }

    pub fn with_value(s: impl Into<String>) -> Self {
        let value = s.into();
        let cursor = value.chars().count();
        Self { value, cursor }
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    #[allow(dead_code)]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    pub fn set(&mut self, s: impl Into<String>) {
        self.value = s.into();
        self.cursor = self.value.chars().count();
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }

    pub fn insert_char(&mut self, c: char) {
        let byte_pos = self.byte_index_at_char(self.cursor);
        self.value.insert(byte_pos, c);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars() {
            if c != '\r' && c != '\n' {
                self.insert_char(c);
            }
        }
    }

    pub fn backspace(&mut self) -> bool {
        if self.cursor > 0 {
            self.cursor -= 1;
            let byte_pos = self.byte_index_at_char(self.cursor);
            self.value.remove(byte_pos);
            true
        } else {
            false
        }
    }

    pub fn delete(&mut self) -> bool {
        let total_chars = self.value.chars().count();
        if self.cursor < total_chars {
            let byte_pos = self.byte_index_at_char(self.cursor);
            self.value.remove(byte_pos);
            true
        } else {
            false
        }
    }

    pub fn move_left(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    pub fn move_right(&mut self) {
        let total_chars = self.value.chars().count();
        if self.cursor < total_chars {
            self.cursor += 1;
        }
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.value.chars().count();
    }

    pub fn handle_key(&mut self, key: &KeyEvent) -> bool {
        match key.code {
            KeyCode::Char(c)
                if key.modifiers.is_empty() || key.modifiers == KeyModifiers::SHIFT =>
            {
                self.insert_char(c);
                true
            }
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
            KeyCode::Left => {
                self.move_left();
                true
            }
            KeyCode::Right => {
                self.move_right();
                true
            }
            KeyCode::Home => {
                self.move_home();
                true
            }
            KeyCode::End => {
                self.move_end();
                true
            }
            _ => false,
        }
    }

    fn byte_index_at_char(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or(self.value.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_text_field_typing_and_editing() {
        let mut tf = TextField::new();
        assert_eq!(tf.value(), "");
        assert_eq!(tf.cursor(), 0);

        tf.insert_char('h');
        tf.insert_char('i');
        assert_eq!(tf.value(), "hi");
        assert_eq!(tf.cursor(), 2);

        tf.move_left();
        assert_eq!(tf.cursor(), 1);
        tf.insert_char('e');
        assert_eq!(tf.value(), "hei");
        assert_eq!(tf.cursor(), 2);

        tf.backspace();
        assert_eq!(tf.value(), "hi");
        assert_eq!(tf.cursor(), 1);

        tf.delete();
        assert_eq!(tf.value(), "h");
        assert_eq!(tf.cursor(), 1);

        tf.move_home();
        assert_eq!(tf.cursor(), 0);
        tf.insert_str("say ");
        assert_eq!(tf.value(), "say h");
        assert_eq!(tf.cursor(), 4);

        tf.move_end();
        assert_eq!(tf.cursor(), 5);
        tf.clear();
        assert_eq!(tf.value(), "");
        assert_eq!(tf.cursor(), 0);
    }
}
