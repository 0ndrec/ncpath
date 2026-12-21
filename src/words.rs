//! The words of one program line.

use crate::gcode::Code;
use nclex::lex::{TokenKind, Value};
use nclex::program::Line;

/// The words of a line: G and M codes and the last value of each address.
pub(crate) struct Words {
    g: Vec<f64>,
    m: Vec<f64>,
    value: [Option<f64>; 26],
    /// Addresses whose value is not a number ncpath can read: a macro
    /// variable or an expression (`X#500`, `X[1+2]`), or a number out of
    /// range. In the order they come.
    unread: Vec<char>,
}

impl Words {
    pub(crate) fn of(line: &Line<'_>) -> Self {
        let mut w = Words {
            g: Vec::new(),
            m: Vec::new(),
            value: [None; 26],
            unread: Vec::new(),
        };
        for token in line.tokens() {
            let TokenKind::Word { address, value } = token.kind() else {
                continue;
            };
            let address = address.to_ascii_uppercase();
            match (address, value) {
                ('G', Value::Number(d)) => w.g.push(d.to_f64()),
                ('M', Value::Number(d)) => w.m.push(d.to_f64()),
                (a @ 'A'..='Z', Value::Number(d)) => w.value[slot(a)] = Some(d.to_f64()),
                (a @ 'A'..='Z', _) => {
                    // A later number for the same address does not make it
                    // read: the control may take either.
                    if !w.unread.contains(&a) {
                        w.unread.push(a);
                    }
                }
                _ => {}
            }
        }
        w
    }

    /// The addresses whose value could not be read, in the order they come.
    pub(crate) fn unread(&self) -> &[char] {
        &self.unread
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
