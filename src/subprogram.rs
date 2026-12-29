//! Subprogram calls expanded in place.
//!
//! A call of `gcode.subprograms.call` (`M98 P100`: the program `O100` of the
//! same file) or `local_call` (Haas `M97 P100`: from the block `N100` of the
//! same program) is replaced by the lines of the called body, up to and with
//! its return (`M99`), as many times as the repeat word says. The expanded
//! lines become a new nclex [`Program`], so nclex carries the modal state into
//! the body and back exactly as the control does (a `G91` before the call
//! holds in the body; a feed set in the body holds after it). Each line of
//! the walk keeps its original line and the calls it is inside.
//!
//! A call that cannot be followed exactly is not expanded, and the reason is
//! given ([`NotExpanded`]): ncpath never guesses which lines run.
//!
//! nclex gives the parts: [`program_index`] finds a program by its number,
//! [`query::block`] a block by its number, [`TokenKind::Macro`] the macro
//! statements, and the block-skip mark from the line facts. A body with
//! assignments is expanded, as they only write variables: the build runs them
//! at each repetition. One with a jump or a loop is not.

use crate::gcode::{GCode, PackedRepeat};
use crate::macros;
use crate::words::Words;
use nclex::lex::{TokenKind, Value};
use nclex::program::{Line, Program, ProgramError};
use nclex::query::{self, ProgramIndex, program_index};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Why a subprogram call was not expanded. Positions after it are unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum NotExpanded {
    /// A call ncpath does not follow: a macro call (`G65`, whose words are the
    /// macro's arguments) or a call of a program outside the file (`M198`).
    NotExpandable,
    /// No number word, or a number or repeat count that is not a whole
    /// number (at least 1 for the count), or one given by a macro variable;
    /// or the block has text that is no word, or a macro statement with a
    /// part that is not read.
    Arguments,
    /// The call block has axis words too.
    AxisWords,
    /// The call, or the return of the called body, has a block-skip mark: the
    /// operator's switch decides whether it runs.
    BlockSkip,
    /// No program or block with this number in the file.
    NotFound,
    /// More than one program, or block in the program, with this number; or
    /// a block with both a call and a local call (`M98` and `M97`), which
    /// does not say which it is.
    Ambiguous,
    /// The called body has no return before the next program, a program
    /// delimiter, a program end or the end of the file.
    NoReturn,
    /// The called body returns with a jump (`M99 P`), or the return has text
    /// that is no word, so it may be one.
    ReturnJump,
    /// The called body has a jump or a loop (`GOTO`, `IF … GOTO`, `WHILE`),
    /// which ncpath does not follow, or a macro statement it does not read;
    /// any macro statement where macros are not followed (`gcode.macros`).
    MacroStatements,
    /// The body calls itself, directly or through other calls.
    Recursive,
    /// Deeper than `gcode.subprograms.max_depth`.
    TooDeep,
    /// The expanded program would have more than `gcode.subprograms.max_lines`
    /// lines.
    TooManyLines,
}

/// What a line of the walk is to the builder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Any line that is not one of the others.
    Plain,
    /// A call whose body follows it in the walk.
    Expanded,
    /// A call that was not expanded.
    NotExpanded(NotExpanded),
    /// The return that ends an expanded body: not a program end.
    Return,
}

/// The lines the build walks: the program with its calls expanded.
pub struct Expansion<'p> {
    original: &'p Program,
    /// The expanded program; `None` when no call was expanded, and the walk is
    /// the original program.
    expanded: Option<Program>,
    /// For each line of the expanded program: its original line and the index
    /// of its call stack in `stacks`.
    origin: Vec<(u32, u32)>,
    /// Call stacks: the original lines of the calls, outermost first. The
    /// first is the empty stack of the main program.
    stacks: Vec<Vec<usize>>,
    roles: BTreeMap<usize, Role>,
    /// The line of the walk where the main program ends.
    end: Option<usize>,
    /// Lines after the main program end that have words and that no call read.
    unread_after_end: usize,
    /// Calls expanded, repetitions counted.
    pub calls: usize,
    /// Lines read from called bodies, repetitions counted.
    pub lines: usize,
}

