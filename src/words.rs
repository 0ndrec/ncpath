//! The words of one program line.

use crate::gcode::Code;
use nclex::lex::{TokenKind, Value};
use nclex::program::Line;

/// The words of a line: G and M codes and the last value of each address.
pub(crate) struct Words {
    g: Vec<f64>,
    m: Vec<f64>,
    value: [Option<f64>; 26],
}

impl Words {
    pub(crate) fn of(line: &Line<'_>) -> Self {
        let mut w = Words {
            g: Vec::new(),
            m: Vec::new(),
            value: [None; 26],
        };
        for token in line.tokens() {
            if let TokenKind::Word {
                address,
                value: Value::Number(d),
            } = token.kind()
            {
                match address.to_ascii_uppercase() {
                    'G' => w.g.push(d.to_f64()),
                    'M' => w.m.push(d.to_f64()),
                    a @ 'A'..='Z' => w.value[slot(a)] = Some(d.to_f64()),
                    _ => {}
                }
            }
        }
        w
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
