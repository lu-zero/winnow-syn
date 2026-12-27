use std::borrow::Cow;
use std::collections::VecDeque;
use std::ops::{Index, IndexMut, Range};

/// Line width at which breaks are considered.
pub const MARGIN: isize = 89;
/// Standard indentation step.
pub const INDENT: isize = 4;
/// Minimum number of spaces guaranteed on a deeply indented line.
pub const MIN_SPACE: isize = 60;
/// Sentinel size which forces a block to break.
pub const SIZE_INFINITY: isize = 0xffff;

/// Whether all breaks in a block fire together or independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Breaks {
    /// Every break in the block fires when the block does not fit.
    Consistent,
    /// Each break makes its own fit decision.
    Inconsistent,
}

/// A break opportunity in the pretty-printer input.
#[derive(Clone, Debug)]
pub struct BreakToken {
    /// Indentation delta applied when this break fires.
    pub offset: isize,
    /// Spaces emitted when this break stays flat.
    pub blank_space: usize,
    /// Character emitted before a fired break's newline.
    pub pre_break: Option<char>,
    /// Text emitted after a fired break's indentation.
    pub post_break: &'static str,
    /// Character emitted when this break stays flat.
    pub no_break: Option<char>,
    /// Whether an empty enclosing block removes this break.
    pub if_nonempty: bool,
    /// Whether this break is permanently flat.
    pub never_break: bool,
}

impl Default for BreakToken {
    fn default() -> Self {
        Self {
            offset: 0,
            blank_space: 0,
            pre_break: None,
            post_break: "",
            no_break: None,
            if_nonempty: false,
            never_break: false,
        }
    }
}

/// The opening token of a pretty-printing block.
#[derive(Clone, Copy, Debug)]
pub struct BeginToken {
    /// Indentation delta applied when this block breaks.
    pub offset: isize,
    /// Break behavior for the block.
    pub breaks: Breaks,
}

/// One input token for the scan and print phases.
#[derive(Clone, Debug)]
pub enum Token {
    /// Literal output.
    Str(Cow<'static, str>),
    /// A break opportunity.
    Break(BreakToken),
    /// The start of a block.
    Begin(BeginToken),
    /// The end of a block.
    End,
}

/// One token and its resolved size or negative scan snapshot in the ring buffer.
#[derive(Clone, Debug)]
pub struct BufEntry {
    /// The buffered token.
    pub token: Token,
    /// A non-negative resolved size or a negative unresolved snapshot.
    pub size: isize,
}

/// A ring buffer whose indices remain absolute across removal from the front.
#[derive(Debug, Default)]
pub struct RingBuffer {
    data: VecDeque<BufEntry>,
    offset: usize,
}

impl RingBuffer {
    fn clear(&mut self) {
        self.data.clear();
        self.offset = 0;
    }

    fn len(&self) -> usize {
        self.data.len()
    }

    fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    fn start(&self) -> usize {
        self.offset
    }

    /// Appends an entry and returns its absolute index.
    pub fn push(&mut self, entry: BufEntry) -> usize {
        let index = self.offset + self.data.len();
        self.data.push_back(entry);
        index
    }

    /// Removes the first entry, advancing the absolute base index.
    pub fn pop_first(&mut self) -> Option<BufEntry> {
        let entry = self.data.pop_front();
        if entry.is_some() {
            self.offset += 1;
        }
        entry
    }

    /// Removes the last entry without changing the absolute base index.
    pub fn pop_last(&mut self) -> Option<BufEntry> {
        self.data.pop_back()
    }

    /// Returns the first entry.
    pub fn first(&self) -> Option<&BufEntry> {
        self.data.front()
    }

    /// Returns the first entry mutably.
    pub fn first_mut(&mut self) -> Option<&mut BufEntry> {
        self.data.front_mut()
    }

    /// Returns the last entry.
    pub fn last(&self) -> Option<&BufEntry> {
        self.data.back()
    }

    /// Returns the last entry mutably.
    pub fn last_mut(&mut self) -> Option<&mut BufEntry> {
        self.data.back_mut()
    }

    /// Returns the entry before the last entry.
    pub fn second_last(&self) -> Option<&BufEntry> {
        self.data
            .len()
            .checked_sub(2)
            .and_then(|i| self.data.get(i))
    }

