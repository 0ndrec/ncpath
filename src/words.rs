//! The words of one program line.

use crate::gcode::Code;
use crate::macros::{self, NoVars, Val, Vars, eval};
use nclex::lex::{TokenKind, Value};
use nclex::program::Line;

/// The words of a line: G and M codes and the last value of each address.
pub(crate) struct Words {
    g: Vec<f64>,
    m: Vec<f64>,
    value: [Option<f64>; 26],
    /// Addresses whose value is not a number ncpath can read: a macro
    /// variable or an expression (`X#500`, `X[1+2]`) whose value is not
    /// known, or a number out of range; or the letter stands before text
    /// that is no value (`X#_OFSX`, `X-`). In the order they come.
    unread: Vec<char>,
    /// The pieces of the line that are no word, comment or statement to
    /// nclex, as written: what they do is not known.
    text: Vec<String>,
    /// The parts of its macro statements that ncpath does not read and the
    /// control may run (`IF [...] THEN G0 X5.`), as written.
    statements: Vec<String>,
    /// Every letter in `text` and `statements`.
    text_letters: Vec<char>,
}

impl Words {
    /// The words of a line, without evaluating macro values: each is unread.
    pub(crate) fn of(line: &Line<'_>) -> Self {
        Self::read(line, &NoVars)
    }

    /// The words of a line, with macro values evaluated from `vars`. A
    /// vacant value leaves its address out, as on the control.
    pub(crate) fn read(line: &Line<'_>, vars: &impl Vars) -> Self {
        let mut w = Words {
            g: Vec::new(),
            m: Vec::new(),
            value: [None; 26],
            unread: Vec::new(),
            text: Vec::new(),
            statements: Vec::new(),
            text_letters: Vec::new(),
        };
        // Where the last piece of text not read ends.
        let mut text_end = None;
        // After a statement the variables are no longer those of `vars`.
        let mut after_statement = false;
        for token in line.tokens() {
            if token.kind() == TokenKind::Macro {
                if let Some(text) = unread(token.text(), vars, after_statement) {
                    w.statements.push(text.to_string());
                    w.text_letters.extend(letters(text));
                    // Any of its letters may be a word.
                    for a in letters(text) {
                        w.not_read(a);
                    }
                }
                after_statement = true;
                continue;
            }
            if token.kind() == TokenKind::Other {
                let (span, text) = (token.span(), token.text());
                match w.text.last_mut() {
                    Some(piece) if text_end == Some(span.start) => piece.push_str(text),
                    _ => w.text.push(text.to_string()),
                }
                text_end = Some(span.end);
                w.text_letters.extend(letters(text));
                // The last of a run of letters is the address of the value
                // that should follow.
                if let Some(a) = letters(text).last() {
                    w.not_read(a);
                }
                continue;
            }
            let TokenKind::Word { address, value } = token.kind() else {
                continue;
            };
            let address = address.to_ascii_uppercase();
            let value = match value {
                Value::Expression(_) if after_statement => Read::Not,
                Value::Expression(text) => match eval(text, vars) {
                    Val::Num(x) => Read::Number(x),
                    Val::Vacant => continue,
                    Val::Offset { .. } | Val::Unknown => Read::Not,
                },
                Value::Number(d) => Read::Number(d.to_f64()),
                _ => Read::Not,
            };
            match (address, value) {
                ('G', Read::Number(x)) => w.g.push(x),
                ('M', Read::Number(x)) => w.m.push(x),
                (a @ 'A'..='Z', Read::Number(x)) => w.value[slot(a)] = Some(x),
                (a @ 'A'..='Z', _) => w.not_read(a),
                _ => {}
            }
        }
        w
    }

    /// Notes an address whose value is not read. A later number for the same
    /// address does not make it read: the control may take either.
    fn not_read(&mut self, address: char) {
        if !self.unread.contains(&address) {
            self.unread.push(address);
        }
    }

    /// The addresses whose value could not be read, in the order they come.
    pub(crate) fn unread(&self) -> &[char] {
        &self.unread
    }

    /// The pieces of the line that nclex could not read.
    pub(crate) fn text(&self) -> &[String] {
        &self.text
    }

    /// The parts of the line's macro statements that are not read.
    pub(crate) fn statements(&self) -> &[String] {
        &self.statements
    }

    /// Whether every word of the line is read.
    pub(crate) fn is_read(&self) -> bool {
        self.unread.is_empty() && self.text.is_empty() && self.statements.is_empty()
    }

    /// Whether the line may give a value for the address that is not read.
    pub(crate) fn may_have(&self, address: char) -> bool {
        self.unread.contains(&address) || self.text_letters.contains(&address)
    }

    /// The numbers of the line's G codes.
    pub(crate) fn g_codes(&self) -> &[f64] {
        &self.g
    }

    /// Whether the line has the code.
    pub(crate) fn has(&self, code: Code) -> bool {
        let list = if code.letter == 'M' { &self.m } else { &self.g };
        list.iter().any(|&c| (c - code.number).abs() < 1e-6)
    }

    /// The first of `codes` the line has.
    pub(crate) fn any(&self, codes: &[Code]) -> Option<Code> {
        codes.iter().copied().find(|&c| self.has(c))
    }

    pub(crate) fn get(&self, address: char) -> Option<f64> {
        self.value[slot(address)]
    }

    /// The addresses other than G and M that have a value in the line.
    pub(crate) fn letters(&self) -> impl Iterator<Item = char> + '_ {
        (b'A'..=b'Z')
            .map(char::from)
            .filter(|&a| self.value[slot(a)].is_some())
    }
}

/// The part of a macro statement that is not read and that the control may
/// run. `after_statement`: another statement stands before it in the line, so
/// the variables may have changed.
pub(crate) fn unread<'a>(
    text: &'a str,
    vars: &impl Vars,
    after_statement: bool,
) -> Option<&'a str> {
    if after_statement {
        macros::read(text, &NoVars).unread
    } else {
        macros::read(text, vars).unread
    }
}

/// The letters of `text`, in upper case.
pub(crate) fn letters(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
}

/// The value of a word as read.
enum Read {
    Number(f64),
    Not,
}

/// Index of address A..Z.
pub(crate) fn slot(letter: char) -> usize {
    (letter as u8 - b'A') as usize
}

/// X Y Z → 0 1 2.
pub(crate) fn xyz(axis: char) -> usize {
    match axis {
        'X' => 0,
        'Y' => 1,
        _ => 2,
    }
}
