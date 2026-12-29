//! Macro expressions of FANUC Custom Macro B: their values, read exactly or
//! not at all.
//!
//! nclex lexes macro statements and macro-valued words and does not run
//! them; this module evaluates the expressions in them. A value is a number,
//! vacant (FANUC's `<vacant>`, a variable never written), a work offset of
//! `G54` plus a number (the offset itself is a setting of the machine, not
//! of the program), or unknown. What ncpath cannot compute exactly is
//! unknown, never a guess: a syntax it does not read, a function it does
//! not know, a division by zero, a result that depends on a parameter of
//! the control. An unknown value spreads to everything computed from it.
//!
//! Angles are in degrees, as on the control.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The value of a macro expression or variable.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Val {
    /// A number.
    Num(f64),
    /// No value: a variable never written, or `#0`.
    Vacant,
    /// The `G54` work offset of axis `axis` (0 for X, 1 for Y, …) plus
    /// `plus`: a work offset the program reads before it writes it.
    Offset { axis: u8, plus: f64 },
    /// Not known to ncpath.
    Unknown,
}

impl Val {
    /// A number, unknown if it is not finite.
    fn num(x: f64) -> Val {
        if x.is_finite() {
            Val::Num(x)
        } else {
            Val::Unknown
        }
    }

    /// The value as an operand of arithmetic: vacant counts as 0.
    fn operand(self) -> Val {
        match self {
            Val::Vacant => Val::Num(0.0),
            v => v,
        }
    }

    /// The number, if the value is one (vacant counting as 0).
    fn number(self) -> Option<f64> {
        match self.operand() {
            Val::Num(x) => Some(x),
            _ => None,
        }
    }
}

/// The variables an expression reads.
pub(crate) trait Vars {
    /// The value of variable `#n`.
    fn get(&self, n: u32) -> Val;
}

/// No variable is known: every one is unknown. For reading words without
/// evaluating them.
pub(crate) struct NoVars;

impl Vars for NoVars {
    fn get(&self, _: u32) -> Val {
        Val::Unknown
    }
}

/// The variables of a program as ncpath follows it, statement by statement
/// in program order.
///
/// A variable the program reads before it writes it is unknown, since a
/// control keeps common variables and may keep others between programs,
/// except `#0`, always vacant, the work offset of the first system (FANUC's
/// `G54`, `#5221`-`#5240`), which is that offset plus 0, and the variables
/// given values in the settings (work offsets). After a jump or a loop, or
/// a statement that may write any variable, every variable is unknown:
/// ncpath walks the lines in order and does not follow control flow.
///
/// Older numbers of the same variables (FANUC's `#2500`-`#2806`) are read
/// and written as the numbers they stand for.
#[derive(Debug, Default)]
pub(crate) struct Memory {
    written: std::collections::BTreeMap<u32, Val>,
    initial: std::collections::BTreeMap<u32, f64>,
    /// The first variable of the first system and the variables per system:
    /// its offsets are the frame the others are measured from.
    frame: Option<(u32, u32)>,
    /// Older numbers and the numbers they stand for.
    aliases: std::collections::BTreeMap<u32, u32>,
    lost: bool,
}

impl Vars for Memory {
    fn get(&self, n: u32) -> Val {
        let n = self.canonical(n);
        if n == 0 {
            return Val::Vacant;
        }
        if let Some(&v) = self.written.get(&n) {
            return v;
        }
        if self.lost {
            return Val::Unknown;
        }
        if let Some(&x) = self.initial.get(&n) {
            return Val::Num(x);
        }
        match self.frame {
            Some((first, stride)) if (first..first.saturating_add(stride)).contains(&n) => {
                match u8::try_from(n - first) {
                    Ok(axis) => Val::Offset { axis, plus: 0.0 },
                    Err(_) => Val::Unknown,
                }
            }
            _ => Val::Unknown,
        }
    }
}

impl Memory {
    /// Memory where the variables `initial` have their values before the
    /// program writes them, `frame` is the first variable of the first
    /// work system and the variables per system, and `aliases` are older
    /// numbers with the numbers they stand for.
    pub(crate) fn new(
        initial: std::collections::BTreeMap<u32, f64>,
        frame: Option<(u32, u32)>,
        aliases: &[(u32, u32)],
    ) -> Self {
        let mut m = Memory {
            frame,
            aliases: aliases.iter().copied().collect(),
            ..Memory::default()
        };
        m.initial = initial
            .into_iter()
            .map(|(n, x)| (m.canonical(n), x))
            .collect();
        m
    }

    /// The number a variable is kept under.
    pub(crate) fn canonical(&self, n: u32) -> u32 {
        self.aliases.get(&n).copied().unwrap_or(n)
    }

    /// Every variable becomes unknown.
    pub(crate) fn lose(&mut self) {
        self.written.clear();
        self.lost = true;
    }

    /// Writes variable `n`; `#0` is not written.
    pub(crate) fn set(&mut self, n: u32, v: Val) {
        let n = self.canonical(n);
        if n != 0 {
            self.written.insert(n, v);
        }
    }

    /// The value variable `n` had before the program, if the settings give
    /// it.
    pub(crate) fn initial(&self, n: u32) -> Option<f64> {
        self.initial.get(&self.canonical(n)).copied()
    }

    /// Whether the program may have written variable `n`.
    pub(crate) fn written(&self, n: u32) -> bool {
        self.lost || self.written.contains_key(&self.canonical(n))
    }

    /// Runs one macro statement, the text of an nclex `Macro` token (see
    /// [`read`]): what it writes, and whether the control may go on at
    /// another line. After a jump, a loop or a syntax not read every variable
    /// is unknown.
    pub(crate) fn run(&mut self, text: &str) -> Ran {
        let s = read(text, self);
        let mut ran = Ran::default();
        match s.does {
            Does::Nothing => {}
            Does::Write(Target::Var(n), v) => {
                // Under a condition not known, either the old value or the
                // new one.
                let known = s.condition != Condition::Unknown;
                self.set(n, if known { v } else { Val::Unknown });
                ran.wrote = Some(n);
            }
            Does::Write(Target::Unknown, _) => self.lose(),
            Does::Flow(flow) => {
                self.lose();
                ran.flow = Some((flow, s.condition));
            }
        }
        if s.unread.is_some() {
            self.lose();
        }
        ran
    }
}

/// What a statement did.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Ran {
    /// The variable it wrote, or may have written when its condition is not
    /// known; `None` for no variable, or one whose number is not known.
    pub(crate) wrote: Option<u32>,
    /// A jump, a loop or a branch, and its condition.
    pub(crate) flow: Option<(Flow, Condition)>,
}

