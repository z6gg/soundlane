#[derive(Debug, Clone, Default)]
#[allow(dead_code)]
pub struct TextField {
    pub value: String,
    pub cursor: usize,
}

#[allow(dead_code)]
impl TextField {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn set(&mut self, v: String) {
        self.value = v;
        self.cursor = self.value.len();
    }
    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }
    pub fn value(&self) -> &str {
        &self.value
    }
    pub fn insert_char(&mut self, c: char) {
        self.value.insert(self.cursor, c);
        self.cursor += c.len_utf8();
    }
    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            let prev = self.value[..self.cursor]
                .chars()
                .last()
                .map(|c| c.len_utf8())
                .unwrap_or(0);
            self.cursor -= prev;
            self.value.remove(self.cursor);
        }
    }
    pub fn delete(&mut self) {
        if self.cursor < self.value.len() {
            self.value.remove(self.cursor);
        }
    }
    pub fn left(&mut self) {
        if self.cursor > 0 {
            let prev = self.value[..self.cursor]
                .chars()
                .last()
                .map(|c| c.len_utf8())
                .unwrap_or(0);
            self.cursor -= prev;
        }
    }
    pub fn right(&mut self) {
        if self.cursor < self.value.len() {
            let next = self.value[self.cursor..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(0);
            self.cursor += next;
        }
    }
    pub fn home(&mut self) {
        self.cursor = 0;
    }
    pub fn end(&mut self) {
        self.cursor = self.value.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing() {
        let mut f = TextField::new();
        f.insert_char('a');
        f.insert_char('b');
        assert_eq!(f.value(), "ab");
        f.left();
        f.insert_char('X');
        assert_eq!(f.value(), "aXb");
        f.backspace();
        assert_eq!(f.value(), "ab");
        f.home();
        f.delete();
        assert_eq!(f.value(), "b");
        f.clear();
        assert_eq!(f.value(), "");
    }
}
