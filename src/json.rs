//! JSON output for a simulator: one document or NDJSON (one record per line),
//! and the JSON Schema of both.
//!
//! The document describes itself: `format` and `version` are for
//! compatibility checks, `stride` is how many numbers each pose takes in the
//! flat block arrays, `settings` are the machine and thresholds it was built
//! with. The flat arrays (`tip`, `axis`, `machine`: x0, y0, z0, x1, ...;
//! `rotary`: tilt0, rotary0, tilt1, ...) go straight into a `Float32Array`/vertex buffer.
//!
//! Line indices (`line`) start at zero. Time is in minutes, angles in degrees,
//! lengths in program units (`modal.units`).
//!
//! NDJSON: the first record is `header` (with the summary, so buffers can be
//! allocated up front), then `diagnostic`, `finding`, `skipped`, `segment`, and the last is
//! `end` with the record counts. No `end` or wrong counts: the output was cut off.

use crate::analysis::{Analysis, Issue};
use crate::diagnostics::{Category, Counts, Diagnostic, Severity};
use crate::geom::{Frame, V3};
use crate::path::{
    Kind, Modal, Mode, Pose, ProgramEnd, Segment, SkipReason, Subprograms, Toolpath,
};
use crate::settings::Settings;
use nclex::program::Program;
use schemars::{JsonSchema, Schema, schema_for};
use serde::{Deserialize, Serialize};
use std::io::{self, Write};

/// The value of the `format` field.
pub const FORMAT: &str = "ncpath";
/// Schema version. Grows with incompatible changes.
pub const VERSION: u32 = 5;

/// The whole result as one document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub format: String,
    pub version: u32,
    /// Who built the document, and which version.
    pub generator: String,
    pub stride: Stride,
    pub settings: Settings,
    pub summary: Summary,
    pub diagnostics: Vec<DiagnosticOut>,
    pub findings: Vec<FindingOut>,
    pub skipped: Vec<SkippedOut>,
    pub segments: Vec<SegmentOut>,
}

/// One NDJSON line. The `type` field is the kind of record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
// A record lives only until its NDJSON line is written: variant size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Record {
    Header(Header),
    Diagnostic(DiagnosticOut),
    Finding(FindingOut),
    Skipped(SkippedOut),
    Segment(SegmentOut),
    End(End),
}

/// The first NDJSON record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Header {
    pub format: String,
    pub version: u32,
    pub generator: String,
    pub stride: Stride,
    pub settings: Settings,
    pub summary: Summary,
}

/// The last NDJSON record: how many records of each kind came before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct End {
    pub diagnostics: usize,
    pub findings: usize,
    pub skipped: usize,
    pub segments: usize,
}

/// Numbers per pose in the flat block arrays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Stride {
    pub tip: usize,
    pub axis: usize,
    pub machine: usize,
    pub rotary: usize,
}

impl Stride {
    pub const POSE: Self = Self {
        tip: 3,
        axis: 3,
        machine: 3,
        rotary: 2,
    };
}

/// Program totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Summary {
    /// Lines in the program.
    pub lines: usize,
    pub segments: usize,
    /// Poses in all blocks.
    pub poses: usize,
    /// Blocks that were not built (see `skipped`).
    pub skipped: usize,
    pub cutting_length: f64,
    pub rapid_length: f64,
    /// Minutes, without acceleration and deceleration, excluding G0.
    pub cutting_time: f64,
    /// Cutting blocks whose time is unknown (`time` is `null`): not counted
    /// in `cutting_time`, which is then too short.
    pub untimed: usize,
    /// Tilt range [min, max], degrees.
    pub tilt_used: [f64; 2],
    /// Total table rotation, degrees.
    pub rotary_travel: f64,
    /// [tilt, rotary], degrees per minute.
    pub max_rotary_speed: [Peak; 2],
    /// Machine X Y Z, units per minute.
    pub max_linear_speed: [Peak; 3],
    /// Tool tip bounding box in part coordinates; `null` if there are no blocks.
    pub bounds: Option<Bounds>,
    /// The program end where reading stopped, and how many lines with words
    /// follow it unread; `null` if the program has no end code.
    pub program_end: Option<ProgramEnd>,
    /// How many diagnostics of nclex's lint, by severity.
    pub diagnostics: Counts,
    /// Subprogram calls expanded and lines read from them.
    pub subprograms: Subprograms,
}