    /// Returns the entry before the last entry mutably.
    pub fn second_last_mut(&mut self) -> Option<&mut BufEntry> {
        let index = self.data.len().checked_sub(2)?;
        self.data.get_mut(index)
    }

    /// Returns the range of valid absolute indices.
    pub fn index_range(&self) -> Range<usize> {
        self.offset..self.offset + self.data.len()
    }

    fn get(&self, index: usize) -> Option<&BufEntry> {
        index
            .checked_sub(self.offset)
            .and_then(|i| self.data.get(i))
    }

    fn get_mut(&mut self, index: usize) -> Option<&mut BufEntry> {
        let relative = index.checked_sub(self.offset)?;
        self.data.get_mut(relative)
    }
}

impl Index<usize> for RingBuffer {
    type Output = BufEntry;

    fn index(&self, index: usize) -> &Self::Output {
        &self.data[index - self.offset]
    }
}

impl IndexMut<usize> for RingBuffer {
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        &mut self.data[index - self.offset]
    }
}

#[derive(Clone, Copy, Debug)]
enum PrintFrame {
    Fits,
    Broken(isize, Breaks),
}

/// An Oppen-style width-aware pretty-printer.
///
/// Formatting calls enqueue tokens for the scan phase. Enough resolved tokens
/// are emitted incrementally to bound the ring buffer, and [`eof`](Self::eof)
/// resolves and emits the remainder.
#[derive(Debug)]
pub struct Printer {
    out: String,
    space: isize,
    buf: RingBuffer,
    left_total: isize,
    right_total: isize,
    scan_stack: VecDeque<usize>,
    print_stack: Vec<PrintFrame>,
    indent: isize,
    pending_indentation: usize,
}

impl Default for Printer {
    fn default() -> Self {
        Self::new()
    }
}

impl Printer {
    /// Constructs a printer with no pending input.
    pub fn new() -> Self {
        Self {
            out: String::new(),
            space: MARGIN,
            buf: RingBuffer::default(),
            left_total: 1,
            right_total: 1,
            scan_stack: VecDeque::new(),
            print_stack: Vec::new(),
            indent: 0,
            pending_indentation: 0,
        }
    }

    fn reset_buffer(&mut self) {
        self.left_total = 1;
        self.right_total = 1;
        self.buf.clear();
    }

    /// Opens a block in the scan phase.
    pub fn scan_begin(&mut self, token: BeginToken) {
        if self.scan_stack.is_empty() {
            self.reset_buffer();
        }
        let index = self.buf.push(BufEntry {
            token: Token::Begin(token),
            size: -self.right_total,
        });
        self.scan_stack.push_back(index);
    }

    /// Closes a block in the scan phase.
    pub fn scan_end(&mut self) {
        if self.scan_stack.is_empty() {
            self.print_end();
            return;
        }

        let empty_group = match (self.buf.second_last(), self.buf.last()) {
            (Some(second), Some(last)) => {
                matches!(second.token, Token::Begin(_)) && matches!(last.token, Token::Break(_))
            }
            _ => false,
        };
        if empty_group && self.scan_stack.len() >= 2 {
            let blank_space = match self.buf.last().map(|entry| &entry.token) {
                Some(Token::Break(token)) => token.blank_space,
                _ => 0,
            };
            self.buf.pop_last();
            self.buf.pop_last();
            self.scan_stack.pop_back();
            self.scan_stack.pop_back();
            self.right_total -= blank_space as isize;
            return;
        }

        let conditional_break = match self.buf.last().map(|entry| &entry.token) {
            Some(Token::Break(token)) if token.if_nonempty => Some(token.blank_space),
            _ => None,
        };
        if let Some(blank_space) = conditional_break {
            self.buf.pop_last();
            self.scan_stack.pop_back();
            self.right_total -= blank_space as isize;
        }

        let index = self.buf.push(BufEntry {
            token: Token::End,
            size: -1,
        });
        self.scan_stack.push_back(index);
    }

    /// Enqueues a break opportunity.
    pub fn scan_break(&mut self, token: BreakToken) {
        if self.scan_stack.is_empty() {
            self.reset_buffer();
        } else {
            self.check_stack(0);
        }
        let blank_space = token.blank_space;
        let index = self.buf.push(BufEntry {
            token: Token::Break(token),
            size: -self.right_total,
        });
        self.scan_stack.push_back(index);
        self.right_total += blank_space as isize;
    }