impl<'p> Expansion<'p> {
    /// The program to walk.
    pub fn program(&self) -> &Program {
        self.expanded.as_ref().unwrap_or(self.original)
    }

    /// The original line of a line of the walk.
    pub fn line(&self, walk: usize) -> usize {
        match self.origin.get(walk) {
            Some(&(line, _)) => line as usize,
            None => walk,
        }
    }

    /// The original lines of the calls a line of the walk is inside,
    /// outermost first; empty in the main program.
    pub fn calls(&self, walk: usize) -> &[usize] {
        match self.origin.get(walk) {
            Some(&(_, stack)) => &self.stacks[stack as usize],
            None => &[],
        }
    }

    pub fn role(&self, walk: usize) -> Role {
        self.roles.get(&walk).copied().unwrap_or(Role::Plain)
    }

    /// The line of the walk where the main program ends, if it ends.
    pub fn end(&self) -> Option<usize> {
        self.end
    }

    /// Lines after the main program end with words that no call read.
    pub fn unread_after_end(&self) -> usize {
        self.unread_after_end
    }
}

/// Expands the calls of `program` by the settings `g`; `macros` says whether
/// the build runs macro statements.
///
/// # Errors
///
/// nclex refuses the expanded text: it cannot, as it is made of lines nclex
/// read, but the error is passed on rather than assumed away.
pub fn expand<'p>(
    program: &'p Program,
    g: &GCode,
    macros: bool,
) -> Result<Expansion<'p>, ProgramError> {
    let index = program_index(program.lines());
    let mut units: Vec<usize> = index.starts().iter().map(|s| s.line().index()).collect();
    units.sort_unstable();
    let mut e = Emitter {
        p: program,
        g,
        macros,
        index,
        units,
        axes: program.dialect().axes().collect(),
        origin: Vec::new(),
        stacks: vec![Vec::new()],
        roles: BTreeMap::new(),
        used: vec![false; program.line_count()],
        bodies: BTreeMap::new(),
        active: Vec::new(),
        sizes: BTreeMap::new(),
        calls: 0,
        lines: 0,
    };
    let end = e.main();
    let end_line = end.map(|w| e.origin[w].0 as usize);
    let unread_after_end = match end_line {
        Some(line) => program
            .lines_in(line + 1..program.line_count())
            .filter(|l| !e.used[l.index()] && has_words(l))
            .count(),
        None => 0,
    };
    let Emitter {
        origin,
        stacks,
        roles,
        calls,
        lines,
        ..
    } = e;
    if calls == 0 {
        // The walk is the original program: the main program's lines are the
        // first lines of the file, in order, so the indices are the same.
        return Ok(Expansion {
            original: program,
            expanded: None,
            origin: Vec::new(),
            stacks: vec![Vec::new()],
            roles,
            end,
            unread_after_end,
            calls,
            lines,
        });
    }
    let mut text = String::new();
    for &(line, _) in &origin {
        if let Some(l) = program.line(line as usize) {
            text.push_str(l.content());
        }
        text.push('\n');
    }
    let expanded = Program::new(text, program.dialect().clone())?;
    Ok(Expansion {
        original: program,
        expanded: Some(expanded),
        origin,
        stacks,
        roles,
        end,
        unread_after_end,
        calls,
        lines,
    })
}

struct Emitter<'p, 'g> {
    p: &'p Program,
    g: &'g GCode,
    macros: bool,
    index: ProgramIndex<'p>,
    /// Lines that start a program, sorted.
    units: Vec<usize>,
    /// Axis letters of the dialect.
    axes: Vec<char>,
    origin: Vec<(u32, u32)>,
    stacks: Vec<Vec<usize>>,
    roles: BTreeMap<usize, Role>,
    /// Original lines read.
    used: Vec<bool>,
    /// The return line of each body, by its first line, once found.
    bodies: BTreeMap<usize, Result<usize, NotExpanded>>,
    /// First lines of the bodies being expanded, for recursion.
    active: Vec<usize>,
    /// The size of each body in a context, once found (see `size`).
    sizes: BTreeMap<(usize, Vec<usize>), usize>,
    calls: usize,
    lines: usize,
}