/// The largest value and the line where it occurs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Peak {
    pub value: f64,
    pub line: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Bounds {
    pub min: V3,
    pub max: V3,
}

/// A finding of nclex's lint about the program text or its modal state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DiagnosticOut {
    /// Line index from zero; `null` for the whole program.
    pub line: Option<usize>,
    /// The line's text; `""` for the whole program.
    pub block: String,
    pub severity: Severity,
    pub category: Category,
    /// nclex's stable code, such as `unknown-code`.
    pub code: String,
    pub message: String,
}

/// A problem: the line, the fields of [`Issue`] (with `kind`) and text for people.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FindingOut {
    pub line: usize,
    #[serde(flatten)]
    pub issue: Issue,
    pub text: String,
}

/// A block that was not built: the line, its text and the fields of [`SkipReason`] (with `reason`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SkippedOut {
    pub line: usize,
    pub block: String,
    /// The lines of the subprogram calls the block runs inside, outermost
    /// first; left out in the main program.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<usize>,
    #[serde(flatten)]
    pub reason: SkipReason,
}

/// A block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SegmentOut {
    pub line: usize,
    /// Program line text.
    pub block: String,
    /// The lines of the subprogram calls the block runs inside, outermost
    /// first; left out in the main program.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<usize>,
    /// The drilling cycle (`G83`) the move is part of, when
    /// `gcode.drilling.expand` builds it: each hole is a rapid to X Y, a
    /// rapid to the R level, the cycle's moves and the return, one segment
    /// each, all with the cycle block's line. Left out for a block of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle: Option<String>,
    pub kind: Kind,
    pub mode: Mode,
    /// Units per minute; `null` for G0 and an unknown feed. Where the feed
    /// changes along the block (`feeds`), the mean: length by time.
    pub feed: Option<f64>,
    /// The spindle speed at each pose, revolutions per minute, where it
    /// changes along the block (a lathe under `G96`, X changing); left out
    /// where it does not or is unknown. Between two poses it follows the
    /// diameter: `modal.surface_speed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speeds: Option<Vec<f64>>,
    /// The feed at each pose, units per minute, where it changes along the
    /// block: feed per revolution with `speeds`. Left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feeds: Option<Vec<f64>>,
    pub modal: Modal,
    /// Tilted plane G68.2/G68.4; `null` outside it.
    pub frame: Option<Frame>,
    /// Tip path length in part coordinates.
    pub length: f64,
    /// Minutes; `null` for G0 and an unknown feed.
    pub time: Option<f64>,
    /// Highest [tilt, rotary] speeds in the block, degrees per minute.
    pub rotary_speed: [f64; 2],
    /// Highest machine X Y Z speeds in the block.
    pub linear_speed: [f64; 3],
    pub tip: Vec<f64>,
    pub axis: Vec<f64>,
    pub machine: Vec<f64>,
    pub rotary: Vec<f64>,
}

impl SegmentOut {
    /// Number of poses in the block.
    #[cfg(test)]
    pub fn pose_count(&self) -> usize {
        self.tip.len() / Stride::POSE.tip
    }
}

/// Everything the output is built from.
#[derive(Clone, Copy)]
pub struct Parts<'a> {
    pub program: &'a Program,
    pub toolpath: &'a Toolpath,
    pub analysis: &'a Analysis,
    pub diagnostics: &'a [Diagnostic],
    pub settings: &'a Settings,
    /// Digits after the decimal point for path and summary numbers; `None`
    /// means no rounding. A rounded axis vector may differ from unit length
    /// in the last digit.
    pub digits: Option<u32>,
}