/// What a macro statement does to the order the lines run in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Flow {
    /// A jump: `GOTO n`, `IF [...] GOTO n`.
    Goto,
    /// The start or the end of a loop: `WHILE [...] DO n`, `DO n`, `END n`.
    Loop,
    /// The start of lines that run under a condition: an `IF` with no
    /// statement on its line, `ELSE`.
    Branch,
}

/// The condition of a macro statement, as far as ncpath knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Condition {
    /// The statement has none.
    None,
    True,
    False,
    /// It depends on a value ncpath does not know, on a block-skip mark
    /// (`/`), or is written in a syntax ncpath does not read.
    Unknown,
}

impl Condition {
    fn of(value: Option<bool>) -> Self {
        match value {
            Some(true) => Condition::True,
            Some(false) => Condition::False,
            None => Condition::Unknown,
        }
    }

    /// This condition and, inside it, another.
    fn and(self, inner: Condition) -> Self {
        match (self, inner) {
            (Condition::None, c) | (c, Condition::None) => c,
            (Condition::False, _) | (_, Condition::False) => Condition::False,
            (Condition::True, Condition::True) => Condition::True,
            _ => Condition::Unknown,
        }
    }
}

/// A macro statement as read.
#[derive(Debug, PartialEq)]
pub(crate) struct Statement<'a> {
    pub(crate) does: Does,
    pub(crate) condition: Condition,
    /// The part ncpath does not read, which the control may run: NC words
    /// (`IF [...] THEN G0 X5.`, `#1=5 G0 X5.`) or a syntax it does not know.
    pub(crate) unread: Option<&'a str>,
}

/// What a macro statement does.
#[derive(Debug, PartialEq)]
pub(crate) enum Does {
    /// Nothing: a variable alone, a statement whose condition is false, or
    /// what it does is not read.
    Nothing,
    /// `#n=expr`.
    Write(Target, Val),
    /// The control may go on at another line.
    Flow(Flow),
}

/// Reads one macro statement, the text of an nclex `Macro` token: `#n=expr`,
/// a jump, a loop, or `IF [cond]` or `ELSE` before one of them. nclex takes
/// everything to the end of the line, or to a comment, as the statement:
/// what is left after it, or cannot be read, is in `unread`.
pub(crate) fn read<'a>(text: &'a str, vars: &impl Vars) -> Statement<'a> {
    let mut condition = Condition::None;
    let mut rest = text.trim();
    let (does, unread) = loop {
        if rest.starts_with(['#', '[']) {
            break assignment(rest, vars);
        }
        if let Some(after) = keyword(rest, "IF") {
            let Some((cond, then)) = bracketed(after) else {
                // Another control's syntax (`IF R1==1 GOTOF A`), or a bracket
                // missing: only which statement it is can be told.
                condition = Condition::Unknown;
                if let Some(then) = find(after, "THEN") {
                    rest = then;
                    continue;
                }
                let jump = find(after, "GOTO").or_else(|| find(after, "GO TO"));
                let flow = if jump.is_some() {
                    Flow::Goto
                } else {
                    Flow::Branch
                };
                break (Does::Flow(flow), None);
            };
            condition = condition.and(Condition::of(self::condition(cond, vars)));
            rest = then;
        } else if let Some(after) = keyword(rest, "THEN").filter(|_| condition != Condition::None) {
            rest = after;
        } else if let Some(after) = keyword(rest, "ELSE").or_else(|| keyword(rest, "THEN")) {
            // Of an `IF` on a line before.
            condition = Condition::Unknown;
            rest = after;
        } else if let Some(to) = keyword(rest, "GOTO").or_else(|| keyword(rest, "GO")) {
            let to = keyword(to, "TO").unwrap_or(to);
            break (Does::Flow(Flow::Goto), after_value(to));
        } else if let Some(after) = keyword(rest, "WHILE").or_else(|| keyword(rest, "WH")) {
            let Some((cond, body)) = bracketed(after) else {
                condition = Condition::Unknown;
                break (Does::Flow(Flow::Loop), None);
            };
            condition = condition.and(Condition::of(self::condition(cond, vars)));
            let left = match keyword(body, "DO") {
                Some(number) => after_value(number),
                None => some(body),
            };
            break (Does::Flow(Flow::Loop), left);
        } else if let Some(number) = keyword(rest, "DO").or_else(|| keyword(rest, "END")) {
            break (Does::Flow(Flow::Loop), after_value(number));
        } else if rest.is_empty() {
            break (Does::Flow(Flow::Branch), None);
        } else {
            break (Does::Nothing, Some(rest));
        }
    };
    // Under a false condition the control does none of it, but for the lines
    // after a loop or a branch, which it does not run.
    if condition == Condition::False && !matches!(does, Does::Flow(Flow::Loop | Flow::Branch)) {
        return Statement {
            does: Does::Nothing,
            condition,
            unread: None,
        };
    }
    Statement {
        does,
        condition,
        unread,
    }
}

/// Whether the control goes on to the next line after the statement,
/// whatever the variables are: an assignment, or `IF [cond] THEN` and one.
/// A jump or a loop, and a syntax ncpath does not read, may go elsewhere.
pub(crate) fn runs_on(text: &str) -> bool {
    let s = read(text, &NoVars);
    // False without any variable (`IF [1 EQ 2] GOTO 5`): never done.
    let never = s.condition == Condition::False && s.does == Does::Nothing;
    s.unread.is_none() && (never || matches!(s.does, Does::Write(..)))
}

/// `text` when there is any.
fn some(text: &str) -> Option<&str> {
    let text = text.trim();
    (!text.is_empty()).then_some(text)
}

/// What follows `word` at the start of `text`.
fn keyword<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let text = text.trim_start();
    let (head, rest) = text.split_at_checked(word.len())?;
    head.eq_ignore_ascii_case(word).then(|| rest.trim_start())
}

/// What follows the first `word` in `text`.
fn find<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let at = text.to_ascii_uppercase().find(word)?;
    Some(text.get(at + word.len()..)?.trim_start())
}

/// `[…]` at the start of `text`: what is inside it, and what follows it.
fn bracketed(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start();
    if !text.starts_with('[') {
        return None;
    }
    let mut depth = 0usize;
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return Some((text.get(1..i)?, text.get(i + 1..)?.trim_start()));
                }
            }
            _ => {}
        }
    }
    None
}

/// What follows the number of a jump or a loop (`10`, `#1`, `[#1+2]`);
/// nothing when that is not read, as it may be a name.
fn after_value(text: &str) -> Option<&str> {
    let mut p = Parser::new(text, &NoVars);
    p.primary().ok()?;
    p.left()
}