    /// Enqueues literal output, or prints it immediately outside a block.
    pub fn scan_string(&mut self, string: impl Into<Cow<'static, str>>) {
        let string = string.into();
        if self.scan_stack.is_empty() {
            self.print_string(&string);
            return;
        }
        let size = string.len() as isize;
        self.buf.push(BufEntry {
            token: Token::Str(string),
            size,
        });
        self.right_total += size;
        self.check_stream();
    }

    /// Adjusts the indentation delta of the most recent open break.
    pub fn offset(&mut self, delta: isize) {
        for index in self.buf.index_range().rev() {
            match &mut self.buf[index].token {
                Token::Break(token) => {
                    token.offset += delta;
                    break;
                }
                Token::Begin(_) => break,
                Token::Str(_) | Token::End => {}
            }
        }
    }

    /// Closes a block, forcing it to break when its contents exceed `max`.
    pub fn end_with_max_width(&mut self, max: isize) {
        let mut depth = 0usize;
        for &index in self.scan_stack.iter().rev() {
            let Some(entry) = self.buf.get(index) else {
                continue;
            };
            match entry.token {
                Token::End => depth += 1,
                Token::Begin(_) => {
                    if depth == 0 {
                        if entry.size < 0 && entry.size + self.right_total > max {
                            self.buf.push(BufEntry {
                                token: Token::Str(Cow::Borrowed("")),
                                size: SIZE_INFINITY,
                            });
                            self.right_total += SIZE_INFINITY;
                        }
                        break;
                    }
                    depth -= 1;
                }
                Token::Break(_) | Token::Str(_) => {}
            }
        }
        self.scan_end();
    }

    /// Whether the most recent buffered or emitted string ends with `ch`.
    pub fn ends_with(&self, ch: char) -> bool {
        for index in self.buf.index_range().rev() {
            if let Token::Str(string) = &self.buf[index].token {
                return string.ends_with(ch);
            }
        }
        self.out.ends_with(ch)
    }

    fn check_stream(&mut self) {
        while self.right_total - self.left_total > self.space && !self.buf.is_empty() {
            if self.scan_stack.front().copied() == Some(self.buf.start()) {
                self.scan_stack.pop_front();
                if let Some(first) = self.buf.first_mut() {
                    first.size = SIZE_INFINITY;
                }
            }
            let old_len = self.buf.len();
            let old_offset = self.buf.start();
            self.advance_left();
            if self.buf.is_empty() {
                break;
            }
            if old_len == self.buf.len() && old_offset == self.buf.start() {
                break;
            }
        }
    }

    fn check_stack(&mut self, depth: usize) {
        let mut depth = depth;
        while let Some(&index) = self.scan_stack.back() {
            let Some(entry) = self.buf.get(index) else {
                self.scan_stack.pop_back();
                continue;
            };
            match entry.token {
                Token::Begin(_) => {
                    if depth == 0 {
                        break;
                    }
                    self.scan_stack.pop_back();
                    if let Some(entry) = self.buf.get_mut(index) {
                        entry.size += self.right_total;
                    }
                    depth -= 1;
                }
                Token::End => {
                    self.scan_stack.pop_back();
                    if let Some(entry) = self.buf.get_mut(index) {
                        entry.size = 1;
                    }
                    depth += 1;
                }
                Token::Break(_) => {
                    self.scan_stack.pop_back();
                    if let Some(entry) = self.buf.get_mut(index) {
                        entry.size += self.right_total;
                    }
                    if depth == 0 {
                        break;
                    }
                }
                Token::Str(_) => {
                    self.scan_stack.pop_back();
                }
            }
        }
    }

    fn advance_left(&mut self) {
        while self.buf.first().is_some_and(|entry| entry.size >= 0) {
            let Some(entry) = self.buf.pop_first() else {
                break;
            };
            match entry.token {
                Token::Str(string) => {
                    self.left_total += entry.size;
                    self.print_string(&string);
                }
                Token::Break(token) => {
                    self.left_total += token.blank_space as isize;
                    self.print_break(token, entry.size);
                }
                Token::Begin(token) => self.print_begin(token, entry.size),
                Token::End => self.print_end(),
            }
        }
    }

