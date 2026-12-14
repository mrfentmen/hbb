//! HX013 wall-clock sleep in a test.
//!
//! PARITY: `scripts/code_health/py_rules_sleep.py` @ `a6d60ed` (243 LOC).
//!
//! A fixed delay is a race against the runner load. The one sleep that is
//! not is the interval of a loop that polls a condition under a bound, so
//! the poll-shape analysis lives here too.
//!
//! The Rust port is self-contained: it parses the subset of Python used by
//! the rule (imports, assignments, loops, branches, `try`, calls,
//! attributes, comparisons, boolean ops) and mirrors the upstream helpers
//! (`_delay`, `_zero`, `_clock_call`, `_duration`, `_clock_value`,
//! `_clock_only`, `_clock_names`, `_turns_on_condition`, `_exits_on_condition`,
//! `_deadline_poll`, `_sleep_loops`). Import aliases are resolved the way
//! `canonical_tree` does (`import time as t`, `from time import sleep`),
//! so an alias neither hides a sleep nor turns a local helper into one.
//!
//! Scope note: the upstream checker runs on tests only (`include=TESTS` in
//! `config.py`). Path scoping lives in the engine, not here; this module
//! only reports the offending line numbers for a given source text.

use std::collections::{HashMap, HashSet};

/// Canonical sleep APIs and the keyword names holding their delay.
/// PARITY: `_SLEEPS` (positional slot 0 plus these keywords).
fn sleep_delay_keywords(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "time.sleep" => Some(&["secs", "seconds"]),
        "asyncio.sleep" => Some(&["delay"]),
        "anyio.sleep" => Some(&["delay"]),
        "trio.sleep" => Some(&["seconds"]),
        "threading.Event().wait" => Some(&["timeout"]),
        _ => None,
    }
}

/// Wall-clock reads. PARITY: `_CLOCKS`.
const CLOCKS: &[&str] = &[
    "time.monotonic",
    "time.time",
    "time.perf_counter",
    "time.monotonic_ns",
    "time.time_ns",
];

#[derive(Debug, Clone, PartialEq)]
enum ConstVal {
    NoneVal,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
}

#[derive(Debug, Clone, PartialEq)]
enum BinOpKind {
    Add,
    Sub,
    Mult,
    Div,
    Mod,
}

#[derive(Debug, Clone, PartialEq)]
enum UnaryKind {
    Not,
    Plus,
    Minus,
    Invert,
}

#[derive(Debug, Clone, PartialEq)]
enum BoolOpKind {
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq)]
enum CmpOp {
    Lt,
    Gt,
    LtE,
    GtE,
    Eq,
    NotEq,
    Is,
    IsNot,
    In,
    NotIn,
}

#[derive(Debug, Clone)]
struct Keyword {
    arg: Option<String>,
    value: Expr,
}

#[derive(Debug, Clone)]
struct CallNode {
    line: usize,
    func: Box<Expr>,
    args: Vec<Expr>,
    keywords: Vec<Keyword>,
}

#[derive(Debug, Clone)]
enum Expr {
    Name(String),
    Const(ConstVal),
    Attr(Box<Expr>, String),
    Call(CallNode),
    BinOp(Box<Expr>, BinOpKind, Box<Expr>),
    UnaryOp(UnaryKind, Box<Expr>),
    BoolOp(BoolOpKind, Vec<Expr>),
    Compare(Box<Expr>, Vec<CmpOp>, Vec<Expr>),
    Subscript(Box<Expr>, Box<Expr>),
    Dict(Vec<(Expr, Expr)>),
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Await(Box<Expr>),
    JoinedStr(Vec<Expr>),
    Opaque,
}

#[derive(Debug, Clone)]
struct ExceptHandler {
    bound: Option<String>,
    body: Vec<Stmt>,
}

