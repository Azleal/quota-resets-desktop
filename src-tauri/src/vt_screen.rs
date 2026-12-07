/// 轻量级 VT100/CSI 虚拟终端屏幕缓冲器：用于在后台 PTY 探针中按行列原位重放
/// TUI（Ink/React）的增量光标移动与局部擦除序列，避免线性剥离 ANSI 时产生碎片行误解析。
pub struct VtScreen {
    rows: usize,
    cols: usize,
    grid: Vec<Vec<char>>,
    row: usize,
    col: usize,
    saved_row: usize,
    saved_col: usize,
    pending_wrap: bool,
    state: ParseState,
    csi_buf: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParseState {
    Normal,
    Esc,
    Csi,
    Osc,
    OscEsc,
    StringSeq,
    StringEsc,
    Charset,
}

impl VtScreen {
    pub fn new(rows: u16, cols: u16) -> Self {
        let r = (rows as usize).max(10);
        let c = (cols as usize).max(20);
        Self {
            rows: r,
            cols: c,
            grid: vec![vec![' '; c]; r],
            row: 0,
            col: 0,
            saved_row: 0,
            saved_col: 0,
            pending_wrap: false,
            state: ParseState::Normal,
            csi_buf: Vec::with_capacity(32),
        }
    }

    pub fn feed_str(&mut self, text: &str) {
        for ch in text.chars() {
            self.feed_char(ch);
        }
    }

    pub fn render_text(&self) -> String {
        let mut lines: Vec<String> = self
            .grid
            .iter()
            .map(|r| r.iter().collect::<String>().trim_end().to_string())
            .collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }

    fn clear_all(&mut self) {
        for r in &mut self.grid {
            r.fill(' ');
        }
    }

    fn scroll_up(&mut self, count: usize) {
        let n = count.min(self.rows);
        if n == 0 {
            return;
        }
        self.grid.drain(..n);
        for _ in 0..n {
            self.grid.push(vec![' '; self.cols]);
        }
    }

    fn line_feed(&mut self) {
        self.pending_wrap = false;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            self.scroll_up(1);
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.col = 0;
            self.line_feed();
        }
        if self.row < self.rows && self.col < self.cols {
            self.grid[self.row][self.col] = ch;
        }
        if self.col + 1 >= self.cols {
            self.pending_wrap = true;
        } else {
            self.col += 1;
        }
    }

    fn feed_char(&mut self, ch: char) {
        match self.state {
            ParseState::Normal => match ch {
                '\x1b' => self.state = ParseState::Esc,
                '\r' => {
                    self.col = 0;
                    self.pending_wrap = false;
                }
                '\n' => self.line_feed(),
                '\x08' => {
                    self.col = self.col.saturating_sub(1);
                    self.pending_wrap = false;
                }
                '\t' => {
                    self.pending_wrap = false;
                    self.col = (((self.col / 8) + 1) * 8).min(self.cols - 1);
                }
                c if !c.is_control() => self.put_char(c),
                _ => {}
            },
            ParseState::Esc => match ch {
                '[' => {
                    self.csi_buf.clear();
                    self.state = ParseState::Csi;
                }
                ']' => self.state = ParseState::Osc,
                'P' | '_' | '^' | 'X' => self.state = ParseState::StringSeq,
                '(' | ')' | '*' | '+' => self.state = ParseState::Charset,
                'M' => {
                    if self.row > 0 {
                        self.row -= 1;
                    }
                    self.pending_wrap = false;
                    self.state = ParseState::Normal;
                }
                '7' => {
                    self.saved_row = self.row;
                    self.saved_col = self.col;
                    self.state = ParseState::Normal;
                }
                '8' => {
                    self.row = self.saved_row.min(self.rows - 1);
                    self.col = self.saved_col.min(self.cols - 1);
                    self.pending_wrap = false;
                    self.state = ParseState::Normal;
                }
                'c' => {
                    self.clear_all();
                    self.row = 0;
                    self.col = 0;
                    self.pending_wrap = false;
                    self.state = ParseState::Normal;
                }
                _ => self.state = ParseState::Normal,
            },
            ParseState::Charset => {
                self.state = ParseState::Normal;
            }
            ParseState::StringSeq => {
                if ch == '\x1b' {
                    self.state = ParseState::StringEsc;
                }
            }
            ParseState::StringEsc => {
                self.state = match ch {
                    '\\' => ParseState::Normal,
                    '\x1b' => ParseState::StringEsc,
                    _ => ParseState::StringSeq,
                };
            }
            ParseState::Osc => {
                if ch == '\x07' {
                    self.state = ParseState::Normal;
                } else if ch == '\x1b' {
                    self.state = ParseState::OscEsc;
                }
            }
            ParseState::OscEsc => {
                self.state = match ch {
                    '\\' => ParseState::Normal,
                    '\x1b' => ParseState::OscEsc,
                    _ => ParseState::Osc,
                };
            }
            ParseState::Csi => {
                if ('@'..='~').contains(&ch) {
                    self.handle_csi(ch);
                    self.state = ParseState::Normal;
                } else if ch.is_ascii() && self.csi_buf.len() < 64 {
                    self.csi_buf.push(ch as u8);
                }
            }
        }
    }