    fn get_top(&self) -> PrintFrame {
        self.print_stack
            .last()
            .copied()
            .unwrap_or(PrintFrame::Broken(0, Breaks::Inconsistent))
    }

    fn print_begin(&mut self, token: BeginToken, size: isize) {
        if size > self.space {
            self.print_stack
                .push(PrintFrame::Broken(self.indent, token.breaks));
            self.indent = (self.indent + token.offset).max(0);
        } else {
            self.print_stack.push(PrintFrame::Fits);
        }
    }

    fn print_end(&mut self) {
        if let Some(PrintFrame::Broken(saved_indent, _)) = self.print_stack.pop() {
            self.indent = saved_indent;
        }
    }

    fn print_break(&mut self, token: BreakToken, size: isize) {
        let fits = if token.never_break {
            true
        } else {
            match self.get_top() {
                PrintFrame::Fits => true,
                PrintFrame::Broken(_, Breaks::Consistent) => false,
                PrintFrame::Broken(_, Breaks::Inconsistent) => size <= self.space,
            }
        };

        if fits {
            self.pending_indentation += token.blank_space;
            self.space -= token.blank_space as isize;
            if let Some(ch) = token.no_break {
                self.out.push(ch);
                self.space -= ch.len_utf8() as isize;
            }
            return;
        }

        if let Some(ch) = token.pre_break {
            self.print_indent();
            self.out.push(ch);
        }
        self.out.push('\n');
        let indent = (self.indent + token.offset).max(0);
        self.pending_indentation = indent as usize;
        self.space = (MARGIN - indent).max(MIN_SPACE);
        if !token.post_break.is_empty() {
            self.print_indent();
            self.out.push_str(token.post_break);
            self.space -= token.post_break.len() as isize;
        }
    }

    fn print_string(&mut self, string: &str) {
        self.print_indent();
        self.out.push_str(string);
        self.space -= string.len() as isize;
    }

    fn print_indent(&mut self) {
        self.out
            .extend(std::iter::repeat(' ').take(self.pending_indentation));
        self.pending_indentation = 0;
    }

    /// Resolves and emits pending input, consuming the printer and returning its output.
    pub fn eof(mut self) -> String {
        if !self.scan_stack.is_empty() {
            self.check_stack(0);
            self.advance_left();
        }
        self.out
    }

    /// Writes literal output.
    pub fn word(&mut self, string: impl Into<Cow<'static, str>>) {
        self.scan_string(string);
    }

    /// Opens an inconsistently breaking block.
    pub fn ibox(&mut self, indent: isize) {
        self.scan_begin(BeginToken {
            offset: indent,
            breaks: Breaks::Inconsistent,
        });
    }

    /// Opens a consistently breaking block.
    pub fn cbox(&mut self, indent: isize) {
        self.scan_begin(BeginToken {
            offset: indent,
            breaks: Breaks::Consistent,
        });
    }

    /// Closes the current block.
    pub fn end(&mut self) {
        self.scan_end();
    }

    /// Enqueues a zero-width break.
    pub fn zerobreak(&mut self) {
        self.scan_break(BreakToken::default());
    }

    /// Enqueues a break which becomes one space when flat.
    pub fn space(&mut self) {
        self.scan_break(BreakToken {
            blank_space: 1,
            ..BreakToken::default()
        });
    }

    /// Writes a space which cannot wrap.
    pub fn nbsp(&mut self) {
        self.word(" ");
    }

    /// Enqueues a break which always fires.
    pub fn hardbreak(&mut self) {
        self.scan_break(BreakToken {
            blank_space: SIZE_INFINITY as usize,
            ..BreakToken::default()
        });
    }

    /// Enqueues a one-space break removed from an empty block.
    pub fn space_if_nonempty(&mut self) {
        self.scan_break(BreakToken {
            blank_space: 1,
            if_nonempty: true,
            ..BreakToken::default()
        });
    }

    /// Enqueues a hard break removed from an empty block.
    pub fn hardbreak_if_nonempty(&mut self) {
        self.scan_break(BreakToken {
            blank_space: SIZE_INFINITY as usize,
            if_nonempty: true,
            ..BreakToken::default()
        });
    }

    /// Writes a separator comma, or a comma which appears only when broken.
    pub fn trailing_comma(&mut self, is_last: bool) {
        if is_last {
            self.scan_break(BreakToken {
                pre_break: Some(','),
                ..BreakToken::default()
            });
        } else {
            self.word(",");
            self.space();
        }
    }