impl<'p> Emitter<'p, '_> {
    fn push(&mut self, line: usize, stack: u32) -> usize {
        self.used[line] = true;
        self.origin.push((line as u32, stack));
        self.origin.len() - 1
    }

    /// The main program, up to its end; the line of the walk of the end.
    fn main(&mut self) -> Option<usize> {
        for line in self.p.lines() {
            let walk = self.push(line.index(), 0);
            let Some(w) = codes(&line) else { continue };
            if w.any(&self.g.subprogram_call).is_some() {
                self.call(&line, &w, 0, walk);
            }
            if w.any(&self.g.program_end).is_some() {
                return Some(walk);
            }
        }
        None
    }

    /// The lines `start..=ret` of a body, with the calls in them.
    fn body(&mut self, start: usize, ret: usize, stack: u32) {
        for line in self.p.lines_in(start..ret + 1) {
            let walk = self.push(line.index(), stack);
            self.lines += 1;
            if line.index() == ret {
                self.roles.insert(walk, Role::Return);
                continue;
            }
            if let Some(w) = codes(&line)
                && w.any(&self.g.subprogram_call).is_some()
            {
                self.call(&line, &w, stack, walk);
            }
        }
    }

    fn call(&mut self, line: &Line<'p>, w: &Words, stack: u32, walk: usize) {
        let mut active = self.active.clone();
        let planned = self
            .resolve(line, w, &active)
            .and_then(|(start, ret, repeat)| {
                // The whole call, inner calls and repetitions counted, or none.
                let size = self.size(start, ret, &mut active).saturating_mul(repeat);
                if self.lines.saturating_add(size) > self.g.subprograms.max_lines {
                    return Err(NotExpanded::TooManyLines);
                }
                Ok((start, ret, repeat))
            });
        let role = match planned {
            Ok((start, ret, repeat)) => {
                if w.any(&self.g.subprograms.call).is_some() {
                    // The program's own start line is read too.
                    self.used[start - 1] = true;
                }
                let mut calls = self.stacks[stack as usize].clone();
                calls.push(line.index());
                self.stacks.push(calls);
                let inner = (self.stacks.len() - 1) as u32;
                self.active.push(start);
                for _ in 0..repeat {
                    self.calls += 1;
                    self.body(start, ret, inner);
                }
                self.active.pop();
                Role::Expanded
            }
            Err(why) => Role::NotExpanded(why),
        };
        self.roles.insert(walk, role);
    }

    /// The lines the body `start..=ret` adds when it is called inside the
    /// bodies `stack`, with the calls in it, up to `max_lines + 1`.
    fn size(&mut self, start: usize, ret: usize, stack: &mut Vec<usize>) -> usize {
        let key = (start, stack.clone());
        if let Some(&n) = self.sizes.get(&key) {
            return n;
        }
        let cap = self.g.subprograms.max_lines.saturating_add(1);
        let mut n = ret + 1 - start;
        stack.push(start);
        for line in self.p.lines_in(start..ret) {
            if n >= cap {
                break;
            }
            if let Some(w) = codes(&line)
                && w.any(&self.g.subprogram_call).is_some()
                && let Ok((s, r, repeat)) = self.resolve(&line, &w, stack)
            {
                n = n.saturating_add(self.size(s, r, stack).saturating_mul(repeat));
            }
        }
        stack.pop();
        let n = n.min(cap);
        self.sizes.insert(key, n);
        n
    }

    /// The first and the return line of the body a call inside the bodies
    /// `stack` runs, and its repeat count; or why it is not expanded.
    fn resolve(
        &mut self,
        line: &Line<'p>,
        w: &Words,
        stack: &[usize],
    ) -> Result<(usize, usize, usize), NotExpanded> {
        let sp = &self.g.subprograms;
        let local = w.any(&sp.local_call).is_some();
        if w.any(&sp.call).is_none() && !local {
            return Err(NotExpanded::NotExpandable);
        }
        if local && w.any(&sp.call).is_some() {
            return Err(NotExpanded::Ambiguous);
        }
        if line.facts().is_skipped() {
            return Err(NotExpanded::BlockSkip);
        }
        if !w.text().is_empty() || !w.statements().is_empty() {
            return Err(NotExpanded::Arguments);
        }
        if self.axes.iter().any(|&a| has_word(line, a)) {
            return Err(NotExpanded::AxisWords);
        }
        let mut number = whole(line, w, sp.number_word).ok_or(NotExpanded::Arguments)?;
        let repeat_word = sp.repeat_word.filter(|&r| has_word(line, r));
        let mut repeat = match repeat_word {
            Some(r) => whole(line, w, r)
                .filter(|&n| n >= 1)
                .ok_or(NotExpanded::Arguments)?,
            None => 1,
        };
        if !local && number > 9999 {
            match sp.packed_repeat {
                PackedRepeat::Whole => {}
                PackedRepeat::Refuse => {
                    if self.index.get(number % 10_000).is_some() {
                        return Err(NotExpanded::Ambiguous);
                    }
                }
                PackedRepeat::Split => {
                    if repeat_word.is_some() {
                        return Err(NotExpanded::Arguments);
                    }
                    repeat = number / 10_000;
                    number %= 10_000;
                }
            }
        }
        let start = if local {
            self.block_in_unit(line.index(), number)?
        } else {
            self.program_start(number)?
        };
        if stack.contains(&start) {
            return Err(NotExpanded::Recursive);
        }
        if stack.len() >= sp.max_depth {
            return Err(NotExpanded::TooDeep);
        }
        let ret = self.body_end(start)?;
        Ok((start, ret, repeat as usize))
    }

    /// The line after the start of the program `number`.
    fn program_start(&self, number: i64) -> Result<usize, NotExpanded> {
        let count = self
            .index
            .starts()
            .iter()
            .filter(|s| s.number() == number)
            .count();
        match (count, self.index.get(number)) {
            (1, Some(start)) => Ok(start.index() + 1),
            (0, _) | (_, None) => Err(NotExpanded::NotFound),
            _ => Err(NotExpanded::Ambiguous),
        }
    }

    /// The block `number` in the program that holds the line `at`.
    fn block_in_unit(&self, at: usize, number: i64) -> Result<usize, NotExpanded> {
        let k = self.units.partition_point(|&s| s <= at);
        let lo = if k == 0 { 0 } else { self.units[k - 1] };
        let hi = self.units.get(k).copied().unwrap_or(self.p.line_count());
        let first = query::block(self.p.lines_in(lo..hi), number).ok_or(NotExpanded::NotFound)?;
        let i = first.index();
        if query::block(self.p.lines_in(i + 1..hi), number).is_some() {
            return Err(NotExpanded::Ambiguous);
        }
        Ok(i)
    }

    /// The return line of the body that starts at `start`.
    fn body_end(&mut self, start: usize) -> Result<usize, NotExpanded> {
        if let Some(&found) = self.bodies.get(&start) {
            return found;
        }
        let found = self.scan(start);
        self.bodies.insert(start, found);
        found
    }

    fn scan(&self, start: usize) -> Result<usize, NotExpanded> {
        let sp = &self.g.subprograms;
        for line in self.p.lines_in(start..self.p.line_count()) {
            let i = line.index();
            if i != start && self.units.binary_search(&i).is_ok() {
                return Err(NotExpanded::NoReturn);
            }
            for t in line.tokens() {
                match t.kind() {
                    TokenKind::Delimiter => return Err(NotExpanded::NoReturn),
                    TokenKind::Macro if !(self.macros && macros::runs_on(t.text())) => {
                        return Err(NotExpanded::MacroStatements);
                    }
                    _ => {}
                }
            }
            let Some(w) = codes(&line) else { continue };
            if w.any(&sp.return_).is_some() {
                if line.facts().is_skipped() {
                    return Err(NotExpanded::BlockSkip);
                }
                if has_word(&line, sp.number_word) || !w.text().is_empty() {
                    return Err(NotExpanded::ReturnJump);
                }
                return Ok(i);
            }
            if w.any(&self.g.program_end).is_some() {
                return Err(NotExpanded::NoReturn);
            }
        }
        Err(NotExpanded::NoReturn)
    }
}