impl Parts<'_> {
    fn r(&self, v: f64) -> f64 {
        round(v, self.digits)
    }

    fn block(&self, line: usize) -> String {
        self.program
            .line(line)
            .map(|l| l.content().trim().to_string())
            .unwrap_or_default()
    }

    pub fn header(&self) -> Header {
        let a = self.analysis;
        let segments = &self.toolpath.segments;
        let mut bounds: Option<Bounds> = None;
        for p in segments.iter().flat_map(Segment::tips) {
            let b = bounds.get_or_insert(Bounds { min: p, max: p });
            for k in 0..3 {
                b.min[k] = b.min[k].min(p[k]);
                b.max[k] = b.max[k].max(p[k]);
            }
        }
        let r3 = |v: V3| v.map(|x| self.r(x));
        let peak = |(v, line): (f64, usize)| Peak {
            value: self.r(v),
            line,
        };
        Header {
            format: FORMAT.into(),
            version: VERSION,
            generator: concat!("ncpath ", env!("CARGO_PKG_VERSION")).into(),
            stride: Stride::POSE,
            settings: self.settings.clone(),
            summary: Summary {
                lines: self.program.line_count(),
                segments: segments.len(),
                poses: segments.iter().map(|s| s.poses.len()).sum(),
                skipped: self.toolpath.skipped.len(),
                cutting_length: self.r(a.cutting_length),
                rapid_length: self.r(a.rapid_length),
                cutting_time: self.r(a.cutting_time),
                untimed: a.untimed,
                tilt_used: [self.r(a.tilt_used.0), self.r(a.tilt_used.1)],
                rotary_travel: self.r(a.rotary_travel),
                max_rotary_speed: a.max_rotary_speed.map(peak),
                max_linear_speed: a.max_linear_speed.map(peak),
                bounds: bounds.map(|b| Bounds {
                    min: r3(b.min),
                    max: r3(b.max),
                }),
                program_end: self.toolpath.end.clone(),
                diagnostics: Counts::of(self.diagnostics),
                subprograms: self.toolpath.subprograms,
            },
        }
    }

    pub fn diagnostics(&self) -> impl Iterator<Item = DiagnosticOut> + '_ {
        self.diagnostics.iter().map(|d| DiagnosticOut {
            line: d.line,
            block: d.line.map(|l| self.block(l)).unwrap_or_default(),
            severity: d.severity,
            category: d.category,
            code: d.code.clone(),
            message: d.message.clone(),
        })
    }

    pub fn findings(&self) -> impl Iterator<Item = FindingOut> + '_ {
        self.analysis.findings.iter().map(|f| FindingOut {
            line: f.line,
            text: f.issue.to_string(),
            issue: f.issue.clone(),
        })
    }

    pub fn skipped(&self) -> impl Iterator<Item = SkippedOut> + '_ {
        self.toolpath.skipped.iter().map(|s| SkippedOut {
            line: s.line,
            block: self.block(s.line),
            calls: s.calls.clone(),
            reason: s.reason.clone(),
        })
    }

    /// Blocks one by one: for NDJSON without building the whole document.
    pub fn segments(&self) -> impl Iterator<Item = SegmentOut> + '_ {
        assert_eq!(
            self.toolpath.segments.len(),
            self.analysis.stats.len(),
            "analysis built from other segments"
        );
        self.toolpath
            .segments
            .iter()
            .zip(&self.analysis.stats)
            .map(|(s, st)| {
                let flat = |get: fn(&Pose) -> V3| -> Vec<f64> {
                    s.poses.iter().flat_map(get).map(|v| self.r(v)).collect()
                };
                let speeds: Option<Vec<f64>> = s
                    .surface
                    .and_then(|v| s.poses.iter().map(|p| v.law.rpm(p.tip[0])).collect());
                let feeds = s.surface.and_then(|v| v.per_rev).zip(speeds.as_ref());
                let feeds = feeds.map(|(f, n)| n.iter().map(|n| self.r(n * f)).collect());
                let under_surface = s.modal.surface_speed.is_some();
                let computed = |v: f64| if under_surface { self.r(v) } else { v };
                SegmentOut {
                    line: s.line,
                    block: self.block(s.line),
                    calls: s.calls.clone(),
                    cycle: s.cycle.clone(),
                    kind: s.kind,
                    mode: s.mode,
                    feed: s.feed.map(computed),
                    speeds: speeds.map(|n| n.into_iter().map(|n| self.r(n)).collect()),
                    feeds,
                    modal: Modal {
                        speed: s.modal.speed.map(computed),
                        shift: s.modal.shift.map(|v| v.map(|x| x.map(|x| self.r(x)))),
                        ..s.modal.clone()
                    },
                    frame: s.frame.map(|f| Frame {
                        origin: f.origin.map(|v| self.r(v)),
                        rot: f.rot.map(|row| row.map(|v| self.r(v))),
                    }),
                    length: self.r(st.length),
                    time: st.time.map(|v| self.r(v)),
                    rotary_speed: st.rotary_speed.map(|v| self.r(v)),
                    linear_speed: st.linear_speed.map(|v| self.r(v)),
                    tip: flat(|p| p.tip),
                    axis: flat(|p| p.axis),
                    machine: flat(|p| p.machine),
                    rotary: s
                        .poses
                        .iter()
                        .flat_map(|p| p.rotary)
                        .map(|v| self.r(v))
                        .collect(),
                }
            })
    }

    pub fn document(&self) -> Document {
        let h = self.header();
        Document {
            format: h.format,
            version: h.version,
            generator: h.generator,
            stride: h.stride,
            settings: h.settings,
            summary: h.summary,
            diagnostics: self.diagnostics().collect(),
            findings: self.findings().collect(),
            skipped: self.skipped().collect(),
            segments: self.segments().collect(),
        }
    }

    /// NDJSON: one record per line; blocks are built one by one.
    pub fn write_ndjson(&self, mut w: impl Write) -> io::Result<()> {
        let mut line = |rec: &Record| -> io::Result<()> {
            serde_json::to_writer(&mut w, rec)?;
            w.write_all(b"\n")
        };
        line(&Record::Header(self.header()))?;
        let mut end = End {
            diagnostics: 0,
            findings: 0,
            skipped: 0,
            segments: 0,
        };
        for d in self.diagnostics() {
            line(&Record::Diagnostic(d))?;
            end.diagnostics += 1;
        }
        for f in self.findings() {
            line(&Record::Finding(f))?;
            end.findings += 1;
        }
        for s in self.skipped() {
            line(&Record::Skipped(s))?;
            end.skipped += 1;
        }
        for s in self.segments() {
            line(&Record::Segment(s))?;
            end.segments += 1;
        }
        line(&Record::End(end))?;
        w.flush()
    }
}