/// The target of an assignment `#n=…`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Target {
    /// Variable `#n`.
    Var(u32),
    /// A variable whose number is not known, or written by its name: every
    /// variable may change.
    Unknown,
}

/// An assignment statement `#n=expr`, `#[expr]=expr` or `[#name]=expr`, or a
/// variable alone, which does nothing; and the part that is not read. A value
/// not read is unknown.
fn assignment<'a>(text: &'a str, vars: &impl Vars) -> (Does, Option<&'a str>) {
    let mut p = Parser::new(text, vars);
    let Ok(target) = p.target() else {
        return (Does::Nothing, some(text));
    };
    if !p.eat(b'=') {
        return (Does::Nothing, p.left());
    }
    let from = p.at;
    let (value, unread) = match p.expr() {
        Ok(v) => match p.left() {
            None => (v, None),
            left => (Val::Unknown, left),
        },
        // `=` alone: there is no value to name.
        Err(Syntax) => (Val::Unknown, text.get(from..).and_then(some).or(some(text))),
    };
    (Does::Write(target, value), unread)
}

/// The value of an expression, such as `#[5221+20*#10]+#12` or the value
/// of a word (`#500`, `-[#1+2.]`).
pub(crate) fn eval(text: &str, vars: &impl Vars) -> Val {
    Parser::new(text, vars).whole()
}

/// The value of a condition, such as `[#1 GT 0] AND [#2 EQ #0]`: `None` if
/// it is not known.
pub(crate) fn condition(text: &str, vars: &impl Vars) -> Option<bool> {
    let mut p = Parser::new(text, vars);
    let value = p.condition().ok().flatten();
    p.space();
    if p.at_end() { value } else { None }
}

/// The deepest nesting read; deeper is unknown, so that no input
/// overflows the stack.
const MAX_DEPTH: u32 = 64;

/// The most steps one parse takes; more is unknown, so that no input takes
/// long (a bracket in a condition may be read twice).
const MAX_STEPS: u32 = 10_000;

/// A syntax ncpath does not read.
#[derive(Debug)]
struct Syntax;

struct Parser<'a, 'v, V> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    depth: u32,
    steps: u32,
    vars: &'v V,
}

impl<'a, 'v, V: Vars> Parser<'a, 'v, V> {
    fn new(text: &'a str, vars: &'v V) -> Self {
        Parser {
            text,
            bytes: text.as_bytes(),
            at: 0,
            depth: 0,
            steps: 0,
            vars,
        }
    }

    /// The value of the rest of the text, which must be one expression.
    fn whole(&mut self) -> Val {
        match self.expr() {
            Ok(v) => {
                self.space();
                if self.at_end() { v } else { Val::Unknown }
            }
            Err(Syntax) => Val::Unknown,
        }
    }