    fn parse_params(&self) -> (bool, Vec<usize>) {
        let raw = std::str::from_utf8(&self.csi_buf).unwrap_or("");
        let is_private = raw.starts_with(['?', '>', '<', '='])
            || raw.bytes().any(|b| (b' '..=b'/').contains(&b));
        let body = raw.trim_start_matches(|c: char| !c.is_ascii_digit() && c != ';');
        let nums = if body.is_empty() {
            Vec::new()
        } else {
            body.split(';')
                .map(|part| part.parse::<usize>().unwrap_or(0))
                .collect()
        };
        (is_private, nums)
    }

    fn handle_csi(&mut self, cmd: char) {
        let (is_private, params) = self.parse_params();
        if is_private {
            return;
        }
        let p0 = params.first().copied().unwrap_or(0);
        let p1 = params.get(1).copied().unwrap_or(0);

        match cmd {
            'A' => {
                self.row = self.row.saturating_sub(p0.max(1));
                self.pending_wrap = false;
            }
            'B' => {
                self.row = (self.row + p0.max(1)).min(self.rows - 1);
                self.pending_wrap = false;
            }
            'C' => {
                self.col = (self.col + p0.max(1)).min(self.cols - 1);
                self.pending_wrap = false;
            }
            'D' => {
                self.col = self.col.saturating_sub(p0.max(1));
                self.pending_wrap = false;
            }
            'E' => {
                self.row = (self.row + p0.max(1)).min(self.rows - 1);
                self.col = 0;
                self.pending_wrap = false;
            }
            'F' => {
                self.row = self.row.saturating_sub(p0.max(1));
                self.col = 0;
                self.pending_wrap = false;
            }
            'G' => {
                self.col = p0.saturating_sub(1).min(self.cols - 1);
                self.pending_wrap = false;
            }
            'd' => {
                self.row = p0.saturating_sub(1).min(self.rows - 1);
                self.pending_wrap = false;
            }
            'H' | 'f' => {
                self.row = p0.saturating_sub(1).min(self.rows - 1);
                self.col = p1.saturating_sub(1).min(self.cols - 1);
                self.pending_wrap = false;
            }
            'J' => match p0 {
                0 => {
                    self.grid[self.row][self.col..].fill(' ');
                    for r in (self.row + 1)..self.rows {
                        self.grid[r].fill(' ');
                    }
                }
                1 => {
                    for r in 0..self.row {
                        self.grid[r].fill(' ');
                    }
                    let end = (self.col + 1).min(self.cols);
                    self.grid[self.row][..end].fill(' ');
                }
                2 | 3 => self.clear_all(),
                _ => {}
            },
            'K' => match p0 {
                0 => self.grid[self.row][self.col..].fill(' '),
                1 => {
                    let end = (self.col + 1).min(self.cols);
                    self.grid[self.row][..end].fill(' ');
                }
                2 => self.grid[self.row].fill(' '),
                _ => {}
            },
            'X' => {
                let end = (self.col + p0.max(1)).min(self.cols);
                self.grid[self.row][self.col..end].fill(' ');
            }
            'P' => {
                let n = p0.max(1);
                let row = &mut self.grid[self.row];
                let avail = self.cols.saturating_sub(self.col);
                let del = n.min(avail);
                for idx in self.col..(self.cols - del) {
                    row[idx] = row[idx + del];
                }
                row[(self.cols - del)..].fill(' ');
            }
            'S' => self.scroll_up(p0.max(1)),
            's' => {
                self.saved_row = self.row;
                self.saved_col = self.col;
            }
            'u' => {
                self.row = self.saved_row.min(self.rows - 1);
                self.col = self.saved_col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            _ => {}
        }
    }
}
