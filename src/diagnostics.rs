//! What nclex's lint finds in the program: unknown codes, conflicting words,
//! arcs whose radii differ and other problems that the path cannot show. They
//! are reported beside the path so that a consumer knows where the program
//! itself is in doubt; they do not stop the build.

use nclex::lex::Severity as LexSeverity;
use nclex::lint::{Category as LintCategory, Lint};
use nclex::program::Program;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which diagnostics to report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct DiagnosticSettings {
    /// Run nclex's lint on the program.
    pub enabled: bool,
    /// Codes not to report, such as `"feed-missing"`. Each must be a code of
    /// nclex's lint: a misspelt code is an error, not a silent no-op.
    pub ignore: Vec<String>,
}

impl Default for DiagnosticSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            ignore: Vec::new(),
        }
    }
}

impl DiagnosticSettings {
    /// Every code in `ignore` is one nclex's lint reports.
    pub fn validate(&self) -> Result<(), String> {
        let known: Vec<&str> = Lint::new().codes().collect();
        for code in &self.ignore {
            if !known.contains(&code.as_str()) {
                return Err(format!(
                    "diagnostics.ignore: {code:?} is not a code of nclex's lint; \
                     the codes are: {}",
                    known.join(", ")
                ));
            }
        }
        Ok(())
    }
}

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Severity {
    /// The control would refuse the block, or the program means something
    /// other than it seems.
    Error,
    /// Probably a mistake.
    Warning,
    /// Worth knowing.
    Info,
}

/// What the diagnostic is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub enum Category {
    /// How a line is written.
    Syntax,
    /// What the words of one block mean together.
    Structure,
    /// The modal state: positions and arcs included.
    Modal,
}

/// One finding of nclex's lint.
#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    /// Line index from zero; `None` for the whole program.
    pub line: Option<usize>,
    pub severity: Severity,
    pub category: Category,
    /// nclex's stable code, such as `unknown-code`.
    pub code: String,
    pub message: String,
}

/// How many diagnostics of each severity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Counts {
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
}

impl Counts {
    pub fn of(diagnostics: &[Diagnostic]) -> Self {
        let mut c = Self::default();
        for d in diagnostics {
            match d.severity {
                Severity::Error => c.errors += 1,
                Severity::Warning => c.warnings += 1,
                Severity::Info => c.infos += 1,
            }
        }
        c
    }
}

/// Checks of nclex's lint that measure an arc's chord with X as a radius:
/// wrong where X is a diameter, so not run there. ncpath's own radius check
/// (`ArcRadiusTooSmall`) reads X right.
pub const X_AS_RADIUS: [&str; 2] = ["arc-r-too-small", "arc-radius-mismatch"];

/// The diagnostics of the program, in nclex's order: whole-program ones first,
/// then by line and by severity. None when they are off. The settings must
/// pass [`DiagnosticSettings::validate`]. With `x_diameter` (a lathe that
/// reads X as a diameter) the checks of [`X_AS_RADIUS`] are not run.
pub fn diagnostics(
    program: &Program,
    settings: &DiagnosticSettings,
    x_diameter: bool,
) -> Vec<Diagnostic> {
    if !settings.enabled {
        return Vec::new();
    }
    let mut lint = Lint::new();
    let skip = |c: &str| {
        settings.ignore.iter().any(|i| i == c) || (x_diameter && X_AS_RADIUS.contains(&c))
    };
    if lint.codes().any(skip) {
        let wanted: Vec<&str> = lint.codes().filter(|c| !skip(c)).collect();
        lint = Lint::new().only(wanted);
    }
    lint.run(program)
        .into_diagnostics()
        .into_iter()
        .map(|d| Diagnostic {
            line: d.line(),
            severity: match d.severity() {
                LexSeverity::Error => Severity::Error,
                LexSeverity::Warning => Severity::Warning,
                LexSeverity::Info => Severity::Info,
            },
            category: match d.category() {
                LintCategory::Syntax => Category::Syntax,
                LintCategory::Structure => Category::Structure,
                LintCategory::Modal => Category::Modal,
            },
            code: d.code().to_string(),
            message: d.message().to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use nclex::dialect::Dialect;

    fn run(src: &str, s: &DiagnosticSettings) -> Vec<Diagnostic> {
        diagnostics(&Program::new(src, Dialect::fanuc_mill()).unwrap(), s, false)
    }

    #[test]
    fn arcs_are_not_measured_with_x_as_a_radius_where_it_is_a_diameter() {
        let p = Program::new("G0X20.Z0\nG3X40.Z-10.R10.\nM30\n", Dialect::fanuc_turn()).unwrap();
        let s = DiagnosticSettings::default();
        let codes =
            |x| -> Vec<String> { diagnostics(&p, &s, x).into_iter().map(|d| d.code).collect() };
        assert!(codes(false).contains(&"arc-r-too-small".to_string()));
        assert!(!codes(true).contains(&"arc-r-too-small".to_string()));
    }

    #[test]
    fn unknown_codes_and_conflicts_are_reported_with_their_lines() {
        let src = "G90G0X0Y0Z10.S1000M3\nG77X5.\nG1X1.X2.F100\nM30\n";
        let d = run(src, &DiagnosticSettings::default());
        let found: Vec<_> = d.iter().map(|d| (d.line, d.code.as_str())).collect();
        assert!(found.contains(&(Some(1), "unknown-code")), "{found:?}");
        assert!(found.contains(&(Some(2), "duplicate-address")), "{found:?}");
        let c = Counts::of(&d);
        assert_eq!(c.errors + c.warnings + c.infos, d.len());
    }

    #[test]
    fn ignored_codes_and_the_switch_are_honoured() {
        let src = "G90G0X0Y0Z10.S1000M3\nG77X5.\nG1X1.X2.F100\nM30\n";
        let s = DiagnosticSettings {
            enabled: true,
            ignore: vec!["unknown-code".into()],
        };
        let d = run(src, &s);
        assert!(d.iter().all(|d| d.code != "unknown-code"), "{d:?}");
        assert!(d.iter().any(|d| d.code == "duplicate-address"));
        let off = DiagnosticSettings {
            enabled: false,
            ignore: Vec::new(),
        };
        assert!(run(src, &off).is_empty());
    }

    #[test]
    fn a_misspelt_ignored_code_is_an_error() {
        let s = DiagnosticSettings {
            enabled: true,
            ignore: vec!["unknown-codes".into()],
        };
        let e = s.validate().unwrap_err();
        assert!(
            e.starts_with("diagnostics.ignore: \"unknown-codes\"") && e.contains("unknown-code"),
            "{e}"
        );
        DiagnosticSettings {
            enabled: true,
            ignore: vec!["feed-missing".into()],
        }
        .validate()
        .unwrap();
    }
}