/// Output and settings schemas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaKind {
    /// One document ([`Document`]).
    Document,
    /// One NDJSON line ([`Record`]).
    Record,
    /// The settings file ([`Settings`]).
    Settings,
}

impl SchemaKind {
    pub const ALL: [Self; 3] = [Self::Document, Self::Record, Self::Settings];

    pub fn name(self) -> &'static str {
        match self {
            Self::Document => "document",
            Self::Record => "record",
            Self::Settings => "settings",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// JSON Schema (draft 2020-12).
pub fn schema(kind: SchemaKind) -> Schema {
    match kind {
        SchemaKind::Document => schema_for!(Document),
        SchemaKind::Record => schema_for!(Record),
        SchemaKind::Settings => schema_for!(Settings),
    }
}

/// Rounds to `digits` digits; -0 becomes 0; NaN and infinities are left alone.
fn round(v: f64, digits: Option<u32>) -> f64 {
    match digits {
        Some(d) if v.is_finite() => {
            let k = 10f64.powi(d as i32);
            (v * k).round() / k + 0.0
        }
        _ => v + 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::process;

    const SRC: &str = "G21G90G17\nT1M6\nS9000M3\nG54\nG0X0Y0Z50.B0C0\nG43.4H1\n\
                       G0X-3.Y0Z40.\nG1X-3.Y0Z30.B3.C180.F500\nX0Z30.B0C180.\nX10.Z20.B30.C200.\n\
                       G2X20.Y0R5.\nG49\nM98P100\nM30\n";

    #[test]
    fn document_round_trips_and_is_consistent() {
        let doc = process(SRC, &Settings::default(), Some(4)).unwrap();
        assert_eq!((doc.format.as_str(), doc.version), (FORMAT, VERSION));
        assert_eq!(doc.summary.segments, doc.segments.len());
        assert_eq!(doc.summary.skipped, doc.skipped.len());
        assert_eq!(
            doc.summary.poses,
            doc.segments
                .iter()
                .map(SegmentOut::pose_count)
                .sum::<usize>()
        );
        for s in &doc.segments {
            let n = s.pose_count();
            assert!(n >= 2);
            assert_eq!(s.tip.len(), n * 3);
            assert_eq!(s.axis.len(), n * 3);
            assert_eq!(s.machine.len(), n * 3);
            assert_eq!(s.rotary.len(), n * 2);
            assert!(!s.block.is_empty());
        }
        assert!(doc.findings.iter().any(|f| f.issue.code() == "Pole"));
        assert!(doc.skipped.iter().any(|s| s.block == "M98P100"));

        let text = serde_json::to_string(&doc).unwrap();
        let back: Document = serde_json::from_str(&text).unwrap();
        assert_eq!(back, doc);
    }

    #[test]
    fn records_are_flat_objects_with_tags() {
        let doc = process(SRC, &Settings::default(), Some(4)).unwrap();
        let f = serde_json::to_value(&doc.findings[0]).unwrap();
        assert!(f["line"].is_u64() && f["kind"].is_string() && f["text"].is_string());
        let s = serde_json::to_value(&doc.skipped[0]).unwrap();
        assert!(s["line"].is_u64() && s["reason"].is_string() && s["block"].is_string());

        // A system of its own comes first, with its code and axes.
        let doc = process(
            "G28Z0\nG92Z5.\nG0X1.Y1.Z1.\nM30\n",
            &Settings::default(),
            None,
        )
        .unwrap();
        let f = serde_json::to_value(&doc.findings[0]).unwrap();
        assert_eq!(f["kind"], "NewSystem");
        assert_eq!(f["line"], 1);
        assert_eq!(f["code"], "G92");
        assert_eq!(f["axes"], serde_json::json!(["Z"]));
    }

    #[test]
    fn ndjson_has_header_records_and_matching_end() {
        let settings = Settings::default();
        let program = Program::new(SRC, crate::dialect::dialect(&settings).unwrap()).unwrap();
        let tp = crate::path::toolpath(&program, &settings).unwrap();
        let analysis = crate::analysis::analyze(&tp, &settings);
        let parts = Parts {
            program: &program,
            toolpath: &tp,
            analysis: &analysis,
            diagnostics: &crate::diagnostics::diagnostics(&program, &settings.diagnostics, false),
            settings: &settings,
            digits: Some(4),
        };
        let mut buf = Vec::new();
        parts.write_ndjson(&mut buf).unwrap();
        let recs: Vec<Record> = String::from_utf8(buf)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let Record::Header(h) = &recs[0] else {
            panic!("first is not header")
        };
        let Record::End(end) = recs.last().unwrap() else {
            panic!("last is not end")
        };
        let count = |f: fn(&Record) -> bool| recs.iter().filter(|r| f(r)).count();
        assert_eq!(end.segments, count(|r| matches!(r, Record::Segment(_))));
        assert_eq!(end.skipped, count(|r| matches!(r, Record::Skipped(_))));
        assert_eq!(end.findings, count(|r| matches!(r, Record::Finding(_))));
        assert_eq!(h.summary.segments, end.segments);

        // The same data as in the document.
        let doc = parts.document();
        let segs: Vec<&SegmentOut> = recs
            .iter()
            .filter_map(|r| match r {
                Record::Segment(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(segs, doc.segments.iter().collect::<Vec<_>>());
    }

    #[test]
    fn rounding_drops_negative_zero() {
        assert_eq!(round(-0.00001, Some(4)).to_bits(), 0f64.to_bits());
        assert_eq!(round(1.23456, Some(4)), 1.2346);
        assert_eq!(round(1.23456, None), 1.23456);
    }
}