/// Whether the line has a word of `address`, whatever its value.
fn has_word(line: &Line<'_>, address: char) -> bool {
    line.tokens().any(|t| {
        matches!(t.kind(), TokenKind::Word { address: a, .. } if a.eq_ignore_ascii_case(&address))
    })
}

/// The words of a line with a G or an M word: only those can call, return or
/// end the program. Most lines of a long program are moves without one, and
/// are not parsed twice.
fn codes(line: &Line<'_>) -> Option<Words> {
    line.tokens()
        .any(|t| {
            matches!(
                t.kind(),
                TokenKind::Word {
                    address: 'G' | 'g' | 'M' | 'm',
                    ..
                }
            )
        })
        .then(|| Words::of(line))
}

/// Whether the line has any word.
fn has_words(line: &Line<'_>) -> bool {
    line.tokens()
        .any(|t| matches!(t.kind(), TokenKind::Word { .. }))
}

/// The value of the word `address` as a whole number not below zero: `None`
/// when the line has no such word, more than one, or one whose value is a
/// macro variable or not whole.
fn whole(line: &Line<'_>, w: &Words, address: char) -> Option<i64> {
    let mut count = 0;
    for t in line.tokens() {
        if let TokenKind::Word { address: a, value } = t.kind()
            && a.eq_ignore_ascii_case(&address)
        {
            count += 1;
            if !matches!(value, Value::Number(_)) {
                return None;
            }
        }
    }
    let v = w.get(address.to_ascii_uppercase())?;
    (count == 1 && v >= 0.0 && v.fract() == 0.0 && v < 1e15).then_some(v as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nclex::dialect::Dialect;

    /// The walk (original line, call stack), the roles, the end line and the
    /// unread lines after it.
    type Walked = (
        Vec<(usize, Vec<usize>)>,
        Vec<(usize, Role)>,
        Option<usize>,
        usize,
    );

    fn expand_src(src: &str) -> Walked {
        let p = Program::new(src, Dialect::fanuc_mill()).unwrap();
        let e = expand(&p, &GCode::default(), true).unwrap();
        let n = e.end().map_or(e.program().line_count(), |end| end + 1);
        let walk: Vec<_> = (0..n).map(|k| (e.line(k), e.calls(k).to_vec())).collect();
        let mut roles: Vec<_> = (0..n)
            .map(|k| (e.line(k), e.role(k)))
            .filter(|(_, r)| *r != Role::Plain)
            .collect();
        roles.dedup();
        (
            walk,
            roles,
            e.end().map(|k| e.line(k)),
            e.unread_after_end(),
        )
    }

    #[test]
    fn a_called_program_is_read_in_place_as_many_times_as_l_says() {
        let src = "O1\nG0X0Y0Z10.\nM98P2L2\nG0X50.\nM30\nO2\nG1X10.F100\nM99\n";
        let (walk, roles, end, unread) = expand_src(src);
        let lines: Vec<usize> = walk.iter().map(|(l, _)| *l).collect();
        assert_eq!(lines, [0, 1, 2, 6, 7, 6, 7, 3, 4]);
        assert_eq!(walk[3].1, [2]);
        assert_eq!(walk[7].1, Vec::<usize>::new());
        assert_eq!(roles, [(2, Role::Expanded), (7, Role::Return)]);
        assert_eq!((end, unread), (Some(4), 0));
    }

    #[test]
    fn a_local_call_reads_from_the_block_of_its_number() {
        let src = "O1\nM97P100\nM30\nN100G1X10.F100\nM99\n";
        let (walk, roles, _, unread) = expand_src(src);
        let lines: Vec<usize> = walk.iter().map(|(l, _)| *l).collect();
        assert_eq!(lines, [0, 1, 3, 4, 2]);
        assert_eq!(roles, [(1, Role::Expanded), (4, Role::Return)]);
        assert_eq!(unread, 0);
    }

    #[test]
    fn nested_calls_carry_the_whole_stack() {
        let src = "M98P2\nM30\nO2\nM98P3\nM99\nO3\nG1X1.F100\nM99\n";
        let (walk, _, _, _) = expand_src(src);
        let at6 = walk.iter().find(|(l, _)| *l == 6).unwrap();
        assert_eq!(at6.1, [0, 3]);
    }

    #[test]
    fn calls_that_cannot_be_followed_say_why() {
        let cases = [
            ("M98P9\nM30\n", NotExpanded::NotFound),
            ("M98\nM30\n", NotExpanded::Arguments),
            ("M98P#1\nM30\n", NotExpanded::Arguments),
            ("M98P2L0\nM30\nO2\nM99\n", NotExpanded::Arguments),
            ("M98P2X1.\nM30\nO2\nM99\n", NotExpanded::AxisWords),
            ("/M98P2\nM30\nO2\nM99\n", NotExpanded::BlockSkip),
            ("M98P2\nM30\nO2\nG1X1.\nM30\n", NotExpanded::NoReturn),
            ("M98P2\nM30\nO2\nG1X1.\nO3\nM99\n", NotExpanded::NoReturn),
            ("M98P2\nM30\nO2\nM99P10\n", NotExpanded::ReturnJump),
            (
                "M98P2\nM30\nO2\n#1=5\nGOTO5\nN5\nM99\n",
                NotExpanded::MacroStatements,
            ),
            (
                "M98P2\nM30\nO2\nIF[#1EQ1]GOTO5\nN5\nM99\n",
                NotExpanded::MacroStatements,
            ),
            ("M98P2\nM30\nO2\nM99\nO2\nM99\n", NotExpanded::Ambiguous),
            ("G65P2A1.\nM30\nO2\nM99\n", NotExpanded::NotExpandable),
            ("M97P5\nM30\nN5\nM99\nN5\nM99\n", NotExpanded::Ambiguous),
            // Both calls in one block. The block N100 on line 0 once made the
            // program's start line `start - 1` underflow (found by fuzzing).
            ("N100M98M97P100\nG0X1.\nM99\n", NotExpanded::Ambiguous),
            ("M98M97P5\nM30\nO5\nN5\nM99\n", NotExpanded::Ambiguous),
        ];
        for (src, why) in cases {
            let (_, roles, _, _) = expand_src(src);
            assert!(
                roles.contains(&(0, Role::NotExpanded(why))),
                "{src:?}: {roles:?}"
            );
        }
    }

    #[test]
    fn a_body_with_assignments_is_expanded_where_macros_are_run() {
        let src = "M98P2L2\nM30\nO2\n#1=#1+5\nIF[#1GT5]THEN#2=1\nG1X#1\nM99\n";
        let p = Program::new(src, Dialect::fanuc_mill()).unwrap();
        let e = expand(&p, &GCode::default(), true).unwrap();
        assert_eq!(
            (e.role(0), e.calls, e.lines, e.line(1)),
            (Role::Expanded, 2, 8, 3)
        );
        let e = expand(&p, &GCode::default(), false).unwrap();
        assert_eq!(e.role(0), Role::NotExpanded(NotExpanded::MacroStatements));
    }

    #[test]
    fn a_call_of_itself_is_not_expanded_inside_the_first_expansion() {
        let (_, roles, _, _) = expand_src("M98P2\nM30\nO2\nM98P2\nM99\n");
        assert!(roles.contains(&(0, Role::Expanded)));
        assert!(roles.contains(&(3, Role::NotExpanded(NotExpanded::Recursive))));
    }

    #[test]
    fn a_failed_inner_call_does_not_stop_the_outer_one() {
        // O3 calls itself: that call is not expanded, O2 and O3 are.
        let src = "M98P2\nM30\nO2\nM98P3\nM99\nO3\nM98P3\nM99\n";
        let (_, roles, _, _) = expand_src(src);
        assert!(roles.contains(&(0, Role::Expanded)));
        assert!(roles.contains(&(3, Role::Expanded)));
        assert!(roles.contains(&(6, Role::NotExpanded(NotExpanded::Recursive))));
    }

    #[test]
    fn a_packed_number_is_refused_split_or_whole_as_set() {
        let src = "M98P30100\nM30\nO100\nG1X1.\nM99\nO30100\nG1X2.\nM99\n";
        let p = Program::new(src, Dialect::fanuc_mill()).unwrap();
        let mut g = GCode::default();
        let e = expand(&p, &g, true).unwrap();
        assert_eq!(e.role(0), Role::NotExpanded(NotExpanded::Ambiguous));
        g.subprograms.packed_repeat = PackedRepeat::Split;
        let e = expand(&p, &g, true).unwrap();
        assert_eq!((e.role(0), e.calls, e.line(1)), (Role::Expanded, 3, 3));
        g.subprograms.packed_repeat = PackedRepeat::Whole;
        let e = expand(&p, &g, true).unwrap();
        assert_eq!((e.role(0), e.calls, e.line(1)), (Role::Expanded, 1, 6));
        // Without a program of the last four digits the number is whole.
        let p = Program::new("M98P30100\nM30\nO30100\nM99\n", Dialect::fanuc_mill()).unwrap();
        let e = expand(&p, &GCode::default(), true).unwrap();
        assert_eq!(e.role(0), Role::Expanded);
    }

    #[test]
    fn depth_and_size_limits_hold() {
        let mut g = GCode::default();
        g.subprograms.max_depth = 1;
        let p = Program::new(
            "M98P2\nM30\nO2\nM98P3\nM99\nO3\nM99\n",
            Dialect::fanuc_mill(),
        )
        .unwrap();
        let e = expand(&p, &g, true).unwrap();
        let roles: Vec<_> = (0..e.program().line_count())
            .map(|k| (e.line(k), e.role(k)))
            .collect();
        assert!(
            roles.contains(&(3, Role::NotExpanded(NotExpanded::TooDeep))),
            "{roles:?}"
        );
        let mut g = GCode::default();
        g.subprograms.max_lines = 5;
        // Two lines three times: six lines from the body, over five.
        let p = Program::new("M98P2L3\nM30\nO2\nG1X1.\nM99\n", Dialect::fanuc_mill()).unwrap();
        let e = expand(&p, &g, true).unwrap();
        assert_eq!(e.role(0), Role::NotExpanded(NotExpanded::TooManyLines));
        assert_eq!(e.calls, 0);
        // The inner calls count: the outer call is refused whole, not cut.
        g.subprograms.max_lines = 1000;
        let src = "M98P2L10\nM30\nO2\nM98P3L10\nM99\nO3\nM98P4L10\nM99\nO4\nG1X1.\nM99\n";
        let p = Program::new(src, Dialect::fanuc_mill()).unwrap();
        let e = expand(&p, &g, true).unwrap();
        assert_eq!(e.role(0), Role::NotExpanded(NotExpanded::TooManyLines));
        assert_eq!((e.calls, e.lines), (0, 0));
        g.subprograms.max_lines = 2220;
        let e = expand(&p, &g, true).unwrap();
        assert_eq!(e.role(0), Role::Expanded);
        assert_eq!((e.calls, e.lines), (1110, 2220));
    }

    #[test]
    fn without_calls_the_walk_is_the_program_itself() {
        let p = Program::new("G0X1.\nM30\nO2\nG1X2.\nM99\n", Dialect::fanuc_mill()).unwrap();
        let e = expand(&p, &GCode::default(), true).unwrap();
        assert!(std::ptr::eq(e.program(), &p));
        // O2, G1X2. and M99 have words and were not read.
        assert_eq!((e.end(), e.unread_after_end()), (Some(1), 3));
    }
}
