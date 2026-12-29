//! The modal state of each line, from nclex, with macro values read.
//!
//! nclex does not evaluate macros: to it the feed after `F#1` is unknown, and
//! `G#2` changes no mode. So from the first line on in which a word that sets the
//! state has a macro value, the state is computed on a copy of the program
//! with those values written out as the walk reaches them. A program without
//! such a word is walked as it is.

use crate::macros::{Val, Vars, eval};
use crate::words::{letters, unread};
use nclex::dialect::WordRole;
use nclex::lex::{TokenKind, Value};
use nclex::program::{Line, Program};
use nclex::state::{State, StateIndex, States, states};
use std::num::NonZeroUsize;

/// Lines between the states kept of the copy: each line is computed from the
/// last one kept.
const STRIDE: NonZeroUsize = NonZeroUsize::new(16).unwrap();

/// What a value that is not known is written as: a number out of nclex's
/// range, which makes the tool, the offset, the feed or the speed unknown. As
/// a G or M code it is none.
const UNKNOWN: &str = "9999999999999999999";

pub(crate) struct ModalStates<'p> {
    program: &'p Program,
    /// The states of the program as written.
    plain: States<'p>,
    /// The addresses that set the state.
    letters: Vec<char>,
    /// The copy up to the line reached, once it differs from the program.
    copy: Option<(Program, StateIndex)>,
}

impl<'p> ModalStates<'p> {
    pub(crate) fn new(program: &'p Program) -> Self {
        let d = program.dialect();
        Self {
            program,
            plain: states(program),
            letters: ['G', 'M']
                .into_iter()
                .chain(WordRole::ALL.iter().filter_map(|&role| d.address(role)))
                .map(|a| a.to_ascii_uppercase())
                .collect(),
            copy: None,
        }
    }

    /// The state after `line`, the one after the line of the last call; its
    /// macro values are evaluated from `vars`.
    ///
    /// # Errors
    ///
    /// The copy is larger than nclex takes.
    pub(crate) fn after(&mut self, line: &Line<'p>, vars: &impl Vars) -> Result<State, String> {
        let text = self.written_out(line, vars);
        if self.copy.is_none() {
            if text.is_none() {
                return self
                    .plain
                    .next()
                    .map(|(_, state)| state)
                    .ok_or_else(|| "no such line".into());
            }
            let before = self.program.source()[..line.start()].to_string();
            let copy = Program::new(before, self.program.dialect().clone())
                .map_err(|err| err.to_string())?;
            self.copy = Some((copy, StateIndex::with_stride(STRIDE)));
        }
        let Some((copy, index)) = &mut self.copy else {
            return Err("no copy".into());
        };
        let end = copy.source().len();
        let change = copy
            .replace(end..end, text.as_deref().unwrap_or(line.text()))
            .map_err(|err| err.to_string())?;
        index.update(&change);
        index
            .state_at(copy, line.index())
            .ok_or_else(|| "no such line".into())
    }

    /// The text of the line with the macro values of the words that set the
    /// state written out, and those not read as unknown; `None` when it has
    /// none. A vacant value leaves its word out, as on the control.
    fn written_out(&self, line: &Line<'_>, vars: &impl Vars) -> Option<String> {
        let mut out = None;
        // Up to where the line's content is in `out`.
        let mut done = 0;
        let mut after_statement = false;
        for token in line.tokens() {
            // Words in a statement that ncpath does not read: any letter may
            // be one, and the state it sets is not known. Before the
            // statement, which is the last thing in the line.
            if token.kind() == TokenKind::Macro {
                let found = unread(token.text(), vars, after_statement);
                after_statement = true;
                let set: std::collections::BTreeSet<char> = found
                    .into_iter()
                    .flat_map(letters)
                    .filter(|a| self.letters.contains(a))
                    .collect();
                if !set.is_empty() {
                    let out: &mut String = out.get_or_insert_default();
                    out.push_str(&line.text()[done..token.span().start]);
                    done = token.span().start;
                    for address in set {
                        out.push(' ');
                        out.push(address);
                        out.push_str(UNKNOWN);
                    }
                    out.push(' ');
                }
                continue;
            }
            // A letter before text that is no value (`F#_FEED`): the value
            // is not known.
            if token.kind() == TokenKind::Other
                && let Some(address) = letters(token.text()).last()
                && self.letters.contains(&address)
            {
                let out: &mut String = out.get_or_insert_default();
                let end = token.span().end;
                out.push_str(&line.text()[done..end]);
                done = end;
                out.push(' ');
                out.push(address);
                out.push_str(UNKNOWN);
                out.push(' ');
                continue;
            }
            let TokenKind::Word {
                address,
                value: Value::Expression(expression),
            } = token.kind()
            else {
                continue;
            };
            if !self.letters.contains(&address.to_ascii_uppercase()) {
                continue;
            }
            let out: &mut String = out.get_or_insert_default();
            let span = token.span();
            out.push_str(&line.text()[done..span.start]);
            done = span.end;
            // A space: what stands on its sides must not join.
            out.push(' ');
            let value = if after_statement {
                Val::Unknown
            } else {
                eval(expression, vars)
            };
            match value {
                Val::Vacant => {}
                Val::Num(x) => {
                    out.push(address);
                    out.push_str(&number(x));
                }
                Val::Offset { .. } | Val::Unknown => {
                    out.push(address);
                    out.push_str(UNKNOWN);
                }
            }
            out.push(' ');
        }
        out.map(|out| out + &line.text()[done..])
    }
}