    /// What is left of the text, if anything.
    fn left(&self) -> Option<&'a str> {
        some(self.text.get(self.at..).unwrap_or(self.text))
    }

    /// The variable an assignment writes: `#n`, `#[expr]`, `#name` or
    /// `[#name]`.
    fn target(&mut self) -> Result<Target, Syntax> {
        if self.eat(b'[') {
            self.space();
            if self.peek() != Some(b'#') {
                return Err(Syntax);
            }
            self.primary()?;
            return if self.eat(b']') {
                Ok(Target::Unknown)
            } else {
                Err(Syntax)
            };
        }
        if !self.eat(b'#') {
            return Err(Syntax);
        }
        if self.named()? {
            return Ok(Target::Unknown);
        }
        Ok(self.index()?.map_or(Target::Unknown, Target::Var))
    }

    /// Takes the name of a variable after `#`, with its number in brackets
    /// (`_ALM`, `_OFSX[2]`), if there is one: its value is not known.
    fn named(&mut self) -> Result<bool, Syntax> {
        if !matches!(self.peek(), Some(b'_' | b'A'..=b'Z' | b'a'..=b'z')) {
            return Ok(false);
        }
        while matches!(
            self.peek(),
            Some(b'_' | b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9')
        ) {
            self.at += 1;
        }
        if self.peek() == Some(b'[') {
            self.bracket()?;
        }
        Ok(true)
    }

    fn at_end(&self) -> bool {
        self.at >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.at += 1;
        }
    }

    /// Takes `byte` after spaces, if it is next.
    fn eat(&mut self, byte: u8) -> bool {
        self.space();
        if self.peek() == Some(byte) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    /// The name next, upper case, without taking it.
    fn name(&mut self) -> Option<String> {
        self.space();
        let rest = self.bytes.get(self.at..)?;
        let len = rest.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        if len == 0 {
            return None;
        }
        let name = rest.get(..len)?;
        Some(String::from_utf8_lossy(name).to_ascii_uppercase())
    }

    /// Takes the name `word` if it is next.
    fn keyword(&mut self, word: &str) -> bool {
        if self.name().as_deref() == Some(word) {
            self.at += word.len();
            true
        } else {
            false
        }
    }

    fn deeper(&mut self) -> Result<(), Syntax> {
        self.depth += 1;
        self.steps += 1;
        if self.depth > MAX_DEPTH || self.steps > MAX_STEPS {
            Err(Syntax)
        } else {
            Ok(())
        }
    }

    /// expr := term (('+' | '-' | OR | XOR) term)*
    fn expr(&mut self) -> Result<Val, Syntax> {
        self.deeper()?;
        let mut left = self.term()?;
        loop {
            if self.eat(b'+') {
                left = add(left, self.term()?);
            } else if self.eat(b'-') {
                left = sub(left, self.term()?);
            } else if self.keyword("OR") || self.keyword("XOR") {
                // Bitwise on the control; not read.
                self.term()?;
                left = Val::Unknown;
            } else {
                break;
            }
        }
        self.depth -= 1;
        Ok(left)
    }

    /// term := unary (('*' | '/' | AND | MOD) unary)*
    fn term(&mut self) -> Result<Val, Syntax> {
        let mut left = self.unary()?;
        loop {
            if self.eat(b'*') {
                left = arith(left, self.unary()?, |a, b| Some(a * b));
            } else if self.eat(b'/') {
                let right = self.unary()?;
                left = arith(left, right, |a, b| (b != 0.0).then(|| a / b));
            } else if self.keyword("MOD") {
                let right = self.unary()?;
                left = arith(left, right, modulo);
            } else if self.keyword("AND") {
                self.unary()?;
                left = Val::Unknown;
            } else {
                break;
            }
        }
        Ok(left)
    }

    /// unary := ('-' | '+') unary | primary
    fn unary(&mut self) -> Result<Val, Syntax> {
        if self.eat(b'-') {
            self.deeper()?;
            let v = self.unary()?;
            self.depth -= 1;
            // Whether the control negates a vacant value as 0 is not
            // documented here: unknown.
            return Ok(match v {
                Val::Num(x) => Val::Num(-x),
                _ => Val::Unknown,
            });
        }
        if self.eat(b'+') {
            self.deeper()?;
            let v = self.unary()?;
            self.depth -= 1;
            return Ok(v);
        }
        self.primary()
    }

    /// primary := number | '#' index | '[' expr ']' | function
    fn primary(&mut self) -> Result<Val, Syntax> {
        self.space();
        match self.peek() {
            Some(b'0'..=b'9' | b'.') => self.literal().map(Val::num),
            Some(b'#') => {
                self.at += 1;
                if self.named()? {
                    return Ok(Val::Unknown);
                }
                Ok(match self.index()? {
                    Some(n) => self.vars.get(n),
                    None => Val::Unknown,
                })
            }
            Some(b'[') => self.bracket(),
            Some(b) if b.is_ascii_alphabetic() => self.function(),
            _ => Err(Syntax),
        }
    }

    /// `[` expr `]`
    fn bracket(&mut self) -> Result<Val, Syntax> {
        if !self.eat(b'[') {
            return Err(Syntax);
        }
        let v = self.expr()?;
        if !self.eat(b']') {
            return Err(Syntax);
        }
        Ok(v)
    }

    /// The number of a variable after `#`: digits or `[expr]`. `None` if it
    /// is not known or not a whole number from 0.
    fn index(&mut self) -> Result<Option<u32>, Syntax> {
        self.space();
        let n = match self.peek() {
            Some(b'0'..=b'9') => {
                let start = self.at;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.at += 1;
                }
                if self.peek() == Some(b'.') {
                    return Err(Syntax);
                }
                let digits = self.bytes.get(start..self.at).ok_or(Syntax)?;
                let text = std::str::from_utf8(digits).map_err(|_| Syntax)?;
                return Ok(text.parse::<u32>().ok());
            }
            Some(b'[') => self.bracket()?,
            _ => return Err(Syntax),
        };
        // A number by an expression: only a whole number is read; how the
        // control rounds another is not assumed.
        Ok(match n {
            Val::Num(x) if x >= 0.0 && x <= f64::from(u32::MAX) && x.fract() == 0.0 => {
                Some(x as u32)
            }
            _ => None,
        })
    }

    /// A decimal number: digits with an optional point.
    fn literal(&mut self) -> Result<f64, Syntax> {
        let start = self.at;
        let mut digits = 0;
        let mut point = false;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                digits += 1;
            } else if b == b'.' && !point {
                point = true;
            } else {
                break;
            }
            self.at += 1;
        }
        if digits == 0 {
            return Err(Syntax);
        }
        let text = self.bytes.get(start..self.at).ok_or(Syntax)?;
        let text = std::str::from_utf8(text).map_err(|_| Syntax)?;
        text.parse::<f64>().map_err(|_| Syntax)
    }

    /// A function call: `NAME[expr]`, `ATAN[a]/[b]` or `ATAN[a,b]`.
    fn function(&mut self) -> Result<Val, Syntax> {
        let name = self.name().ok_or(Syntax)?;
        self.at += name.len();
        if !self.eat(b'[') {
            return Err(Syntax);
        }
        let a = self.expr()?;
        if name == "ATAN" || name == "POW" {
            let b = if self.eat(b',') {
                let b = self.expr()?;
                if !self.eat(b']') {
                    return Err(Syntax);
                }
                Some(b)
            } else {
                if !self.eat(b']') {
                    return Err(Syntax);
                }
                // `ATAN[a]/[b]`: the two-argument form, not a division.
                let save = self.at;
                if name == "ATAN" && self.eat(b'/') && self.peek_bracket() {
                    Some(self.bracket()?)
                } else {
                    self.at = save;
                    None
                }
            };
            return Ok(if name == "ATAN" {
                atan(a, b)
            } else {
                b.map_or(Val::Unknown, |b| arith(a, b, |x, y| Some(x.powf(y))))
            });
        }
        // More arguments than one: of a function ncpath does not know.
        let mut more = false;
        while self.eat(b',') {
            self.expr()?;
            more = true;
        }
        if !self.eat(b']') {
            return Err(Syntax);
        }
        Ok(if more { Val::Unknown } else { apply(&name, a) })
    }

    fn peek_bracket(&mut self) -> bool {
        self.space();
        self.peek() == Some(b'[')
    }

    /// cond := relation ((AND | OR | XOR) relation)*, where a relation is
    /// `expr OP expr` or a bracketed condition. `None` if not known.
    fn condition(&mut self) -> Result<Option<bool>, Syntax> {
        self.deeper()?;
        let mut left = self.relation()?;
        loop {
            if self.keyword("AND") {
                let right = self.relation()?;
                left = match (left, right) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                };
            } else if self.keyword("OR") {
                let right = self.relation()?;
                left = match (left, right) {
                    (Some(true), _) | (_, Some(true)) => Some(true),
                    (Some(false), Some(false)) => Some(false),
                    _ => None,
                };
            } else if self.keyword("XOR") {
                let right = self.relation()?;
                left = left.zip(right).map(|(a, b)| a != b);
            } else {
                break;
            }
        }
        self.depth -= 1;
        Ok(left)
    }

    fn relation(&mut self) -> Result<Option<bool>, Syntax> {
        // A bracket is either a condition or the start of an expression.
        self.space();
        if self.peek() == Some(b'[') {
            let save = (self.at, self.depth);
            self.at += 1;
            if let Ok(c) = self.condition()
                && self.eat(b']')
            {
                return Ok(c);
            }
            (self.at, self.depth) = save;
        }
        let a = self.expr()?;
        let op = self.name().ok_or(Syntax)?;
        if !matches!(op.as_str(), "EQ" | "NE" | "GT" | "LT" | "GE" | "LE") {
            return Err(Syntax);
        }
        self.at += 2;
        let b = self.expr()?;
        Ok(compare(&op, a, b))
    }
}

/// `a + b`.
pub(crate) fn add(a: Val, b: Val) -> Val {
    match (a.operand(), b.operand()) {
        (Val::Offset { axis, plus }, Val::Num(x)) | (Val::Num(x), Val::Offset { axis, plus }) => {
            offset(axis, plus + x)
        }
        (a, b) => arith(a, b, |x, y| Some(x + y)),
    }
}