    /// Writes a separator comma, preserving one flat space after a final comma.
    pub fn trailing_comma_or_space(&mut self, is_last: bool) {
        if is_last {
            self.scan_break(BreakToken {
                blank_space: 1,
                pre_break: Some(','),
                ..BreakToken::default()
            });
        } else {
            self.word(",");
            self.space();
        }
    }

    /// Enqueues a break which can never fire.
    pub fn neverbreak(&mut self) {
        self.scan_break(BreakToken {
            never_break: true,
            ..BreakToken::default()
        });
    }
}

/// One element produced by [`Delimited`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DelimitedItem<T> {
    /// The wrapped element.
    pub value: T,
    /// Whether this is the first element.
    pub is_first: bool,
    /// Whether this is the last element.
    pub is_last: bool,
}

/// An iterator adapter which annotates elements with their boundary positions.
pub struct Delimited<I: Iterator> {
    iter: std::iter::Peekable<I>,
    first: bool,
}

impl<I: Iterator> Delimited<I> {
    /// Wraps an iterator.
    pub fn new(iter: I) -> Self {
        Self {
            iter: iter.peekable(),
            first: true,
        }
    }
}

impl<I: Iterator> Iterator for Delimited<I> {
    type Item = DelimitedItem<I::Item>;

    fn next(&mut self) -> Option<Self::Item> {
        let value = self.iter.next()?;
        let is_last = self.iter.peek().is_none();
        let is_first = self.first;
        self.first = false;
        Some(DelimitedItem {
            value,
            is_first,
            is_last,
        })
    }
}

/// Annotates every element of `iter` with `is_first` and `is_last`.
pub fn delimited<I: Iterator>(iter: I) -> Delimited<I> {
    Delimited::new(iter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consistent_block_breaks_and_dedents() {
        let long = "x".repeat(90);
        let mut printer = Printer::new();
        printer.cbox(INDENT);
        printer.word("{");
        printer.zerobreak();
        printer.word(long.clone());
        printer.trailing_comma(true);
        printer.offset(-INDENT);
        printer.end();
        printer.word("}");
        assert_eq!(printer.eof(), format!("{{\n    {long},\n}}"));
    }

    #[test]
    fn empty_blocks_emit_no_break_or_trailing_space() {
        let mut printer = Printer::new();
        printer.cbox(INDENT);
        printer.zerobreak();
        printer.end();
        printer.word("ok");
        assert_eq!(printer.eof(), "ok");

        let mut printer = Printer::new();
        printer.cbox(INDENT);
        printer.word("{");
        printer.hardbreak_if_nonempty();
        printer.offset(-INDENT);
        printer.end();
        printer.word("}");
        assert_eq!(printer.eof(), "{}");
    }

    #[test]
    fn ring_buffer_preserves_absolute_indices() {
        let mut buffer = RingBuffer::default();
        let first = buffer.push(BufEntry {
            token: Token::Str(Cow::Borrowed("a")),
            size: 1,
        });
        let second = buffer.push(BufEntry {
            token: Token::Str(Cow::Borrowed("b")),
            size: 2,
        });
        buffer.push(BufEntry {
            token: Token::Str(Cow::Borrowed("c")),
            size: 3,
        });
        assert_eq!(first, 0);
        assert_eq!(second, 1);
        assert_eq!(buffer.pop_first().map(|entry| entry.size), Some(1));
        assert_eq!(buffer.index_range(), 1..3);

        buffer[second].size = 20;
        buffer.second_last_mut().unwrap().size = 21;
        buffer.last_mut().unwrap().size = 30;
        assert_eq!(buffer.second_last().map(|entry| entry.size), Some(21));
        assert_eq!(buffer.last().map(|entry| entry.size), Some(30));
        assert_eq!(buffer.pop_last().map(|entry| entry.size), Some(30));
        assert_eq!(buffer.index_range(), 1..2);
        assert_eq!(buffer[second].size, 21);
    }

    #[test]
    fn offset_without_a_break_is_a_noop() {
        let mut printer = Printer::new();
        printer.offset(INDENT);
        printer.cbox(0);
        printer.word("x");
        printer.offset(INDENT);
        printer.end();
        assert_eq!(printer.eof(), "x");
    }
}