/// `x` as nclex reads it: at most 18 digits, 9 of them of the fraction.
fn number(x: f64) -> String {
    if x.is_nan() || x.abs() >= 1e9 {
        return UNKNOWN.into();
    }
    let text = format!("{x:.9}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::{Memory, NoVars};
    use nclex::dialect::Dialect;
    use nclex::modal::{Distance, Motion};

    /// The state after each line of `src`, run with its assignments.
    fn run(src: &str, dialect: Dialect) -> Vec<State> {
        let program = Program::new(src, dialect).unwrap();
        let mut memory = Memory::default();
        let mut walk = ModalStates::new(&program);
        program
            .lines()
            .map(|line| {
                let state = walk.after(&line, &memory).unwrap();
                for token in line.tokens() {
                    if matches!(token.kind(), TokenKind::Macro) {
                        memory.run(token.text());
                    }
                }
                state
            })
            .collect()
    }

    fn feed(s: &State) -> Option<f64> {
        s.feed().map(|f| f.to_f64())
    }

    #[test]
    fn numbers_are_written_as_nclex_reads_them() {
        for (x, text) in [
            (1.0, "1"),
            (54.1, "54.1"),
            (100.0, "100"),
            (-0.0, "0"),
            (-1e-12, "0"),
            (0.1 + 0.2, "0.3"),
            (-2.5, "-2.5"),
            (1e9, UNKNOWN),
            (f64::NAN, UNKNOWN),
            (f64::INFINITY, UNKNOWN),
        ] {
            assert_eq!(number(x), text, "{x}");
        }
    }

    #[test]
    fn macro_values_set_the_state() {
        let src =
            "#1=1\n#2=300.\nG90G0X1.F100S500\nG#1X2.F#2S[#2*2]T[#1+4]H#1M[2+#1]\nG[90+#1]X1.\n";
        let s = run(src, Dialect::fanuc_mill());
        assert_eq!(s[2].motion(), Some(Motion::Rapid));
        assert_eq!(s[3].motion(), Some(Motion::Linear));
        assert_eq!(feed(&s[3]), Some(300.0));
        assert_eq!(s[3].speed().map(|s| s.to_f64()), Some(600.0));
        assert_eq!((s[3].tool(), s[3].length_offset()), (Some(5), Some(1)));
        assert_eq!(s[3].spindle(), nclex::modal::Spindle::Clockwise);
        assert_eq!(s[3].distance(), Distance::Absolute);
        assert_eq!(s[4].distance(), Distance::Incremental);
        assert_eq!(feed(&s[4]), Some(300.0));
    }

    #[test]
    fn a_value_not_known_makes_the_state_unknown_and_a_vacant_one_nothing() {
        let src = "G1X1.F100S500T1H1\nX2.F#0S#0T#0H#0\nX3.F#500S#500T#500H#500\nX4.F200\n";
        let s = run(src, Dialect::fanuc_mill());
        let of = |s: &State| (feed(s), s.speed().is_some(), s.tool(), s.length_offset());
        assert_eq!(of(&s[1]), (Some(100.0), true, Some(1), Some(1)));
        assert_eq!(of(&s[2]), (None, false, None, None));
        assert_eq!(of(&s[3]), (Some(200.0), false, None, None));
    }

    #[test]
    fn the_copy_gives_the_states_of_the_program_written_with_numbers() {
        use std::fmt::Write;
        // Longer than the stride, with each kind of line end.
        let (mut src, mut plain) = (String::new(), String::new());
        for i in 0..100 {
            let end = ["\n", "\r\n", "\r"][i % 3];
            let v = i % 7;
            if i % 5 == 0 {
                write!(src, "#1={v}{end}").unwrap();
                write!(plain, "(){end}").unwrap();
            } else {
                let v = (i - i % 5) % 7;
                write!(src, "G[0+{}]X#1F[#1+{i}](A){end}", i % 4).unwrap();
                write!(plain, "G{}X#1F{}(A){end}", i % 4, v + i).unwrap();
            }
        }
        assert_eq!(
            run(&src, Dialect::fanuc_mill()),
            run(&plain, Dialect::fanuc_mill())
        );
    }

    #[test]
    fn a_program_without_macro_values_is_not_copied() {
        let program = Program::new("G1X#1F100\n(F#1)\n", Dialect::fanuc_mill()).unwrap();
        let mut walk = ModalStates::new(&program);
        for line in program.lines() {
            walk.after(&line, &NoVars).unwrap();
        }
        assert!(walk.copy.is_none());
    }
}