/// `a - b`.
fn sub(a: Val, b: Val) -> Val {
    match (a.operand(), b.operand()) {
        (Val::Offset { axis, plus }, Val::Num(x)) => offset(axis, plus - x),
        (Val::Offset { axis: i, plus: p }, Val::Offset { axis: j, plus: q }) if i == j => {
            Val::num(p - q)
        }
        (a, b) => arith(a, b, |x, y| Some(x - y)),
    }
}

fn offset(axis: u8, plus: f64) -> Val {
    if plus.is_finite() {
        Val::Offset { axis, plus }
    } else {
        Val::Unknown
    }
}

/// An operation on two numbers; vacant counts as 0, anything else that is
/// not a number is unknown, and so is a result `f` does not give.
fn arith(a: Val, b: Val, f: impl Fn(f64, f64) -> Option<f64>) -> Val {
    match (a.number(), b.number()) {
        (Some(x), Some(y)) => f(x, y).map_or(Val::Unknown, Val::num),
        _ => Val::Unknown,
    }
}

/// `a MOD b`, only for whole numbers from 0, with `b` above 0: the sign and
/// the rounding of other operands are not assumed.
fn modulo(a: f64, b: f64) -> Option<f64> {
    let whole = |x: f64| x >= 0.0 && x.fract() == 0.0;
    (whole(a) && whole(b) && b > 0.0).then(|| a % b)
}

/// A function of one argument.
fn apply(name: &str, a: Val) -> Val {
    let Some(x) = a.number() else {
        return Val::Unknown;
    };
    let y = match name {
        "SIN" => x.to_radians().sin(),
        "COS" => x.to_radians().cos(),
        "TAN" => {
            // A right angle has no tangent.
            if (x / 90.0).fract() == 0.0 && (x / 90.0) % 2.0 != 0.0 {
                return Val::Unknown;
            }
            x.to_radians().tan()
        }
        "ASIN" if (-1.0..=1.0).contains(&x) => x.asin().to_degrees(),
        // ASIN of a negative number: -90..0 or 270..360 by a parameter.
        "ASIN" => return Val::Unknown,
        "ACOS" if (-1.0..=1.0).contains(&x) => x.acos().to_degrees(),
        "SQRT" if x >= 0.0 => x.sqrt(),
        "ABS" => x.abs(),
        // Half away from zero.
        "ROUND" => x.round(),
        // Towards zero, and away from it: FIX[-1.2] is -1, FUP[-1.2] is -2.
        "FIX" => x.trunc(),
        "FUP" => {
            if x.fract() == 0.0 {
                x
            } else {
                x.trunc() + x.signum()
            }
        }
        "LN" if x > 0.0 => x.ln(),
        "EXP" => x.exp(),
        _ => return Val::Unknown,
    };
    if name == "ASIN" && y < 0.0 {
        return Val::Unknown;
    }
    Val::num(y)
}

/// `ATAN[a]` or `ATAN[a]/[b]`: in degrees. A negative result is unknown,
/// since a parameter of the control chooses -180..180 or 0..360 for it.
fn atan(a: Val, b: Option<Val>) -> Val {
    let Some(y) = a.number() else {
        return Val::Unknown;
    };
    let angle = match b {
        None => y.atan().to_degrees(),
        Some(b) => {
            let Some(x) = b.number() else {
                return Val::Unknown;
            };
            if x == 0.0 && y == 0.0 {
                return Val::Unknown;
            }
            y.atan2(x).to_degrees()
        }
    };
    if angle < 0.0 {
        Val::Unknown
    } else {
        Val::num(angle)
    }
}

