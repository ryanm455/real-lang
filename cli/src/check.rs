//! Versioned diagnostics for the quiet frontend check command.
use ariadne::{Label, Report};
use errors::{Diagnostic, SimpleSpan, error_report};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Code {
    Syntax,
    Source,
    Import,
    Semantic,
    Codegen,
    Package,
}

pub(super) struct Entry {
    pub code: Code,
    pub diagnostic: Diagnostic,
}

impl Entry {
    pub fn new(code: Code, diagnostic: Diagnostic) -> Self {
        Self { code, diagnostic }
    }

    pub fn into_report(self) -> Report<'static, SimpleSpan> {
        let diagnostic = self.diagnostic;
        // Preserve the pre-existing human rendering for source/import failures.
        if matches!(self.code, Code::Source | Code::Import) {
            let builder = error_report(diagnostic.span).with_message(&diagnostic.message);
            return if diagnostic.span.start == diagnostic.span.end {
                builder.finish()
            } else {
                builder
                    .with_label(Label::new(diagnostic.span).with_message(diagnostic.message))
                    .finish()
            };
        }
        diagnostic.to_report()
    }
}

#[derive(Serialize)]
struct Range {
    start: usize,
    end: usize,
}

impl From<SimpleSpan> for Range {
    fn from(span: SimpleSpan) -> Self {
        Self {
            start: span.start,
            end: span.end,
        }
    }
}

#[derive(Serialize)]
struct Note<'a> {
    path: &'a str,
    range: Range,
    message: &'a str,
}

#[derive(Serialize)]
struct Record<'a> {
    code: Code,
    path: &'a str,
    range: Option<Range>,
    message: &'a str,
    notes: Vec<Note<'a>>,
}

#[derive(Serialize)]
struct Envelope<'a> {
    version: u32,
    diagnostics: Vec<Record<'a>>,
}

fn render(diagnostics: Vec<Record<'_>>) -> String {
    serde_json::to_string(&Envelope {
        version: 1,
        diagnostics,
    })
    .expect("diagnostic schema contains only serializable fields")
}

pub(super) fn json(entries: &[Entry]) -> String {
    render(
        entries
            .iter()
            .map(|entry| {
                let diagnostic = &entry.diagnostic;
                Record {
                    code: entry.code,
                    path: diagnostic.span.file_id.as_str(),
                    range: Some(diagnostic.span.into()),
                    message: &diagnostic.message,
                    notes: diagnostic
                        .notes
                        .iter()
                        .map(|(span, message)| Note {
                            path: span.file_id.as_str(),
                            range: (*span).into(),
                            message,
                        })
                        .collect(),
                }
            })
            .collect(),
    )
}

pub fn package_json(path: &Path, message: &str) -> String {
    render(vec![Record {
        code: Code::Package,
        path: &path.to_string_lossy(),
        range: None,
        message,
        notes: vec![],
    }])
}