#[derive(Debug, Clone)]
enum Stmt {
    Import {
        line: usize,
        names: Vec<(String, Option<String>)>,
    },
    ImportFrom {
        line: usize,
        module: Option<String>,
        level: usize,
        names: Vec<(String, Option<String>)>,
    },
    Assign {
        line: usize,
        targets: Vec<Expr>,
        value: Expr,
    },
    AugAssign {
        line: usize,
        target: Expr,
        value: Expr,
    },
    AnnAssign {
        line: usize,
        target: Expr,
        value: Option<Expr>,
    },
    ExprStmt {
        line: usize,
        expr: Expr,
    },
    FuncDef {
        line: usize,
        name: String,
        args: Vec<String>,
        body: Vec<Stmt>,
    },
    AsyncFuncDef {
        line: usize,
        name: String,
        args: Vec<String>,
        body: Vec<Stmt>,
    },
    ClassDef {
        line: usize,
        name: String,
        body: Vec<Stmt>,
    },
    For {
        line: usize,
        target: Expr,
        iter: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    AsyncFor {
        line: usize,
        target: Expr,
        iter: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    While {
        line: usize,
        test: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    If {
        line: usize,
        test: Expr,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
    Try {
        line: usize,
        body: Vec<Stmt>,
        handlers: Vec<ExceptHandler>,
        orelse: Vec<Stmt>,
        finalbody: Vec<Stmt>,
    },
    With {
        line: usize,
        bound: Vec<String>,
        body: Vec<Stmt>,
    },
    Return {
        line: usize,
        value: Option<Expr>,
    },
    Break {
        line: usize,
    },
    Continue {
        line: usize,
    },
    Pass {
        line: usize,
    },
    Assert {
        line: usize,
        test: Expr,
    },
    Generic {
        line: usize,
        body: Vec<Stmt>,
        orelse: Vec<Stmt>,
    },
}

fn is_name_start(c: char) -> bool {
    c == '_' || c.is_ascii_alphabetic()
}

fn is_name_char(c: char) -> bool {
    c == '_' || c.is_ascii_alphanumeric()
}

fn is_valid_name(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if is_name_start(c) => chars.all(is_name_char),
        _ => false,
    }
}

struct ExprParser {
    chars: Vec<char>,
    pos: usize,
    line: usize,
}

impl ExprParser {
    fn new(s: &str, line: usize) -> Self {
        Self {
            chars: s.chars().collect(),
            pos: 0,
            line,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn advance(&mut self) -> Option<char> {
        let c = self.chars.get(self.pos).copied();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn eat_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    fn starts_with_word(&self, word: &str) -> bool {
        let end = self.pos + word.len();
        if end > self.chars.len() {
            return false;
        }
        let got: String = self.chars[self.pos..end].iter().collect();
        if got != word {
            return false;
        }
        if end < self.chars.len() && is_name_char(self.chars[end]) {
            return false;
        }
        if self.pos > 0 && is_name_char(self.chars[self.pos - 1]) {
            return false;
        }
        true
    }

    fn eat_word(&mut self, word: &str) -> bool {
        self.eat_ws();
        if self.starts_with_word(word) {
            self.pos += word.len();
            true
        } else {
            false
        }
    }

    fn parse_expr(&mut self) -> Expr {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Expr {
        let mut parts = vec![self.parse_and()];
        loop {
            if self.eat_word("or") {
                parts.push(self.parse_and());
            } else {
                break;
            }
        }
        if parts.len() == 1 {
            parts.pop().unwrap()
        } else {
            Expr::BoolOp(BoolOpKind::Or, parts)
        }
    }

    fn parse_and(&mut self) -> Expr {
        let mut parts = vec![self.parse_not()];
        loop {
            if self.eat_word("and") {
                parts.push(self.parse_not());
            } else {
                break;
            }
        }
        if parts.len() == 1 {
            parts.pop().unwrap()
        } else {
            Expr::BoolOp(BoolOpKind::And, parts)
        }
    }

    fn parse_not(&mut self) -> Expr {
        if self.eat_word("not") {
            let inner = self.parse_not();
            Expr::UnaryOp(UnaryKind::Not, Box::new(inner))
        } else {
            self.parse_compare()
        }
    }

    fn parse_compare(&mut self) -> Expr {
        let left = self.parse_addsub();
        let mut ops = Vec::new();
        let mut rights = Vec::new();
        loop {
            self.eat_ws();
            let op = if self.eat_two('<', '=') {
                Some(CmpOp::LtE)
            } else if self.eat_two('>', '=') {
                Some(CmpOp::GtE)
            } else if self.eat_two('=', '=') {
                Some(CmpOp::Eq)
            } else if self.eat_two('!', '=') {
                Some(CmpOp::NotEq)
            } else if self.peek() == Some('<') {
                self.pos += 1;
                Some(CmpOp::Lt)
            } else if self.peek() == Some('>') {
                self.pos += 1;
                Some(CmpOp::Gt)
            } else if self.starts_with_word("is") {
                self.pos += 2;
                self.eat_ws();
                if self.starts_with_word("not") {
                    self.pos += 3;
                    Some(CmpOp::IsNot)
                } else {
                    Some(CmpOp::Is)
                }
            } else if self.starts_with_word("not") {
                let save = self.pos;
                self.pos += 3;
                self.eat_ws();
                if self.starts_with_word("in") {
                    self.pos += 2;
                    Some(CmpOp::NotIn)
                } else {
                    self.pos = save;
                    None
                }
            } else if self.starts_with_word("in") {
                self.pos += 2;
                Some(CmpOp::In)
            } else {
                None
            };
            match op {
                Some(o) => {
                    let right = self.parse_addsub();
                    ops.push(o);
                    rights.push(right);
                }
                None => break,
            }
        }
        if ops.is_empty() {
            left
        } else {
            Expr::Compare(Box::new(left), ops, rights)
        }
    }

    fn eat_two(&mut self, a: char, b: char) -> bool {
        self.eat_ws();
        if self.peek() == Some(a) && self.peek_next() == Some(b) {
            self.pos += 2;
            true
        } else {
            false
        }
    }

    fn parse_addsub(&mut self) -> Expr {
        let mut left = self.parse_muldiv();
        loop {
            self.eat_ws();
            let op = if self.peek() == Some('+')
                && self.peek_next() != Some('=')
            {
                self.pos += 1;
                Some(BinOpKind::Add)
            } else if self.peek() == Some('-')
                && self.peek_next() != Some('=')
            {
                self.pos += 1;
                Some(BinOpKind::Sub)
            } else {
                None
            };
            match op {
                Some(k) => {
                    let right = self.parse_muldiv();
                    left = Expr::BinOp(Box::new(left), k, Box::new(right));
                }
                None => break,
            }
        }
        left
    }

    fn parse_muldiv(&mut self) -> Expr {
        let mut left = self.parse_unary();
        loop {
            self.eat_ws();
            let op = if self.peek() == Some('*')
                && self.peek_next() != Some('*')
                && self.peek_next() != Some('=')
            {
                self.pos += 1;
                Some(BinOpKind::Mult)
            } else if self.peek() == Some('/')
                && self.peek_next() != Some('=')
            {
                self.pos += 1;
                Some(BinOpKind::Div)
            } else if self.peek() == Some('%')
                && self.peek_next() != Some('=')
            {
                self.pos += 1;
                Some(BinOpKind::Mod)
            } else {
                None
            };
            match op {
                Some(k) => {
                    let right = self.parse_unary();
                    left = Expr::BinOp(Box::new(left), k, Box::new(right));
                }
                None => break,
            }
        }
        left
    }

    fn parse_unary(&mut self) -> Expr {
        self.eat_ws();
        if self.peek() == Some('+') && self.peek_next() != Some('=') {
            self.pos += 1;
            let inner = self.parse_unary();
            return Expr::UnaryOp(UnaryKind::Plus, Box::new(inner));
        }
        if self.peek() == Some('-') && self.peek_next() != Some('=') {
            self.pos += 1;
            let inner = self.parse_unary();
            return Expr::UnaryOp(UnaryKind::Minus, Box::new(inner));
        }
        if self.peek() == Some('~') {
            self.pos += 1;
            let inner = self.parse_unary();
            return Expr::UnaryOp(UnaryKind::Invert, Box::new(inner));
        }
        self.parse_await()
    }

    fn parse_await(&mut self) -> Expr {
        if self.eat_word("await") {
            let inner = self.parse_await();
            Expr::Await(Box::new(inner))
        } else {
            self.parse_postfix()
        }
    }

    fn parse_postfix(&mut self) -> Expr {
        let mut node = self.parse_primary();
        loop {
            self.eat_ws();
            if self.peek() == Some('.') {
                self.pos += 1;
                self.eat_ws();
                let name = self.parse_name();
                if name.is_empty() {
                    break;
                }
                node = Expr::Attr(Box::new(node), name);
            } else if self.peek() == Some('(') {
                self.pos += 1;
                let (args, keywords) = self.parse_call_args();
                self.eat_ws();
                if self.peek() == Some(')') {
                    self.pos += 1;
                }
                let line = self.line;
                node = Expr::Call(CallNode {
                    line,
                    func: Box::new(node),
                    args,
                    keywords,
                });
            } else if self.peek() == Some('[') {
                self.pos += 1;
                let inner = self.parse_expr();
                self.eat_ws();
                if self.peek() == Some(']') {
                    self.pos += 1;
                }
                node = Expr::Subscript(Box::new(node), Box::new(inner));
            } else {
                break;
            }
        }
        node
    }

    fn parse_call_args(&mut self) -> (Vec<Expr>, Vec<Keyword>) {
        let mut args = Vec::new();
        let mut keywords = Vec::new();
        loop {
            self.eat_ws();
            if matches!(self.peek(), None | Some(')')) {
                break;
            }
            if self.peek() == Some(',') {
                self.pos += 1;
                continue;
            }
            if self.peek() == Some('*') && self.peek_next() == Some('*') {
                self.pos += 2;
                let value = self.parse_expr();
                keywords.push(Keyword {
                    arg: None,
                    value,
                });
                self.eat_ws();
                if self.peek() == Some(',') {
                    self.pos += 1;
                }
                continue;
            }
            if self.peek() == Some('*') {
                self.pos += 1;
                let value = self.parse_expr();
                args.push(value);
                self.eat_ws();
                if self.peek() == Some(',') {
                    self.pos += 1;
                }
                continue;
            }
            let save = self.pos;
            let name = self.parse_name();
            self.eat_ws();
            if !name.is_empty() && self.peek() == Some('=') && self.peek_next() != Some('=') {
                self.pos += 1;
                let value = self.parse_expr();
                keywords.push(Keyword {
                    arg: Some(name),
                    value,
                });
            } else {
                self.pos = save;
                let value = self.parse_expr();
                if matches!(value, Expr::Opaque) && self.pos == save {
                    break;
                }
                args.push(value);
            }
            self.eat_ws();
            if self.peek() == Some(',') {
                self.pos += 1;
            } else if matches!(self.peek(), None | Some(')')) {
                break;
            }
        }
        (args, keywords)
    }

    fn parse_name(&mut self) -> String {
        self.eat_ws();
        let start = self.pos;
        match self.peek() {
            Some(c) if is_name_start(c) => {
                self.pos += 1;
            }
            _ => return String::new(),
        }
        while matches!(self.peek(), Some(c) if is_name_char(c)) {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn parse_primary(&mut self) -> Expr {
        self.eat_ws();
        match self.peek() {
            None => Expr::Opaque,
            Some('(') => {
                self.pos += 1;
                self.eat_ws();
                if self.peek() == Some(')') {
                    self.pos += 1;
                    return Expr::Tuple(Vec::new());
                }
                let first = self.parse_expr();
                self.eat_ws();
                if self.peek() == Some(',') {
                    let mut items = vec![first];
                    while self.peek() == Some(',') {
                        self.pos += 1;
                        self.eat_ws();
                        if matches!(self.peek(), None | Some(')')) {
                            break;
                        }
                        items.push(self.parse_expr());
                        self.eat_ws();
                    }
                    if self.peek() == Some(')') {
                        self.pos += 1;
                    }
                    Expr::Tuple(items)
                } else {
                    if self.peek() == Some(')') {
                        self.pos += 1;
                    }
                    first
                }
            }
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.eat_ws();
                    if matches!(self.peek(), None | Some(']')) {
                        break;
                    }
                    items.push(self.parse_expr());
                    self.eat_ws();
                    if self.peek() == Some(',') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.peek() == Some(']') {
                    self.pos += 1;
                }
                Expr::List(items)
            }
            Some('{') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.eat_ws();
                    if matches!(self.peek(), None | Some('}')) {
                        break;
                    }
                    let key = self.parse_expr();
                    self.eat_ws();
                    if self.peek() == Some(':') {
                        self.pos += 1;
                        let value = self.parse_expr();
                        items.push((key, value));
                    } else {
                        items.push((
                            Expr::Const(ConstVal::NoneVal),
                            key,
                        ));
                    }
                    self.eat_ws();
                    if self.peek() == Some(',') {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.peek() == Some('}') {
                    self.pos += 1;
                }
                Expr::Dict(items)
            }
            Some('\'') | Some('"') => self.parse_string(),
            Some(c) if c.is_ascii_digit() => self.parse_number(),
            Some(c) if is_name_start(c) => {
                if self.starts_with_word("lambda") {
                    while matches!(self.peek(), Some(ch) if ch != '\n') {
                        self.pos += 1;
                    }
                    Expr::Opaque
                } else if self.starts_with_word("None") {
                    self.pos += 4;
                    Expr::Const(ConstVal::NoneVal)
                } else if self.starts_with_word("True") {
                    self.pos += 4;
                    Expr::Const(ConstVal::Bool(true))
                } else if self.starts_with_word("False") {
                    self.pos += 5;
                    Expr::Const(ConstVal::Bool(false))
                } else {
                    let name = self.parse_name();
                    Expr::Name(name)
                }
            }
            _ => {
                if self.starts_with_word("None") {
                    self.pos += 4;
                    return Expr::Const(ConstVal::NoneVal);
                }
                self.pos += 1;
                Expr::Opaque
            }
        }
    }

    fn parse_string(&mut self) -> Expr {
        let mut prefix = String::new();
        let save = self.pos;
        while matches!(self.peek(), Some(c) if is_name_char(c)) {
            prefix.push(self.advance().unwrap_or(' '));
        }
        let quote = match self.peek() {
            Some('\'') | Some('"') => self.advance().unwrap_or('\''),
            _ => {
                self.pos = save;
                return Expr::Opaque;
            }
        };
        let is_triple = self.peek() == Some(quote) && self.peek_next() == Some(quote);
        if is_triple {
            self.pos += 2;
        }
        let mut content = String::new();
        let mut inners = Vec::new();
        let is_f = prefix.contains('f') || prefix.contains('F');
        loop {
            match self.peek() {
                None => break,
                Some('\\') => {
                    content.push('\\');
                    self.pos += 1;
                    if let Some(c) = self.advance() {
                        content.push(c);
                    }
                }
                Some('{') if is_f => {
                    self.pos += 1;
                    let mut depth = 1usize;
                    let mut inner = String::new();
                    while depth > 0 {
                        match self.peek() {
                            None => break,
                            Some('{') => {
                                depth += 1;
                                inner.push('{');
                                self.pos += 1;
                            }
                            Some('}') => {
                                depth -= 1;
                                self.pos += 1;
                                if depth > 0 {
                                    inner.push('}');
                                }
                            }
                            Some(c) => {
                                inner.push(c);
                                self.pos += 1;
                            }
                        }
                    }
                    if !inner.trim().is_empty() {
                        let mut sub = ExprParser::new(inner.trim(), self.line);
                        inners.push(sub.parse_expr());
                    }
                }
                Some(c) if c == quote => {
                    if is_triple {
                        if self.peek_next() == Some(quote) {
                            let after = if self.pos + 2 < self.chars.len() {
                                Some(self.chars[self.pos + 2])
                            } else {
                                None
                            };
                            if after == Some(quote) {
                                self.pos += 3;
                                break;
                            }
                        }
                        content.push(c);
                        self.pos += 1;
                    } else {
                        self.pos += 1;
                        break;
                    }
                }
                Some(c) => {
                    content.push(c);
                    self.pos += 1;
                }
            }
        }
        if is_f && !inners.is_empty() {
            Expr::JoinedStr(inners)
        } else {
            Expr::Const(ConstVal::Str(content))
        }
    }

    fn parse_number(&mut self) -> Expr {
        self.eat_ws();
        let start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '_') {
            self.pos += 1;
        }
        let is_float = self.peek() == Some('.')
            && self
                .peek_next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
        if is_float {
            self.pos += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '_') {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            let save = self.pos;
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            if matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '_') {
                    self.pos += 1;
                }
            } else {
                self.pos = save;
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        let clean: String = text.chars().filter(|c| *c != '_').collect();
        if clean.contains('.') || clean.contains('e') || clean.contains('E') {
            match clean.parse::<f64>() {
                Ok(v) => Expr::Const(ConstVal::Float(v)),
                Err(_) => Expr::Opaque,
            }
        } else {
            match clean.parse::<i64>() {
                Ok(v) => Expr::Const(ConstVal::Int(v)),
                Err(_) => Expr::Opaque,
            }
        }
    }
}

fn parse_expr_text(s: &str, line: usize) -> Expr {
    let text = s.trim();
    if text.is_empty() {
        return Expr::Opaque;
    }
    let mut parser = ExprParser::new(text, line);
    let expr = parser.parse_expr();
    expr
}

fn parse_params(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in s.split(',') {
        let mut piece = part.trim().to_string();
        if piece.is_empty() || piece == "/" || piece == "*" {
            continue;
        }
        if piece.starts_with("**") {
            piece = piece[2..].trim().to_string();
        } else if piece.starts_with('*') {
            piece = piece[1..].trim().to_string();
        }
        if let Some(idx) = piece.find(':') {
            piece = piece[..idx].trim().to_string();
        }
        if let Some(idx) = piece.find('=') {
            piece = piece[..idx].trim().to_string();
        }
        if is_valid_name(&piece) {
            out.push(piece);
        }
    }
    out
}

fn strip_inline_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut idx = 0usize;
    while idx < bytes.len() {
        let c = bytes[idx] as char;
        if c == '\\' {
            idx += 2;
            continue;
        }
        if !in_single && !in_double && c == '#' {
            return s[..idx].trim_end();
        }
        if !in_double && c == '\'' {
            in_single = !in_single;
        } else if !in_single && c == '"' {
            in_double = !in_double;
        }
        idx += 1;
    }
    s
}

fn indent_of(line: &str) -> usize {
    let mut count = 0usize;
    for c in line.chars() {
        if c == ' ' {
            count += 1;
        } else if c == '\t' {
            count += 8 - (count % 8);
        } else {
            break;
        }
    }
    count
}

struct LineInfo {
    lineno: usize,
    indent: usize,
    text: String,
}

fn collect_lines(source: &str) -> Vec<LineInfo> {
    let mut out = Vec::new();
    for (idx, raw) in source.lines().enumerate() {
        let stripped = raw.trim();
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        let code = strip_inline_comment(raw);
        if code.trim().is_empty() {
            continue;
        }
        out.push(LineInfo {
            lineno: idx + 1,
            indent: indent_of(raw),
            text: code.trim().to_string(),
        });
    }
    out
}

fn find_top_assign(s: &str) -> Option<Vec<usize>> {
    let items: Vec<(usize, char)> = s.char_indices().collect();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut positions = Vec::new();
    let mut i = 0usize;
    while i < items.len() {
        let (byte_idx, c) = items[i];
        let _ = byte_idx;
        if c == '\\' {
            i += 2;
            continue;
        }
        if !in_single && !in_double {
            match c {
                '\'' => in_single = true,
                '"' => in_double = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    if depth > 0 {
                        depth -= 1;
                    }
                }
                '=' => {
                    let prev = if i > 0 { Some(items[i - 1].1) } else { None };
                    let next = items.get(i + 1).map(|(_, ch)| *ch);
                    let is_double = next == Some('=');
                    let is_part = matches!(
                        prev,
                        Some('=' | '!' | '<' | '>' | ':' | '+' | '-' | '*' | '/' | '%' | '@' | '&'
                        | '|' | '^')
                    );
                    if !is_double && !is_part && depth == 0 {
                        positions.push(byte_idx);
                    }
                    if is_double {
                        i += 1;
                    }
                }
                _ => {}
            }
        } else if in_single && c == '\'' {
            in_single = false;
        } else if in_double && c == '"' {
            in_double = false;
        }
        i += 1;
    }
    if positions.is_empty() {
        None
    } else {
        Some(positions)
    }
}

fn split_targets(s: &str, positions: &[usize]) -> (Vec<String>, String) {
    let mut targets = Vec::new();
    let mut prev = 0usize;
    for (i, pos) in positions.iter().enumerate() {
        if i < positions.len() - 1 {
            targets.push(s[prev..*pos].trim().to_string());
            prev = *pos + 1;
        } else {
            targets.push(s[prev..*pos].trim().to_string());
            let value = s[*pos + 1..].trim().to_string();
            return (targets, value);
        }
    }
    (targets, String::new())
}

fn parse_simple_stmt(text: &str, lineno: usize) -> Stmt {
    if text.starts_with("import ") {
        let rest = text["import ".len()..].trim();
        let mut names = Vec::new();
        for part in rest.split(',') {
            let piece = part.trim();
            if piece.is_empty() {
                continue;
            }
            if let Some(idx) = piece.find(" as ") {
                let full = piece[..idx].trim().to_string();
                let alias = piece[idx + 4..].trim().to_string();
                if !full.is_empty() && is_valid_name(&alias) {
                    names.push((full, Some(alias)));
                }
            } else if is_valid_name(piece)
                || piece.contains('.') && !piece.contains(' ')
            {
                names.push((piece.to_string(), None));
            }
        }
        return Stmt::Import {
            line: lineno,
            names,
        };
    }
    if text.starts_with("from ") {
        let mut level = 0usize;
        let mut rest = text["from ".len()..].trim();
        while rest.starts_with('.') {
            level += 1;
            rest = rest[1..].trim_start();
        }
        if let Some(idx) = rest.find(" import ") {
            let module = rest[..idx].trim().to_string();
            let list = rest[idx + 8..].trim().trim_matches(|c| c == '(' || c == ')');
            let mut names = Vec::new();
            for part in list.split(',') {
                let piece = part.trim().trim_matches(|c| c == '(' || c == ')');
                if piece.is_empty() || piece == "*" {
                    continue;
                }
                if let Some(aidx) = piece.find(" as ") {
                    let full = piece[..aidx].trim().to_string();
                    let alias = piece[aidx + 4..].trim().to_string();
                    names.push((full, Some(alias)));
                } else {
                    names.push((piece.to_string(), None));
                }
            }
            let module_opt = if module.is_empty() {
                None
            } else {
                Some(module)
            };
            return Stmt::ImportFrom {
                line: lineno,
                module: module_opt,
                level,
                names,
            };
        }
    }
    if text == "break" {
        return Stmt::Break { line: lineno };
    }
    if text == "continue" {
        return Stmt::Continue { line: lineno };
    }
    if text == "pass" {
        return Stmt::Pass { line: lineno };
    }
    if text.starts_with("return") {
        let after = text["return".len()..].trim();
        if after.is_empty() {
            return Stmt::Return {
                line: lineno,
                value: None,
            };
        }
        return Stmt::Return {
            line: lineno,
            value: Some(parse_expr_text(after, lineno)),
        };
    }
    if text.starts_with("assert ") {
        let after = text["assert ".len()..].trim();
        return Stmt::Assert {
            line: lineno,
            test: parse_expr_text(after, lineno),
        };
    }
    if text.starts_with("raise")
        || text.starts_with("del ")
        || text.starts_with("global ")
        || text.starts_with("nonlocal ")
    {
        return Stmt::Pass { line: lineno };
    }
    for op in ["+=", "-=", "*=", "/=", "%=", "@=", "&=", "|=", "^=", ">>=", "<<=", "**="] {
        if let Some(idx) = text.find(op) {
            let left = text[..idx].trim();
            let right = text[idx + op.len()..].trim();
            if !left.is_empty() && !right.is_empty() {
                return Stmt::AugAssign {
                    line: lineno,
                    target: parse_expr_text(left, lineno),
                    value: parse_expr_text(right, lineno),
                };
            }
        }
    }
    if let Some(positions) = find_top_assign(text) {
        let (target_texts, value_text) = split_targets(text, &positions);
        if !value_text.is_empty()
            && target_texts.iter().all(|t| !t.is_empty())
        {
            let mut targets = Vec::new();
            for target in target_texts {
                if target.contains(':') && !target.contains('[') && !target.contains('(') {
                    if let Some(cidx) = target.find(':') {
                        let name_part = target[..cidx].trim();
                        targets.push(parse_expr_text(name_part, lineno));
                    } else {
                        targets.push(parse_expr_text(&target, lineno));
                    }
                } else {
                    targets.push(parse_expr_text(&target, lineno));
                }
            }
            if target_texts.iter().any(|t| t.contains(':')) {
                return Stmt::AnnAssign {
                    line: lineno,
                    target: targets.remove(0),
                    value: Some(parse_expr_text(&value_text, lineno)),
                };
            }
            return Stmt::Assign {
                line: lineno,
                targets,
                value: parse_expr_text(&value_text, lineno),
            };
        }
    }
    if text.contains(':')
        && !text.contains('[')
        && !text.contains('(')
        && !text.contains('{')
        && !text.contains('=')
    {
        if let Some(cidx) = text.find(':') {
            let name_part = text[..cidx].trim();
            if is_valid_name(name_part) {
                return Stmt::AnnAssign {
                    line: lineno,
                    target: parse_expr_text(name_part, lineno),
                    value: None,
                };
            }
        }
    }
    Stmt::ExprStmt {
        line: lineno,
        expr: parse_expr_text(text, lineno),
    }
}

fn parse_block(lines: &[LineInfo], pos: &mut usize, indent: usize) -> Vec<Stmt> {
    let mut out = Vec::new();
    while *pos < lines.len() {
        let info_indent = lines[*pos].indent;
        let text = lines[*pos].text.clone();
        let lineno = lines[*pos].lineno;
        if info_indent < indent {
            break;
        }
        if info_indent > indent {
            *pos += 1;
            continue;
        }
        if text == "else:" || text.starts_with("elif ") || text.starts_with("except") || text == "except:" || text.starts_with("finally:") || text == "finally:" {
            break;
        }
        if text.ends_with(':') {
            if let Some(stmt) = parse_compound(lines, pos, indent) {
                out.push(stmt);
                continue;
            }
        }
        out.push(parse_simple_stmt(&text, lineno));
        *pos += 1;
    }
    out
}

fn body_indent(lines: &[LineInfo], pos: usize) -> Option<usize> {
    let mut idx = pos;
    while idx < lines.len() {
        if !lines[idx].text.is_empty() {
            return Some(lines[idx].indent);
        }
        idx += 1;
    }
    None
}

fn parse_compound(
    lines: &[LineInfo],
    pos: &mut usize,
    indent: usize,
) -> Option<Stmt> {
    let text = lines[*pos].text.clone();
    let lineno = lines[*pos].lineno;
    if text.starts_with("async def ") && text.ends_with(':') {
        let header = text["async def ".len()..text.len() - 1].trim();
        let name_end = header.find('(').unwrap_or(header.len());
        let name = header[..name_end].trim().to_string();
        let params_text = if header.contains('(') && header.contains(')') {
            let start = header.find('(').unwrap_or(0) + 1;
            let end = header.rfind(')').unwrap_or(header.len());
            header[start..end].to_string()
        } else {
            String::new()
        };
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        if next_indent <= indent {
            return Some(Stmt::AsyncFuncDef {
                line: lineno,
                name,
                args: parse_params(&params_text),
                body: Vec::new(),
            });
        }
        let body = parse_block(lines, pos, next_indent);
        return Some(Stmt::AsyncFuncDef {
            line: lineno,
            name,
            args: parse_params(&params_text),
            body,
        });
    }
    if text.starts_with("def ") && text.ends_with(':') {
        let header = text["def ".len()..text.len() - 1].trim();
        let name_end = header.find('(').unwrap_or(header.len());
        let name = header[..name_end].trim().to_string();
        let params_text = if header.contains('(') && header.contains(')') {
            let start = header.find('(').unwrap_or(0) + 1;
            let end = header.rfind(')').unwrap_or(header.len());
            header[start..end].to_string()
        } else {
            String::new()
        };
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        if next_indent <= indent {
            return Some(Stmt::FuncDef {
                line: lineno,
                name,
                args: parse_params(&params_text),
                body: Vec::new(),
            });
        }
        let body = parse_block(lines, pos, next_indent);
        return Some(Stmt::FuncDef {
            line: lineno,
            name,
            args: parse_params(&params_text),
            body,
        });
    }
    if text.starts_with("class ") && text.ends_with(':') {
        let header = text["class ".len()..text.len() - 1].trim();
        let name_end = header
            .find(|c| c == '(' || c == ':')
            .unwrap_or(header.len());
        let name = header[..name_end].trim().to_string();
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        if next_indent <= indent {
            return Some(Stmt::ClassDef {
                line: lineno,
                name,
                body: Vec::new(),
            });
        }
        let body = parse_block(lines, pos, next_indent);
        return Some(Stmt::ClassDef {
            line: lineno,
            name,
            body,
        });
    }
    if (text.starts_with("for ") || text.starts_with("async for ")) && text.ends_with(':') {
        let is_async = text.starts_with("async for ");
        let header = if is_async {
            text["async for ".len()..text.len() - 1].trim()
        } else {
            text["for ".len()..text.len() - 1].trim()
        };
        if let Some(idx) = find_for_in(header) {
            let target_text = header[..idx].trim();
            let after_in = header[idx + 2..].trim_start_matches(|c| c == ' ' || c == '\t');
            let iter_text = after_in.trim();
            *pos += 1;
            let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
            let body = if next_indent > indent {
                parse_block(lines, pos, next_indent)
            } else {
                Vec::new()
            };
            let mut orelse = Vec::new();
            if *pos < lines.len()
                && lines[*pos].indent == indent
                && lines[*pos].text == "else:"
            {
                *pos += 1;
                let else_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
                if else_indent > indent {
                    orelse = parse_block(lines, pos, else_indent);
                }
            }
            let target = parse_expr_text(target_text, lineno);
            let iter = parse_expr_text(iter_text, lineno);
            if is_async {
                return Some(Stmt::AsyncFor {
                    line: lineno,
                    target,
                    iter,
                    body,
                    orelse,
                });
            }
            return Some(Stmt::For {
                line: lineno,
                target,
                iter,
                body,
                orelse,
            });
        }
    }
    if text.starts_with("while ") && text.ends_with(':') {
        let test_text = text["while ".len()..text.len() - 1].trim();
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        let body = if next_indent > indent {
            parse_block(lines, pos, next_indent)
        } else {
            Vec::new()
        };
        let mut orelse = Vec::new();
        if *pos < lines.len()
            && lines[*pos].indent == indent
            && lines[*pos].text == "else:"
        {
            *pos += 1;
            let else_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
            if else_indent > indent {
                orelse = parse_block(lines, pos, else_indent);
            }
        }
        return Some(Stmt::While {
            line: lineno,
            test: parse_expr_text(test_text, lineno),
            body,
            orelse,
        });
    }
    if text.starts_with("if ") && text.ends_with(':') {
        let test_text = text["if ".len()..text.len() - 1].trim();
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        let body = if next_indent > indent {
            parse_block(lines, pos, next_indent)
        } else {
            Vec::new()
        };
        let mut orelse = Vec::new();
        if *pos < lines.len() && lines[*pos].indent == indent {
            let next_text = lines[*pos].text.clone();
            if next_text == "else:" {
                *pos += 1;
                let else_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
                if else_indent > indent {
                    orelse = parse_block(lines, pos, else_indent);
                }
            } else if next_text.starts_with("elif ") && next_text.ends_with(':') {
                let elif_text = next_text.clone();
                let elif_lineno = lines[*pos].lineno;
                *pos += 1;
                let elif_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
                let elif_body = if elif_indent > indent {
                    parse_block(lines, pos, elif_indent)
                } else {
                    Vec::new()
                };
                let mut elif_orelse = Vec::new();
                if *pos < lines.len() && lines[*pos].indent == indent {
                    let after = lines[*pos].text.clone();
                    if after == "else:" {
                        *pos += 1;
                        let else_indent =
                            body_indent(lines, *pos).unwrap_or(indent + 4);
                        if else_indent > indent {
                            elif_orelse = parse_block(lines, pos, else_indent);
                        }
                    } else if after.starts_with("elif ") {
                        let nested = parse_compound(lines, pos, indent);
                        if let Some(stmt) = nested {
                            elif_orelse = vec![stmt];
                        }
                    }
                }
                let elif_test = elif_text["elif ".len()..elif_text.len() - 1].trim();
                orelse = vec![Stmt::If {
                    line: elif_lineno,
                    test: parse_expr_text(elif_test, elif_lineno),
                    body: elif_body,
                    orelse: elif_orelse,
                }];
            }
        }
        return Some(Stmt::If {
            line: lineno,
            test: parse_expr_text(test_text, lineno),
            body,
            orelse,
        });
    }
    if (text == "try:" || text == "try*:") && text.ends_with(':') {
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        let body = if next_indent > indent {
            parse_block(lines, pos, next_indent)
        } else {
            Vec::new()
        };
        let mut handlers = Vec::new();
        let mut orelse = Vec::new();
        let mut finalbody = Vec::new();
        while *pos < lines.len() && lines[*pos].indent == indent {
            let clause = lines[*pos].text.clone();
            if clause.starts_with("except") {
                let bound = parse_except_as(&clause);
                *pos += 1;
                let handler_indent =
                    body_indent(lines, *pos).unwrap_or(indent + 4);
                let handler_body = if handler_indent > indent {
                    parse_block(lines, pos, handler_indent)
                } else {
                    Vec::new()
                };
                handlers.push(ExceptHandler {
                    bound,
                    body: handler_body,
                });
            } else if clause == "else:" {
                *pos += 1;
                let else_indent =
                    body_indent(lines, *pos).unwrap_or(indent + 4);
                if else_indent > indent {
                    orelse = parse_block(lines, pos, else_indent);
                }
            } else if clause == "finally:" || clause.starts_with("finally:") {
                *pos += 1;
                let fin_indent =
                    body_indent(lines, *pos).unwrap_or(indent + 4);
                if fin_indent > indent {
                    finalbody = parse_block(lines, pos, fin_indent);
                }
            } else {
                break;
            }
        }
        return Some(Stmt::Try {
            line: lineno,
            body,
            handlers,
            orelse,
            finalbody,
        });
    }
    if (text.starts_with("with ") || text.starts_with("async with ")) && text.ends_with(':') {
        let bound = parse_with_as(&text);
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        let body = if next_indent > indent {
            parse_block(lines, pos, next_indent)
        } else {
            Vec::new()
        };
        return Some(Stmt::With {
            line: lineno,
            bound,
            body,
        });
    }
    if text.ends_with(':') {
        *pos += 1;
        let next_indent = body_indent(lines, *pos).unwrap_or(indent + 4);
        let body = if next_indent > indent {
            parse_block(lines, pos, next_indent)
        } else {
            Vec::new()
        };
        return Some(Stmt::Generic {
            line: lineno,
            body,
            orelse: Vec::new(),
        });
    }
    None
}

fn find_for_in(header: &str) -> Option<usize> {
    let items: Vec<(usize, char)> = header.char_indices().collect();
    let mut depth = 0usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < items.len() {
        let (_, c) = items[i];
        if c == '\\' {
            i += 2;
            continue;
        }
        if !in_single && !in_double {
            match c {
                '\'' => in_single = true,
                '"' => in_double = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    if depth > 0 {
                        depth -= 1;
                    }
                }
                _ => {}
            }
            if depth == 0 && (c == ' ' || c == '\t') {
                let mut j = i + 1;
                while j < items.len() && (items[j].1 == ' ' || items[j].1 == '\t') {
                    j += 1;
                }
                if j + 1 < items.len() && items[j].1 == 'i' && items[j + 1].1 == 'n' {
                    let after = j + 2;
                    let after_ok = if after >= items.len() {
                        true
                    } else {
                        let ch = items[after].1;
                        ch == ' ' || ch == '\t'
                    };
                    if after_ok {
                        return Some(items[j].0);
                    }
                }
            }
        } else if in_single && c == '\'' {
            in_single = false;
        } else if in_double && c == '"' {
            in_double = false;
        }
        i += 1;
    }
    None
}

fn parse_except_as(clause: &str) -> Option<String> {
    let text = clause.trim_end_matches(':').trim();
    if let Some(idx) = text.find(" as ") {
        let name = text[idx + 4..].trim().to_string();
        if is_valid_name(&name) {
            return Some(name);
        }
    }
    None
}

fn parse_with_as(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let header = text.trim_end_matches(':').trim();
    let body = if header.starts_with("async with ") {
        header["async with ".len()..].trim()
    } else if header.starts_with("with ") {
        header["with ".len()..].trim()
    } else {
        return out;
    };
    for part in body.split(',') {
        let piece = part.trim();
        if let Some(idx) = piece.find(" as ") {
            let name = piece[idx + 4..].trim().to_string();
            if is_valid_name(&name) {
                out.push(name);
            }
        }
    }
    out
}

fn parse_module(source: &str) -> Vec<Stmt> {
    let lines = collect_lines(source);
    let mut pos = 0usize;
    parse_block(&lines, &mut pos, 0)
}

#[derive(Debug, Clone)]
struct ScopeInfo {
    imports: HashMap<String, String>,
    others: HashSet<String>,
}

fn scope_resolve(scopes: &[ScopeInfo], from: usize, name: &str) -> Option<String> {
    let scope = &scopes[from];
    if scope.others.contains(name) {
        return None;
    }
    if let Some(target) = scope.imports.get(name) {
        return Some(target.clone());
    }
    None
}

fn dotted(expr: &Expr) -> String {
    match expr {
        Expr::Name(id) => id.clone(),
        Expr::Attr(value, attr) => {
            let mut parts = vec![attr.clone()];
            let mut cur = value.as_ref();
            loop {
                match cur {
                    Expr::Attr(inner, name) => {
                        parts.push(name.clone());
                        cur = inner.as_ref();
                    }
                    _ => break,
                }
            }
            match cur {
                Expr::Name(id) => {
                    parts.push(id.clone());
                    parts.reverse();
                    parts.join(".")
                }
                Expr::Call(call) => {
                    let inner = dotted(&call.func);
                    if inner.is_empty() {
                        String::new()
                    } else {
                        parts.reverse();
                        let mut out = format!("{}()", inner);
                        for part in parts {
                            out.push('.');
                            out.push_str(&part);
                        }
                        out
                    }
                }
                _ => String::new(),
            }
        }
        Expr::Call(call) => {
            let inner = dotted(&call.func);
            if inner.is_empty() {
                String::new()
            } else {
                format!("{}()", inner)
            }
        }
        _ => String::new(),
    }
}

fn call_name(call: &CallNode) -> String {
    dotted(&call.func)
}

fn canonical_call_name(
    call: &CallNode,
    scopes: &[ScopeInfo],
    scope_idx: usize,
) -> String {
    let original = call_name(call);
    let root = root_name(&call.func);
    if let Some(root_name) = root {
        if let Some(target) = scope_resolve(scopes, scope_idx, &root_name) {
            if target.contains('.') {
                let rest = original[root_name.len()..].to_string();
                if rest.is_empty() {
                    return target;
                }
                if rest.starts_with('.') || rest.starts_with("()") {
                    let mut out = target;
                    out.push_str(&rest);
                    return out;
                }
                return target;
            }
            if original == root_name {
                return target;
            }
            if original.starts_with(&format!("{}.", root_name))
                || original.starts_with(&format!("{}()", root_name))
            {
                let mut out = target;
                out.push_str(&original[root_name.len()..]);
                return out;
            }
            return original;
        }
    }
    original
}

fn root_name(expr: &Expr) -> Option<String> {
    let mut cur = expr;
    loop {
        match cur {
            Expr::Name(id) => return Some(id.clone()),
            Expr::Attr(value, _) => cur = value.as_ref(),
            Expr::Call(call) => cur = call.func.as_ref(),
            Expr::Subscript(value, _) => cur = value.as_ref(),
            Expr::Await(inner) => cur = inner.as_ref(),
            _ => return None,
        }
    }
}

fn is_duration(expr: &Expr) -> bool {
    match expr {
        Expr::BinOp(left, _, right) => is_duration(left) && is_duration(right),
        Expr::UnaryOp(_, inner) => is_duration(inner),
        Expr::Attr(_, _) => {
            let name = dotted(expr);
            !name.is_empty() && !name.contains("()")
        }
        Expr::Const(_) => true,
        Expr::Name(_) => true,
        _ => false,
    }
}

fn is_clock_value(expr: &Expr, clocks: &HashSet<String>) -> bool {
    match expr {
        Expr::BinOp(left, kind, right) => {
            if !matches!(kind, BinOpKind::Add | BinOpKind::Sub) {
                return false;
            }
            let left_clock = is_clock_value(left, clocks);
            let right_clock = is_clock_value(right, clocks);
            (left_clock || right_clock)
                && (left_clock || is_duration(left))
                && (right_clock || is_duration(right))
        }
        Expr::Name(id) => clocks.contains(id),
        Expr::Call(call) => {
            let name = dotted(&call.func);
            if CLOCKS.contains(&name.as_str())
                || name.ends_with("loop().time")
                || name.ends_with("loop.time")
            {
                return true;
            }
            false
        }
        _ => false,
    }
}

fn delay_arg<'a>(call: &'a CallNode, names: &[&str]) -> Option<&'a Expr> {
    if !call.args.is_empty() {
        return Some(&call.args[0]);
    }
    for keyword in &call.keywords {
        if let Some(arg) = &keyword.arg {
            if names.contains(&arg.as_str()) {
                return Some(&keyword.value);
            }
        }
    }
    None
}

fn is_zero(expr_opt: Option<&Expr>) -> bool {
    match expr_opt {
        Some(Expr::Const(ConstVal::Int(0))) => true,
        Some(Expr::Const(ConstVal::Float(v))) if *v == 0.0 => true,
        _ => false,
    }
}

fn expr_reads_clock(expr: &Expr, clocks: &HashSet<String>) -> bool {
    match expr {
        Expr::Name(id) => clocks.contains(id),
        Expr::Const(_) => false,
        Expr::Attr(value, _) => expr_reads_clock(value, clocks),
        Expr::Call(call) => {
            let name = dotted(&call.func);
            if CLOCKS.contains(&name.as_str())
                || name.ends_with("loop().time")
                || name.ends_with("loop.time")
            {
                return true;
            }
            if expr_reads_clock(&call.func, clocks) {
                return true;
            }
            for arg in &call.args {
                if expr_reads_clock(arg, clocks) {
                    return true;
                }
            }
            for keyword in &call.keywords {
                if expr_reads_clock(&keyword.value, clocks) {
                    return true;
                }
            }
            false
        }
        Expr::BinOp(left, _, right) => {
            expr_reads_clock(left, clocks) || expr_reads_clock(right, clocks)
        }
        Expr::UnaryOp(_, inner) => expr_reads_clock(inner, clocks),
        Expr::BoolOp(_, parts) => parts.iter().any(|p| expr_reads_clock(p, clocks)),
        Expr::Compare(left, _, rights) => {
            if expr_reads_clock(left, clocks) {
                return true;
            }
            rights.iter().any(|r| expr_reads_clock(r, clocks))
        }
        Expr::Subscript(value, slice) => {
            expr_reads_clock(value, clocks) || expr_reads_clock(slice, clocks)
        }
        Expr::Dict(items) => items.iter().any(|(key, value)| {
            expr_reads_clock(key, clocks) || expr_reads_clock(value, clocks)
        }),
        Expr::List(items) | Expr::Tuple(items) => {
            items.iter().any(|item| expr_reads_clock(item, clocks))
        }
        Expr::Await(inner) => expr_reads_clock(inner, clocks),
        Expr::JoinedStr(parts) => parts.iter().any(|p| expr_reads_clock(p, clocks)),
        Expr::Opaque => false,
    }
}

fn stmt_reads_clock(stmt: &Stmt, clocks: &HashSet<String>) -> bool {
    match stmt {
        Stmt::FuncDef { .. } | Stmt::AsyncFuncDef { .. } | Stmt::ClassDef { .. } => false,
        Stmt::Import { .. } => false,
        Stmt::ImportFrom { .. } => false,
        Stmt::Assign { value, .. } => expr_reads_clock(value, clocks),
        Stmt::AugAssign { value, .. } => expr_reads_clock(value, clocks),
        Stmt::AnnAssign { value, .. } => match value {
            Some(v) => expr_reads_clock(v, clocks),
            None => false,
        },
        Stmt::ExprStmt { expr, .. } => expr_reads_clock(expr, clocks),
        Stmt::For { target, iter, .. } => {
            expr_reads_clock(target, clocks) || expr_reads_clock(iter, clocks)
        }
        Stmt::AsyncFor { target, iter, .. } => {
            expr_reads_clock(target, clocks) || expr_reads_clock(iter, clocks)
        }
        Stmt::While { test, .. } => expr_reads_clock(test, clocks),
        Stmt::If { test, .. } => expr_reads_clock(test, clocks),
        Stmt::Try { body, .. } => body.iter().any(|s| stmt_reads_clock(s, clocks)),
        Stmt::With { .. } => false,
        Stmt::Return { value, .. } => match value {
            Some(v) => expr_reads_clock(v, clocks),
            None => false,
        },
        Stmt::Break { .. } | Stmt::Continue { .. } | Stmt::Pass { .. } => false,
        Stmt::Assert { test, .. } => expr_reads_clock(test, clocks),
        Stmt::Generic { body, .. } => body.iter().any(|s| stmt_reads_clock(s, clocks)),
    }
}

fn clock_only(expr: &Expr, clocks: &HashSet<String>) -> bool {
    if !expr_reads_clock(expr, clocks) {
        return false;
    }
    let mut stack = vec![expr];
    while let Some(node) = stack.pop() {
        match node {
            Expr::Call(call) => {
                let name = dotted(&call.func);
                if CLOCKS.contains(&name.as_str())
                    || name.ends_with("loop().time")
                    || name.ends_with("loop.time")
                {
                    continue;
                }
                return false;
            }
            Expr::Await(_) => return false,
            Expr::Name(_) | Expr::Const(_) => {}
            Expr::Attr(value, _) => stack.push(value),
            Expr::BinOp(left, _, right) => {
                stack.push(left);
                stack.push(right);
            }
            Expr::UnaryOp(_, inner) => stack.push(inner),
            Expr::BoolOp(_, parts) => {
                for part in parts {
                    stack.push(part);
                }
            }
            Expr::Compare(left, _, rights) => {
                stack.push(left);
                for right in rights {
                    stack.push(right);
                }
            }
            Expr::Subscript(value, slice) => {
                stack.push(value);
                stack.push(slice);
            }
            Expr::Dict(items) => {
                for (key, value) in items {
                    stack.push(key);
                    stack.push(value);
                }
            }
            Expr::List(items) | Expr::Tuple(items) => {
                for item in items {
                    stack.push(item);
                }
            }
            Expr::JoinedStr(parts) => {
                for part in parts {
                    stack.push(part);
                }
            }
            Expr::Opaque => {}
        }
    }
    true
}

fn turns_on_condition(expr: &Expr, value: bool, clocks: &HashSet<String>) -> bool {
    match expr {
        Expr::UnaryOp(UnaryKind::Not, inner) => {
            turns_on_condition(inner, !value, clocks)
        }
        Expr::BoolOp(kind, parts) => {
            let results: Vec<bool> = parts
                .iter()
                .map(|p| turns_on_condition(p, value, clocks))
                .collect();
            let is_or = matches!(kind, BoolOpKind::Or);
            if is_or == value {
                results.iter().any(|r| *r)
            } else {
                results.iter().all(|r| *r)
            }
        }
        Expr::Const(_) => false,
        _ => !clock_only(expr, clocks),
    }
}

fn stmt_blocks(stmt: &Stmt) -> Vec<&Vec<Stmt>> {
    match stmt {
        Stmt::If { body, orelse, .. } => vec![body, orelse],
        Stmt::For { body, orelse, .. } => vec![body, orelse],
        Stmt::AsyncFor { body, orelse, .. } => vec![body, orelse],
        Stmt::While { body, orelse, .. } => vec![body, orelse],
        Stmt::Try {
            body,
            orelse,
            finalbody,
            handlers,
            ..
        } => {
            let mut out = vec![body, orelse, finalbody];
            for handler in handlers {
                out.push(&handler.body);
            }
            out
        }
        Stmt::With { body, .. } => vec![body],
        Stmt::Generic { body, orelse, .. } => vec![body, orelse],
        _ => Vec::new(),
    }
}

fn stmt_line(stmt: &Stmt) -> usize {
    match stmt {
        Stmt::Import { line, .. }
        | Stmt::ImportFrom { line, .. }
        | Stmt::Assign { line, .. }
        | Stmt::AugAssign { line, .. }
        | Stmt::AnnAssign { line, .. }
        | Stmt::ExprStmt { line, .. }
        | Stmt::FuncDef { line, .. }
        | Stmt::AsyncFuncDef { line, .. }
        | Stmt::ClassDef { line, .. }
        | Stmt::For { line, .. }
        | Stmt::AsyncFor { line, .. }
        | Stmt::While { line, .. }
        | Stmt::If { line, .. }
        | Stmt::Try { line, .. }
        | Stmt::With { line, .. }
        | Stmt::Return { line, .. }
        | Stmt::Break { line }
        | Stmt::Continue { line }
        | Stmt::Pass { line }
        | Stmt::Assert { line, .. }
        | Stmt::Generic { line, .. } => *line,
    }
}

fn exits_on_condition(
    body: &[Stmt],
    clocks: &HashSet<String>,
    conditioned: bool,
    own: bool,
) -> bool {
    for stmt in body {
        match stmt {
            Stmt::Return { .. } => {
                if conditioned {
                    return true;
                }
            }
            Stmt::Break { .. } => {
                if own && conditioned {
                    return true;
                }
            }
            Stmt::If { test, body, orelse, .. } => {
                let branches = [(body, true), (orelse, false)];
                for (block, taken) in branches {
                    let next = conditioned
                        || turns_on_condition(test, taken, clocks);
                    if exits_on_condition(block, clocks, next, own) {
                        return true;
                    }
                }
            }
            Stmt::For { body, orelse, .. } | Stmt::AsyncFor { body, orelse, .. } => {
                if exits_on_condition(body, clocks, conditioned, false)
                    || exits_on_condition(orelse, clocks, conditioned, own)
                {
                    return true;
                }
            }
            Stmt::While { body, orelse, .. } => {
                if exits_on_condition(body, clocks, conditioned, false)
                    || exits_on_condition(orelse, clocks, conditioned, own)
                {
                    return true;
                }
            }
            Stmt::Try {
                body: try_body,
                handlers,
                orelse,
                finalbody,
                ..
            } => {
                if !handlers.is_empty() {
                    let mut probes = false;
                    for part in try_body {
                        if stmt_has_nonsleep_call(part) {
                            probes = true;
                            break;
                        }
                    }
                    if exits_on_condition(
                        try_body,
                        clocks,
                        conditioned || probes,
                        own,
                    ) {
                        return true;
                    }
                    let mut extra: Vec<&Vec<Stmt>> = vec![orelse, finalbody];
                    for handler in handlers {
                        extra.push(&handler.body);
                    }
                    for block in extra {
                        if exits_on_condition(block, clocks, conditioned, own) {
                            return true;
                        }
                    }
                } else {
                    for block in stmt_blocks(stmt) {
                        if exits_on_condition(block, clocks, conditioned, own) {
                            return true;
                        }
                    }
                }
            }
            Stmt::FuncDef { .. }
            | Stmt::AsyncFuncDef { .. }
            | Stmt::ClassDef { .. } => {}
            _ => {
                for block in stmt_blocks(stmt) {
                    if exits_on_condition(block, clocks, conditioned, own) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn stmt_has_nonsleep_call(stmt: &Stmt) -> bool {
    let mut calls = Vec::new();
    collect_calls_in_stmt(stmt, &mut calls);
    for call in calls {
        let resolved = dotted(&call.func);
        if sleep_delay_keywords(&resolved).is_none() {
            return true;
        }
    }
    false
}

fn collect_calls_in_stmt(stmt: &Stmt, out: &mut Vec<CallNode>) {
    match stmt {
        Stmt::Assign { value, .. } => collect_calls_in_expr(value, out),
        Stmt::AugAssign { value, .. } => collect_calls_in_expr(value, out),
        Stmt::AnnAssign { value, .. } => {
            if let Some(v) = value {
                collect_calls_in_expr(v, out);
            }
        }
        Stmt::ExprStmt { expr, .. } => collect_calls_in_expr(expr, out),
        Stmt::Return { value, .. } => {
            if let Some(v) = value {
                collect_calls_in_expr(v, out);
            }
        }
        Stmt::Assert { test, .. } => collect_calls_in_expr(test, out),
        _ => {}
    }
}

fn collect_calls_in_expr(expr: &Expr, out: &mut Vec<CallNode>) {
    match expr {
        Expr::Call(call) => {
            out.push(call.clone());
            collect_calls_in_expr(&call.func, out);
            for arg in &call.args {
                collect_calls_in_expr(arg, out);
            }
            for keyword in &call.keywords {
                collect_calls_in_expr(&keyword.value, out);
            }
        }
        Expr::Attr(value, _) => collect_calls_in_expr(value, out),
        Expr::BinOp(left, _, right) => {
            collect_calls_in_expr(left, out);
            collect_calls_in_expr(right, out);
        }
        Expr::UnaryOp(_, inner) => collect_calls_in_expr(inner, out),
        Expr::BoolOp(_, parts) => {
            for part in parts {
                collect_calls_in_expr(part, out);
            }
        }
        Expr::Compare(left, _, rights) => {
            collect_calls_in_expr(left, out);
            for right in rights {
                collect_calls_in_expr(right, out);
            }
        }
        Expr::Subscript(value, slice) => {
            collect_calls_in_expr(value, out);
            collect_calls_in_expr(slice, out);
        }
        Expr::Dict(items) => {
            for (key, value) in items {
                collect_calls_in_expr(key, out);
                collect_calls_in_expr(value, out);
            }
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for item in items {
                collect_calls_in_expr(item, out);
            }
        }
        Expr::Await(inner) => collect_calls_in_expr(inner, out),
        Expr::JoinedStr(parts) => {
            for part in parts {
                collect_calls_in_expr(part, out);
            }
        }
        Expr::Name(_) | Expr::Const(_) | Expr::Opaque => {}
    }
}

fn collect_store_names_in_expr(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Name(id) => out.push(id.clone()),
        Expr::Tuple(items) | Expr::List(items) => {
            for item in items {
                collect_store_names_in_expr(item, out);
            }
        }
        Expr::Subscript(value, _) => {
            let _ = value;
        }
        Expr::Attr(_, _) => {}
        _ => {}
    }
}

fn scope_store_names(body: &[Stmt], out: &mut Vec<(String, Option<Expr>)>) {
    for stmt in body {
        match stmt {
            Stmt::Assign { targets, value, .. } => {
                for target in targets {
                    match target {
                        Expr::Name(id) => {
                            out.push((id.clone(), Some(value.clone())));
                        }
                        Expr::Tuple(_) | Expr::List(_) => {
                            let mut names = Vec::new();
                            collect_store_names_in_expr(target, &mut names);
                            for name in names {
                                out.push((name, None));
                            }
                        }
                        _ => {}
                    }
                }
                scope_expr_names(value, out);
            }
            Stmt::AnnAssign { target, value, .. } => {
                if let Expr::Name(id) = target {
                    out.push((id.clone(), value.clone()));
                }
            }
            Stmt::AugAssign { .. } => {}
            Stmt::For { target, iter, body, orelse, .. } => {
                let mut names = Vec::new();
                collect_store_names_in_expr(target, &mut names);
                for name in names {
                    out.push((name, None));
                }
                scope_expr_names(iter, out);
                scope_store_names(body, out);
                scope_store_names(orelse, out);
            }
            Stmt::AsyncFor {
                target, iter, body, orelse, ..
            } => {
                let mut names = Vec::new();
                collect_store_names_in_expr(target, &mut names);
                for name in names {
                    out.push((name, None));
                }
                scope_expr_names(iter, out);
                scope_store_names(body, out);
                scope_store_names(orelse, out);
            }
            Stmt::While { test, body, orelse, .. } => {
                scope_expr_names(test, out);
                scope_store_names(body, out);
                scope_store_names(orelse, out);
            }
            Stmt::If { test, body, orelse, .. } => {
                scope_expr_names(test, out);
                scope_store_names(body, out);
                scope_store_names(orelse, out);
            }
            Stmt::Try {
                body, handlers, orelse, finalbody, ..
            } => {
                scope_store_names(body, out);
                for handler in handlers {
                    if let Some(bound) = &handler.bound {
                        out.push((bound.clone(), None));
                    }
                    scope_store_names(&handler.body, out);
                }
                scope_store_names(orelse, out);
                scope_store_names(finalbody, out);
            }
            Stmt::With { bound, body, .. } => {
                for name in bound {
                    out.push((name.clone(), None));
                }
                scope_store_names(body, out);
            }
            Stmt::ExprStmt { expr, .. } => scope_expr_names(expr, out),
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    scope_expr_names(v, out);
                }
            }
            Stmt::Assert { test, .. } => scope_expr_names(test, out),
            Stmt::Generic { body, orelse, .. } => {
                scope_store_names(body, out);
                scope_store_names(orelse, out);
            }
            Stmt::FuncDef { .. }
            | Stmt::AsyncFuncDef { .. }
            | Stmt::ClassDef { .. }
            | Stmt::Import { .. }
            | Stmt::ImportFrom { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. }
            | Stmt::Pass { .. } => {}
        }
    }
}

fn scope_expr_names(expr: &Expr, out: &mut Vec<(String, Option<Expr>)>) {
    match expr {
        Expr::Call(call) => {
            scope_expr_names(&call.func, out);
            for arg in &call.args {
                scope_expr_names(arg, out);
            }
            for keyword in &call.keywords {
                scope_expr_names(&keyword.value, out);
            }
        }
        Expr::BinOp(left, _, right) => {
            scope_expr_names(left, out);
            scope_expr_names(right, out);
        }
        Expr::UnaryOp(_, inner) => scope_expr_names(inner, out),
        Expr::BoolOp(_, parts) => {
            for part in parts {
                scope_expr_names(part, out);
            }
        }
        Expr::Compare(left, _, rights) => {
            scope_expr_names(left, out);
            for right in rights {
                scope_expr_names(right, out);
            }
        }
        Expr::Subscript(value, slice) => {
            scope_expr_names(value, out);
            scope_expr_names(slice, out);
        }
        Expr::Dict(items) => {
            for (key, value) in items {
                scope_expr_names(key, out);
                scope_expr_names(value, out);
            }
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for item in items {
                scope_expr_names(item, out);
            }
        }
        Expr::Await(inner) => scope_expr_names(inner, out),
        Expr::JoinedStr(parts) => {
            for part in parts {
                scope_expr_names(part, out);
            }
        }
        Expr::Attr(value, _) => scope_expr_names(value, out),
        Expr::Name(_) | Expr::Const(_) | Expr::Opaque => {}
    }
}

fn clock_names_for_scope(args: &[String], body: &[Stmt]) -> HashSet<String> {
    let mut values: HashMap<String, Vec<Option<Expr>>> = HashMap::new();
    for arg in args {
        values.entry(arg.clone()).or_default().push(None);
    }
    let mut bindings: Vec<(String, Option<Expr>)> = Vec::new();
    scope_store_names(body, &mut bindings);
    let mut augmented: HashSet<String> = HashSet::new();
    collect_augmented(body, &mut augmented);
    for (name, value) in bindings {
        if augmented.contains(&name) {
            continue;
        }
        values.entry(name).or_default().push(value);
    }
    let mut clocks: HashSet<String> = HashSet::new();
    loop {
        let mut grown = HashSet::new();
        for (name, found) in &values {
            if found.is_empty() {
                continue;
            }
            let all_ok = found.iter().all(|entry| match entry {
                Some(Expr::Const(_)) => true,
                Some(other) => is_clock_value(other, &clocks),
                None => false,
            });
            let all_const = found.iter().all(|entry| {
                matches!(entry, Some(Expr::Const(_)))
            });
            if all_ok && !all_const {
                grown.insert(name.clone());
            }
        }
        if grown == clocks {
            return clocks;
        }
        clocks = grown;
    }
}

fn collect_augmented(body: &[Stmt], out: &mut HashSet<String>) {
    for stmt in body {
        match stmt {
            Stmt::AugAssign { target, .. } => {
                if let Expr::Name(id) = target {
                    out.insert(id.clone());
                }
            }
            Stmt::For { body, orelse, .. } | Stmt::AsyncFor { body, orelse, .. } => {
                collect_augmented(body, out);
                collect_augmented(orelse, out);
            }
            Stmt::While { body, orelse, .. } => {
                collect_augmented(body, out);
                collect_augmented(orelse, out);
            }
            Stmt::If { body, orelse, .. } => {
                collect_augmented(body, out);
                collect_augmented(orelse, out);
            }
            Stmt::Try {
                body, handlers, orelse, finalbody, ..
            } => {
                collect_augmented(body, out);
                for handler in handlers {
                    collect_augmented(&handler.body, out);
                }
                collect_augmented(orelse, out);
                collect_augmented(finalbody, out);
            }
            Stmt::With { body, .. } => collect_augmented(body, out),
            Stmt::Generic { body, orelse, .. } => {
                collect_augmented(body, out);
                collect_augmented(orelse, out);
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone)]
enum LoopRef {
    For { iter: Expr, body: Vec<Stmt> },
    While { test: Expr, body: Vec<Stmt> },
}

fn deadline_poll(loop_ref: &LoopRef, clocks: &HashSet<String>) -> bool {
    match loop_ref {
        LoopRef::For { iter, body } => {
            let bounded = match iter {
                Expr::Call(call) => {
                    let name = dotted(&call.func);
                    name == "range"
                }
                _ => false,
            };
            bounded && exits_on_condition(body, clocks, false, true)
        }
        LoopRef::While { test, body } => {
            let mut clock = expr_reads_clock(test, clocks);
            if !clock {
                for stmt in body {
                    if stmt_reads_clock(stmt, clocks) {
                        clock = true;
                        break;
                    }
                }
            }
            clock
                && (turns_on_condition(test, false, clocks)
                    || exits_on_condition(body, clocks, false, true))
        }
    }
}

struct SleepHit {
    call: CallNode,
    enclosing_loop: Option<LoopRef>,
    scope_args: Vec<String>,
    scope_body: Vec<Stmt>,
}

fn collect_sleep_hits(
    stmts: &[Stmt],
    enclosing_loop: Option<LoopRef>,
    scope_args: Vec<String>,
    scope_body: Vec<Stmt>,
    out: &mut Vec<SleepHit>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::FuncDef { args, body, .. } => {
                collect_sleep_hits(body, None, args.clone(), body.clone(), out);
            }
            Stmt::AsyncFuncDef { args, body, .. } => {
                collect_sleep_hits(body, None, args.clone(), body.clone(), out);
            }
            Stmt::ClassDef { body, .. } => {
                collect_sleep_hits(body, None, Vec::new(), body.clone(), out);
            }
            Stmt::For {
                target, iter, body, orelse, ..
            } => {
                collect_calls_in_expr(target, &mut Vec::new());
                collect_expr_hits(
                    iter,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
                let loop_ref = LoopRef::For {
                    iter: iter.clone(),
                    body: body.clone(),
                };
                collect_sleep_hits(
                    body,
                    Some(loop_ref),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                collect_sleep_hits(
                    orelse,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::AsyncFor {
                target, iter, body, orelse, ..
            } => {
                let _ = target;
                collect_expr_hits(
                    iter,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
                let loop_ref = LoopRef::For {
                    iter: iter.clone(),
                    body: body.clone(),
                };
                collect_sleep_hits(
                    body,
                    Some(loop_ref),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                collect_sleep_hits(
                    orelse,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::While { test, body, orelse, .. } => {
                collect_expr_hits(
                    test,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
                let loop_ref = LoopRef::While {
                    test: test.clone(),
                    body: body.clone(),
                };
                collect_sleep_hits(
                    body,
                    Some(loop_ref),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                collect_sleep_hits(
                    orelse,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::If { test, body, orelse, .. } => {
                collect_expr_hits(
                    test,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
                collect_sleep_hits(
                    body,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                collect_sleep_hits(
                    orelse,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::Try {
                body, handlers, orelse, finalbody, ..
            } => {
                collect_sleep_hits(
                    body,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                for handler in handlers {
                    collect_sleep_hits(
                        &handler.body,
                        enclosing_loop.clone(),
                        scope_args.clone(),
                        scope_body.clone(),
                        out,
                    );
                }
                collect_sleep_hits(
                    orelse,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                collect_sleep_hits(
                    finalbody,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::With { body, .. } => {
                collect_sleep_hits(
                    body,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::Generic { body, orelse, .. } => {
                collect_sleep_hits(
                    body,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
                collect_sleep_hits(
                    orelse,
                    enclosing_loop.clone(),
                    scope_args.clone(),
                    scope_body.clone(),
                    out,
                );
            }
            Stmt::Assign { value, .. } => {
                collect_expr_hits(
                    value,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
            }
            Stmt::AugAssign { value, .. } => {
                collect_expr_hits(
                    value,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
            }
            Stmt::AnnAssign { value, .. } => {
                if let Some(v) = value {
                    collect_expr_hits(
                        v,
                        &enclosing_loop,
                        &scope_args,
                        &scope_body,
                        out,
                    );
                }
            }
            Stmt::ExprStmt { expr, .. } => {
                collect_expr_hits(
                    expr,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
            }
            Stmt::Return { value, .. } => {
                if let Some(v) = value {
                    collect_expr_hits(
                        v,
                        &enclosing_loop,
                        &scope_args,
                        &scope_body,
                        out,
                    );
                }
            }
            Stmt::Assert { test, .. } => {
                collect_expr_hits(
                    test,
                    &enclosing_loop,
                    &scope_args,
                    &scope_body,
                    out,
                );
            }
            Stmt::Import { .. }
            | Stmt::ImportFrom { .. }
            | Stmt::Break { .. }
            | Stmt::Continue { .. }
            | Stmt::Pass { .. } => {}
        }
    }
}

fn collect_expr_hits(
    expr: &Expr,
    enclosing_loop: &Option<LoopRef>,
    scope_args: &[String],
    scope_body: &[Stmt],
    out: &mut Vec<SleepHit>,
) {
    match expr {
        Expr::Call(call) => {
            out.push(SleepHit {
                call: call.clone(),
                enclosing_loop: enclosing_loop.clone(),
                scope_args: scope_args.to_vec(),
                scope_body: scope_body.to_vec(),
            });
            collect_expr_hits(
                &call.func,
                enclosing_loop,
                scope_args,
                scope_body,
                out,
            );
            for arg in &call.args {
                collect_expr_hits(arg, enclosing_loop, scope_args, scope_body, out);
            }
            for keyword in &call.keywords {
                collect_expr_hits(
                    &keyword.value,
                    enclosing_loop,
                    scope_args,
                    scope_body,
                    out,
                );
            }
        }
        Expr::Attr(value, _) => {
            collect_expr_hits(value, enclosing_loop, scope_args, scope_body, out);
        }
        Expr::BinOp(left, _, right) => {
            collect_expr_hits(left, enclosing_loop, scope_args, scope_body, out);
            collect_expr_hits(right, enclosing_loop, scope_args, scope_body, out);
        }
        Expr::UnaryOp(_, inner) => {
            collect_expr_hits(inner, enclosing_loop, scope_args, scope_body, out);
        }
        Expr::BoolOp(_, parts) => {
            for part in parts {
                collect_expr_hits(part, enclosing_loop, scope_args, scope_body, out);
            }
        }
        Expr::Compare(left, _, rights) => {
            collect_expr_hits(left, enclosing_loop, scope_args, scope_body, out);
            for right in rights {
                collect_expr_hits(right, enclosing_loop, scope_args, scope_body, out);
            }
        }
        Expr::Subscript(value, slice) => {
            collect_expr_hits(value, enclosing_loop, scope_args, scope_body, out);
            collect_expr_hits(slice, enclosing_loop, scope_args, scope_body, out);
        }
        Expr::Dict(items) => {
            for (key, value) in items {
                collect_expr_hits(key, enclosing_loop, scope_args, scope_body, out);
                collect_expr_hits(value, enclosing_loop, scope_args, scope_body, out);
            }
        }
        Expr::List(items) | Expr::Tuple(items) => {
            for item in items {
                collect_expr_hits(item, enclosing_loop, scope_args, scope_body, out);
            }
        }
        Expr::Await(inner) => {
            collect_expr_hits(inner, enclosing_loop, scope_args, scope_body, out);
        }
        Expr::JoinedStr(parts) => {
            for part in parts {
                collect_expr_hits(part, enclosing_loop, scope_args, scope_body, out);
            }
        }
        Expr::Name(_) | Expr::Const(_) | Expr::Opaque => {}
    }
}

fn build_scopes(stmts: &[Stmt]) -> Vec<ScopeInfo> {
    let mut scopes = vec![ScopeInfo {
        imports: HashMap::new(),
        others: HashSet::new(),
    }];
    collect_bindings(stmts, 0, &mut scopes);
    scopes
}

fn collect_bindings(stmts: &[Stmt], scope_idx: usize, scopes: &mut Vec<ScopeInfo>) {
    for stmt in stmts {
        match stmt {
            Stmt::Import { names, .. } => {
                for (full, alias) in names {
                    let top = full.split('.').next().unwrap_or(full);
                    let local = alias.clone().unwrap_or_else(|| top.to_string());
                    let target = alias
                        .as_ref()
                        .map(|_| full.clone())
                        .unwrap_or_else(|| top.to_string());
                    if scopes[scope_idx]
                        .imports
                        .get(&local)
                        .map(|existing| existing != &target)
                        .unwrap_or(false)
                    {
                        scopes[scope_idx].others.insert(local.clone());
                    }
                    scopes[scope_idx].imports.insert(local, target);
                }
            }
            Stmt::ImportFrom {
                module, level, names, ..
            } => {
                for (name, alias) in names {
                    if name == "*" {
                        continue;
                    }
                    let local = alias.clone().unwrap_or_else(|| name.clone());
                    let target = match module {
                        Some(module_name) => format!("{}.{}", module_name, name),
                        None => name.clone(),
                    };
                    let _ = level;
                    if scopes[scope_idx]
                        .imports
                        .get(&local)
                        .map(|existing| existing != &target)
                        .unwrap_or(false)
                    {
                        scopes[scope_idx].others.insert(local.clone());
                    }
                    scopes[scope_idx].imports.insert(local, target);
                }
            }
            Stmt::FuncDef { name, args, body, .. } => {
                scopes[scope_idx].others.insert(name.clone());
                let child = ScopeInfo {
                    imports: HashMap::new(),
                    others: args.iter().cloned().collect(),
                };
                scopes.push(child);
                let child_idx = scopes.len() - 1;
                collect_bindings(body, child_idx, scopes);
            }
            Stmt::AsyncFuncDef { name, args, body, .. } => {
                scopes[scope_idx].others.insert(name.clone());
                let child = ScopeInfo {
                    imports: HashMap::new(),
                    others: args.iter().cloned().collect(),
                };
                scopes.push(child);
                let child_idx = scopes.len() - 1;
                collect_bindings(body, child_idx, scopes);
            }
            Stmt::ClassDef { name, body, .. } => {
                scopes[scope_idx].others.insert(name.clone());
                let child = ScopeInfo {
                    imports: HashMap::new(),
                    others: HashSet::new(),
                };
                scopes.push(child);
                let child_idx = scopes.len() - 1;
                collect_bindings(body, child_idx, scopes);
            }
            Stmt::Assign { targets, .. } => {
                for target in targets {
                    let mut names = Vec::new();
                    collect_store_names_in_expr(target, &mut names);
                    if names.len() == 1 {
                        if let Expr::Name(id) = target {
                            let _ = id;
                        }
                    }
                    for name in names {
                        scopes[scope_idx].others.insert(name);
                    }
                }
                for target in targets {
                    if let Expr::Name(_) = target {
                    } else if matches!(target, Expr::Tuple(_) | Expr::List(_)) {
                    } else {
                        let _ = target;
                    }
                }
            }
            Stmt::AnnAssign { target, .. } => {
                if let Expr::Name(id) = target {
                    scopes[scope_idx].others.insert(id.clone());
                }
            }
            Stmt::AugAssign { .. } => {}
            Stmt::For { target, body, orelse, .. } => {
                let mut names = Vec::new();
                collect_store_names_in_expr(target, &mut names);
                for name in names {
                    scopes[scope_idx].others.insert(name);
                }
                collect_bindings(body, scope_idx, scopes);
                collect_bindings(orelse, scope_idx, scopes);
            }
            Stmt::AsyncFor { target, body, orelse, .. } => {
                let mut names = Vec::new();
                collect_store_names_in_expr(target, &mut names);
                for name in names {
                    scopes[scope_idx].others.insert(name);
                }
                collect_bindings(body, scope_idx, scopes);
                collect_bindings(orelse, scope_idx, scopes);
            }
            Stmt::While { body, orelse, .. } => {
                collect_bindings(body, scope_idx, scopes);
                collect_bindings(orelse, scope_idx, scopes);
            }
            Stmt::If { body, orelse, .. } => {
                collect_bindings(body, scope_idx, scopes);
                collect_bindings(orelse, scope_idx, scopes);
            }
            Stmt::Try {
                body, handlers, orelse, finalbody, ..
            } => {
                collect_bindings(body, scope_idx, scopes);
                for handler in handlers {
                    if let Some(bound) = &handler.bound {
                        scopes[scope_idx].others.insert(bound.clone());
                    }
                    collect_bindings(&handler.body, scope_idx, scopes);
                }
                collect_bindings(orelse, scope_idx, scopes);
                collect_bindings(finalbody, scope_idx, scopes);
            }
            Stmt::With { bound, body, .. } => {
                for name in bound {
                    scopes[scope_idx].others.insert(name.clone());
                }
                collect_bindings(body, scope_idx, scopes);
            }
            Stmt::Generic { body, orelse, .. } => {
                collect_bindings(body, scope_idx, scopes);
                collect_bindings(orelse, scope_idx, scopes);
            }
            _ => {}
        }
    }
}

/// Report 1-based line numbers of wall-clock sleeps.
///
/// A fixed delay counts however small it is (even sub-10 ms: a Windows
/// runner clock already breaks timestamp separation). `sleep(0)` yields and
/// does not count. `threading.Event().wait()` with no deadline hangs rather
/// than sleeps. The interval of a loop polling a condition under a deadline
/// or a `range(n)` bound does not count.
pub fn wall_clock_sleep(source: &str) -> Vec<usize> {
    let module = parse_module(source);
    let scopes = build_scopes(&module);
    let module_body = module.clone();
    let _ = module.iter().map(stmt_line).count();
    let mut hits: Vec<usize> = Vec::new();
    let mut sleep_hits: Vec<SleepHit> = Vec::new();
    collect_sleep_hits(&module, None, Vec::new(), module_body, &mut sleep_hits);
    for hit in sleep_hits {
        let canonical = canonical_call_name(&hit.call, &scopes, 0);
        let keywords = match sleep_delay_keywords(&canonical) {
            Some(names) => names,
            None => continue,
        };
        let delay = delay_arg(&hit.call, keywords);
        if canonical == "threading.Event().wait"
            && (delay.is_none()
                || matches!(
                    delay,
                    Some(Expr::Const(ConstVal::NoneVal))
                ))
        {
            continue;
        }
        if is_zero(delay) {
            continue;
        }
        if let Some(loop_ref) = &hit.enclosing_loop {
            let clocks = clock_names_for_scope(&hit.scope_args, &hit.scope_body);
            if deadline_poll(loop_ref, &clocks) {
                continue;
            }
        }
        hits.push(hit.call.line);
    }
    hits.sort_unstable();
    hits.dedup();
    hits
}