/// A comparison. Vacant differs from 0 under `EQ` and `NE` only.
fn compare(op: &str, a: Val, b: Val) -> Option<bool> {
    if matches!(op, "EQ" | "NE") {
        let equal = match (a, b) {
            (Val::Vacant, Val::Vacant) => Some(true),
            (Val::Vacant, Val::Num(_)) | (Val::Num(_), Val::Vacant) => Some(false),
            (Val::Num(x), Val::Num(y)) => Some(x == y),
            (Val::Offset { axis: i, plus: p }, Val::Offset { axis: j, plus: q }) if i == j => {
                Some(p == q)
            }
            _ => None,
        }?;
        return Some(if op == "EQ" { equal } else { !equal });
    }
    let (x, y) = match (a.operand(), b.operand()) {
        (Val::Num(x), Val::Num(y)) => (x, y),
        (Val::Offset { axis: i, plus: p }, Val::Offset { axis: j, plus: q }) if i == j => (p, q),
        _ => return None,
    };
    Some(match op {
        "GT" => x > y,
        "LT" => x < y,
        "GE" => x >= y,
        _ => x <= y,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// Variables for a test: the given ones, `#5221`.. `#5226` as `G54`'s
    /// offsets, and the rest vacant.
    struct Table(HashMap<u32, Val>);

    impl Vars for Table {
        fn get(&self, n: u32) -> Val {
            if let Some(&v) = self.0.get(&n) {
                return v;
            }
            match n {
                5221..=5226 => Val::Offset {
                    axis: u8::try_from(n - 5221).unwrap_or(0),
                    plus: 0.0,
                },
                1..=33 | 100..=199 | 500..=999 | 0 => Val::Vacant,
                _ => Val::Unknown,
            }
        }
    }

    fn vars(list: &[(u32, f64)]) -> Table {
        Table(list.iter().map(|&(n, x)| (n, Val::Num(x))).collect())
    }

    fn num(text: &str, v: &Table) -> f64 {
        match eval(text, v) {
            Val::Num(x) => x,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn precedence_and_brackets() {
        let v = vars(&[(1, 2.0), (2, 3.0)]);
        assert!(close(num("1+2*3", &v), 7.0));
        assert!(close(num("[1+2]*3", &v), 9.0));
        assert!(close(num("10-4-3", &v), 3.0));
        assert!(close(num("12/3/2", &v), 2.0));
        assert!(close(num("-#1*#2", &v), -6.0));
        assert!(close(num("#1-[-#2]", &v), 5.0));
        assert!(close(num(" 2 * [ #1 + .5 ] ", &v), 5.0));
        assert!(close(num("90.", &v), 90.0));
    }

    #[test]
    fn variables_by_number_and_by_expression() {
        let v = vars(&[(1, 2.0), (502, 7.0), (10, 0.0)]);
        assert!(close(num("#[500+#1]", &v), 7.0));
        assert!(close(num("#[#[1]+500]", &v), 7.0));
        // The number of a variable must be whole: 2.5 is not rounded.
        assert_eq!(eval("#[#1+.5]", &v), Val::Unknown);
        assert_eq!(eval("#[-1]", &v), Val::Unknown);
        // G54's fourth axis by the number of the system: #5224.
        assert_eq!(
            eval("#[5224+20*#10]", &v),
            Val::Offset { axis: 3, plus: 0.0 }
        );
    }

    #[test]
    fn functions_by_their_definitions() {
        let v = vars(&[]);
        assert!(close(num("SIN[30]", &v), 0.5));
        assert!(close(num("COS[60.]", &v), 0.5));
        assert!(close(num("TAN[45]", &v), 1.0));
        assert_eq!(eval("TAN[90]", &v), Val::Unknown);
        assert_eq!(eval("TAN[-270]", &v), Val::Unknown);
        assert!(close(num("ASIN[.5]", &v), 30.0));
        assert_eq!(eval("ASIN[-.5]", &v), Val::Unknown);
        assert!(close(num("ACOS[-1]", &v), 180.0));
        assert_eq!(eval("ACOS[2]", &v), Val::Unknown);
        assert!(close(num("SQRT[16]", &v), 4.0));
        assert_eq!(eval("SQRT[-1]", &v), Val::Unknown);
        assert!(close(num("ABS[-3.5]", &v), 3.5));
        assert!(close(num("LN[1]", &v), 0.0));
        assert_eq!(eval("LN[0]", &v), Val::Unknown);
        assert!(close(num("EXP[0]", &v), 1.0));
        assert!(close(num("POW[2,10]", &v), 1024.0));
        assert!(close(num("ATAN[1]/[1]", &v), 45.0));
        assert!(close(num("ATAN[1,-1]", &v), 135.0));
        assert!(close(num("ATAN[1]", &v), 45.0));
        // A negative arc tangent depends on a parameter.
        assert_eq!(eval("ATAN[-1]/[1]", &v), Val::Unknown);
        assert_eq!(eval("ATAN[0]/[0]", &v), Val::Unknown);
        assert_eq!(eval("BIN[3]", &v), Val::Unknown);
        assert_eq!(eval("NOSUCH[3]", &v), Val::Unknown);
    }

    #[test]
    fn rounding_of_negative_halves() {
        let v = vars(&[]);
        assert!(close(num("ROUND[1.5]", &v), 2.0));
        assert!(close(num("ROUND[-1.5]", &v), -2.0));
        assert!(close(num("ROUND[-1.4]", &v), -1.0));
        assert!(close(num("FIX[1.2]", &v), 1.0));
        assert!(close(num("FIX[-1.2]", &v), -1.0));
        assert!(close(num("FUP[1.2]", &v), 2.0));
        assert!(close(num("FUP[-1.2]", &v), -2.0));
        assert!(close(num("FUP[-2]", &v), -2.0));
    }

    #[test]
    fn mod_only_of_whole_numbers_from_zero() {
        let v = vars(&[]);
        assert!(close(num("7 MOD 3", &v), 1.0));
        assert!(close(num("1+7 MOD 3*2", &v), 3.0));
        assert_eq!(eval("-7 MOD 3", &v), Val::Unknown);
        assert_eq!(eval("7.5 MOD 3", &v), Val::Unknown);
        assert_eq!(eval("7 MOD 0", &v), Val::Unknown);
        assert_eq!(eval("1 AND 3", &v), Val::Unknown);
        assert_eq!(eval("1 OR 2", &v), Val::Unknown);
    }

    #[test]
    fn vacant_is_zero_in_arithmetic_and_kept_alone() {
        let v = vars(&[]);
        assert_eq!(eval("#1", &v), Val::Vacant);
        assert_eq!(eval("[#1]", &v), Val::Vacant);
        assert_eq!(eval("#0", &v), Val::Vacant);
        assert!(close(num("#1+#1", &v), 0.0));
        assert!(close(num("#1*5", &v), 0.0));
        assert!(close(num("#1+2", &v), 2.0));
        assert!(close(num("COS[#1]", &v), 1.0));
        assert_eq!(eval("-#1", &v), Val::Unknown);
        assert_eq!(eval("2/#1", &v), Val::Unknown);
    }

    #[test]
    fn unknown_spreads() {
        let v = vars(&[]);
        assert_eq!(eval("#3000", &v), Val::Unknown);
        assert_eq!(eval("#3000*0", &v), Val::Unknown);
        assert_eq!(eval("SIN[#3000]+1", &v), Val::Unknown);
        assert_eq!(eval("#[#3000]", &v), Val::Unknown);
    }

    #[test]
    fn an_offset_stays_relative_through_plus_and_minus_only() {
        let v = vars(&[(12, 90.0)]);
        let a = Val::Offset { axis: 3, plus: 0.0 };
        assert_eq!(
            eval("#5224+#12", &v),
            Val::Offset {
                axis: 3,
                plus: 90.0
            }
        );
        assert_eq!(
            eval("#12+#5224-10", &v),
            Val::Offset {
                axis: 3,
                plus: 80.0
            }
        );
        assert_eq!(eval("#5224", &v), a);
        assert!(close(num("[#5224+5]-#5224", &v), 5.0));
        assert_eq!(eval("#5224-#5221", &v), Val::Unknown);
        assert_eq!(eval("10-#5224", &v), Val::Unknown);
        assert_eq!(eval("#5224*2", &v), Val::Unknown);
        assert_eq!(eval("-#5224", &v), Val::Unknown);
        assert_eq!(eval("SIN[#5224]", &v), Val::Unknown);
    }

    #[test]
    fn division_by_zero_and_syntax_are_unknown() {
        let v = vars(&[]);
        for text in [
            "1/0", "1+", "[1", "1]", "", "#", "#1.5", "1 2", "SIN 30", "#_ABC", "X1",
        ] {
            assert_eq!(eval(text, &v), Val::Unknown, "{text}");
        }
    }

    #[test]
    fn a_side_indexed_through_a_work_offset() {
        // The angle of a side, normalised, then G59's A as G54's A plus it.
        let mut v = vars(&[(10, 6.0), (11, -90.0)]);
        let set = |v: &mut Table, text: &str| {
            let (Does::Write(Target::Var(n), value), None) = assignment(text, &*v) else {
                panic!("{text}");
            };
            v.0.insert(n, value);
        };
        set(&mut v, "#12=#11-360*FIX[#11/360]");
        assert_eq!(v.get(12), Val::Num(-90.0));
        set(&mut v, "#[5224+20*[#10-1]]=#5224+#12");
        assert_eq!(
            v.get(5324),
            Val::Offset {
                axis: 3,
                plus: -90.0
            }
        );
        v.0.insert(11, Val::Num(450.0));
        set(&mut v, "#12=#11-360*FIX[#11/360]");
        assert_eq!(v.get(12), Val::Num(90.0));
    }

    #[test]
    fn assignments() {
        let v = vars(&[(1, 3.0)]);
        assert_eq!(
            assignment("#100=1+1", &v),
            (Does::Write(Target::Var(100), Val::Num(2.0)), None)
        );
        assert_eq!(
            assignment("#[100+#1] = #2", &v),
            (Does::Write(Target::Var(103), Val::Vacant), None)
        );
        assert_eq!(
            assignment("#[#3000]=1", &v),
            (Does::Write(Target::Unknown, Val::Num(1.0)), None)
        );
        assert_eq!(
            assignment("#100=1+", &v),
            (Does::Write(Target::Var(100), Val::Unknown), Some("1+"))
        );
        assert_eq!(assignment("#100", &v), (Does::Nothing, None));
    }

    #[test]
    fn conditions() {
        let v = vars(&[(1, 3.0), (2, 0.0)]);
        assert_eq!(condition("#1GT0", &v), Some(true));
        assert_eq!(condition("#1 LE 2", &v), Some(false));
        assert_eq!(condition("[#1 GT 0] AND [#2 EQ 0]", &v), Some(true));
        assert_eq!(condition("[#1 LT 0] OR [#2 NE 0]", &v), Some(false));
        assert_eq!(condition("[#1+1] EQ 4", &v), Some(true));
        // Vacant is not 0 under EQ and NE, and is 0 otherwise.
        assert_eq!(condition("#10 EQ 0", &v), Some(false));
        assert_eq!(condition("#10 EQ #0", &v), Some(true));
        assert_eq!(condition("#10 GE 0", &v), Some(true));
        assert_eq!(condition("#3000 GT 0", &v), None);
        assert_eq!(condition("[#3000 GT 0] AND [#1 LT 0]", &v), Some(false));
        assert_eq!(condition("#1", &v), None);
        assert_eq!(condition("#1 GT", &v), None);
    }

    /// Memory laid out as FANUC's, the default settings.
    fn fanuc(initial: &[(u32, f64)]) -> Memory {
        let w = crate::gcode::GCode::default().work_offsets;
        Memory::new(
            initial.iter().copied().collect(),
            Some((w.variables("G54").unwrap(), w.stride())),
            &w.aliases(),
        )
    }

    #[test]
    fn memory_follows_statements_in_order() {
        let mut m = fanuc(&[]);
        assert_eq!(m.get(1), Val::Unknown);
        assert_eq!(m.get(0), Val::Vacant);
        assert_eq!(m.get(5224), Val::Offset { axis: 3, plus: 0.0 });
        assert_eq!(m.get(5244), Val::Unknown);
        m.run("#1=10.");
        m.run("#2 = #1 * 2");
        assert_eq!(m.get(2), Val::Num(20.0));
        m.run("#0=5");
        assert_eq!(m.get(0), Val::Vacant);
        m.run("#3=#0");
        assert_eq!(m.get(3), Val::Vacant);
        m.run("#5324=#5224+90.");
        assert_eq!(
            m.get(5324),
            Val::Offset {
                axis: 3,
                plus: 90.0
            }
        );
    }

    #[test]
    fn older_offset_numbers_and_initial_values() {
        let mut m = fanuc(&[(5241, 100.0), (2802, -30.0)]);
        // #2501 is G54 X, #2502 G55 X, #2802 G55's fourth axis.
        assert_eq!(m.get(2501), Val::Offset { axis: 0, plus: 0.0 });
        assert_eq!(m.get(2502), Val::Num(100.0));
        assert_eq!(m.get(5244), Val::Num(-30.0));
        assert!(!m.written(5241));
        m.run("#2602=5.");
        assert_eq!(m.get(5242), Val::Num(5.0));
        assert!(m.written(5242));
        // Not offsets: kept as they are.
        assert_eq!(m.get(2507), Val::Unknown);
        assert_eq!(m.get(2900), Val::Unknown);
        m.lose();
        assert_eq!(m.get(5241), Val::Unknown);
        assert!(m.written(5221));
    }

    #[test]
    fn if_then_with_a_known_and_an_unknown_condition() {
        let mut m = Memory::default();
        m.run("#1=1");
        m.run("IF [#1 EQ 1] THEN #2=5");
        m.run("IF [#1 EQ 2] THEN #3=5");
        m.run("IF[#500GT0]THEN#4=5");
        assert_eq!(m.get(2), Val::Num(5.0));
        assert_eq!(m.get(3), Val::Unknown);
        m.run("#3=7");
        m.run("IF [#1 EQ 2] THEN #3=5");
        assert_eq!(m.get(3), Val::Num(7.0));
        assert_eq!(m.get(4), Val::Unknown);
        assert_eq!(m.get(1), Val::Num(1.0));
        m.run("IF [[#1 EQ 1] AND [#3 GT 6]] THEN #5=#3+1");
        assert_eq!(m.get(5), Val::Num(8.0));
    }

    #[test]
    fn a_jump_or_a_loop_loses_every_variable() {
        for jump in [
            "GOTO 10",
            "GO TO10",
            "IF [#1 EQ 1] GOTO 10",
            "IF [#500 EQ 1] GOTO 10",
            "WHILE [#1 LT 5] DO1",
            "END1",
            "DO1",
            "#[#3000]=1",
            "IF #1 GOTO 5",
        ] {
            let mut m = fanuc(&[]);
            m.run("#1=1");
            m.run(jump);
            assert_eq!(m.get(1), Val::Unknown, "{jump}");
            assert_eq!(m.get(5221), Val::Unknown, "{jump}");
            assert_eq!(m.get(0), Val::Vacant, "{jump}");
            m.run("#1=2");
            assert_eq!(m.get(1), Val::Num(2.0), "{jump}");
        }
        // A jump whose condition is false is not taken.
        let mut m = Memory::default();
        m.run("#1=1");
        m.run("IF [#1 EQ 2] GOTO 10");
        assert_eq!(m.get(1), Val::Num(1.0));
    }

    #[test]
    fn a_statement_says_which_variable_it_writes() {
        let mut m = Memory::default();
        assert_eq!(m.run("#1=1").wrote, Some(1));
        assert_eq!(m.run("#[3000+#1]=2").wrote, Some(3001));
        assert_eq!(m.run("IF[#1EQ1]THEN#3000=1").wrote, Some(3000));
        assert_eq!(m.run("IF[#1EQ2]THEN#3000=1").wrote, None);
        // It may write it.
        assert_eq!(m.run("IF[#500EQ2]THEN#3006=1").wrote, Some(3006));
        assert_eq!(m.run("#1").wrote, None);
        assert_eq!(m.get(1), Val::Num(1.0));
        // Which one is not known: every variable is lost.
        assert_eq!(m.run("#[1.5!]=2").wrote, None);
        assert_eq!(m.get(1), Val::Unknown);
    }

    /// What the statement does to the order of the lines, its condition and
    /// what of it is not read, with `#1` at 1.
    fn parts(text: &str) -> (Option<Flow>, Condition, Option<&str>) {
        let mut m = Memory::default();
        m.run("#1=1");
        let s = read(text, &m);
        let flow = match s.does {
            Does::Flow(flow) => Some(flow),
            _ => None,
        };
        (flow, s.condition, s.unread)
    }

    #[test]
    fn jumps_loops_and_branches_are_told_apart_with_their_condition() {
        use Condition::{False, None as Always, True, Unknown};
        use Flow::{Branch, Goto, Loop};
        for (text, flow, condition) in [
            ("GOTO10", Goto, Always),
            ("go to 10", Goto, Always),
            ("GOTO#1", Goto, Always),
            ("GOTO[#1+1]", Goto, Always),
            ("GOTO ABC", Goto, Always),
            ("IF[#1EQ1]GOTO10", Goto, True),
            ("IF [#1 EQ 1] THEN GOTO 10", Goto, True),
            ("IF[#2EQ1]GOTO10", Goto, Unknown),
            ("IF[#1EQ1]THEN IF[#2EQ1]GOTO10", Goto, Unknown),
            // Not in brackets: another control's.
            ("IF R1==1 GOTOF A", Goto, Unknown),
            ("IF R1==1", Branch, Unknown),
            ("IF[#1EQ1]", Branch, True),
            ("IF[#1EQ2]THEN", Branch, False),
            ("ELSE", Branch, Unknown),
            ("WHILE[#1LT2]DO1", Loop, True),
            ("WH [#1 GT 2] DO 1", Loop, False),
            ("WHILE[#2LT2]DO1", Loop, Unknown),
            ("WHILE R1<5", Loop, Unknown),
            ("DO1", Loop, Always),
            ("END1", Loop, Always),
        ] {
            assert_eq!(parts(text), (Some(flow), condition, None), "{text}");
        }
        // A jump that is not taken: the next line follows.
        assert_eq!(parts("IF[#1EQ2]GOTO10"), (None, False, None));
    }

    #[test]
    fn what_a_statement_leaves_unread_is_given() {
        for (text, unread) in [
            ("IF[#1EQ1]THEN G0X5.", "G0X5."),
            ("IF [#2 EQ 1] THEN M98 P5", "M98 P5"),
            ("IF[#1EQ1]G0X5.", "G0X5."),
            ("IF #1 EQ 1 THEN G0X5.", "G0X5."),
            ("IF[#1EQ1]THEN#2=5 X5.", "X5."),
            ("IF[#1EQ1]THEN#2 X5.", "X5."),
            ("THEN G0X5.", "G0X5."),
            ("ELSE X5.", "X5."),
            ("#1=5 G0X5.", "G0X5."),
            ("#1=1 #2=2", "#2=2"),
            ("#1=[#2 X5.", "[#2 X5."),
            ("#1=", "#1="),
            ("#[1!]=2", "#[1!]=2"),
            ("GOTO10 X5.", "X5."),
            ("WHILE[#1LT2]X5.", "X5."),
            ("WHILE[#1LT2]DO1 X5.", "X5."),
            ("END1X5.", "X5."),
        ] {
            assert_eq!(parts(text).2, Some(unread), "{text}");
        }
        for text in [
            // Not done.
            "IF[#1EQ2]THEN G0X5.",
            "IF[#1EQ2]THEN IF[#2EQ1]THEN X5.",
            // Read, if not known.
            "#2=#_ALM",
            "#2=[#_ALM]+1",
            "#2=#_OFSX[1]+1",
            "[#_OFSX[1]]=5",
            "#_OFSX=5",
            "#2=PRM[3,1]",
            "#2=BIN[#1]",
            "#2=#1AND7",
        ] {
            assert_eq!(parts(text).2, None, "{text}");
        }
    }

    #[test]
    fn a_part_not_read_loses_every_variable() {
        for text in ["#2=1 #1=2", "IF[#3EQ1]THEN G65P5", "#1=2 M98P5"] {
            let mut m = Memory::default();
            m.run("#1=1");
            m.run(text);
            assert_eq!(m.get(1), Val::Unknown, "{text}");
        }
    }

    #[test]
    fn only_assignments_run_on_to_the_next_line() {
        for text in [
            "#1=5",
            " #[#1+1] = #2",
            "IF [#1 EQ 2] THEN #3=5",
            // Never done, whatever the variables are.
            "IF [1 EQ 2] THEN #3=5",
            "IF [1 EQ 2] GOTO 5",
        ] {
            assert!(runs_on(text), "{text}");
        }
        for text in [
            "#1",
            "#[1!]=2",
            "#1=5 M99",
            "IF[#1EQ2]THEN M99",
            "IF[#1EQ2]",
            "GOTO5",
            "IF[#1EQ2]GOTO5",
            "IF[#1EQ2]THEN GOTO5",
            "WHILE[#1LT2]DO1",
            "END1",
        ] {
            assert!(!runs_on(text), "{text}");
        }
    }

    proptest::proptest! {
        #[test]
        fn no_input_panics(text in "[#\\[\\]0-9.+*/ ,=A-Z-]{0,80}") {
            let mut m = Memory::default();
            let _ = eval(&text, &m);
            let _ = condition(&text, &m);
            m.run(&text);
            m.run(&format!("IF[{text}]THEN#1={text}"));
            runs_on(&text);
            for word in ["IF", "ELSE", "GOTO", "WHILE", "DO", "[#", "#"] {
                m.run(&format!("{word}{text}"));
            }
        }
    }

    #[test]
    fn deep_or_long_input_is_unknown_and_quick() {
        let v = vars(&[]);
        let deep = format!("{}1{}", "[".repeat(10_000), "]".repeat(10_000));
        assert_eq!(eval(&deep, &v), Val::Unknown);
        let minus = format!("{}1", "-".repeat(10_000));
        assert_eq!(eval(&minus, &v), Val::Unknown);
        let nested = format!("{}#1 GT 0{}", "[".repeat(60), "]".repeat(60));
        assert_eq!(condition(&nested, &v), Some(false));
        // Each bracket is first tried as a condition: without a limit on
        // the steps this would take 2^60 of them.
        let start = std::time::Instant::now();
        let backtracking = format!("{}1{} EQ 1", "[".repeat(60), "]".repeat(60));
        assert!(matches!(condition(&backtracking, &v), Some(true) | None));
        assert!(start.elapsed().as_secs() < 2);
    }
}
