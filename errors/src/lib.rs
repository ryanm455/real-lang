use std::{
    collections::HashSet,
    fmt,
    sync::{Mutex, OnceLock},
};

use ariadne::{Config, IndexType, Label, Report, ReportBuilder, ReportKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(&'static str);

impl FileId {
    pub fn new(filename: &'static str) -> Self {
        Self(filename)
    }

    pub fn intern(filename: &str) -> Self {
        static FILES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
        let mut set = FILES.get_or_init(Default::default).lock().unwrap();
        if let Some(&existing) = set.get(filename) {
            return Self(existing);
        }
        let leaked: &'static str = Box::leak(filename.to_owned().into_boxed_str());
        set.insert(leaked);
        Self(leaked)
    }

    pub fn as_str(self) -> &'static str {
        self.0
    }
}

/// A UTF-8 byte range in a source file, as reported by the lexer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SimpleSpan {
    pub start: usize,
    pub end: usize,
    pub file_id: FileId,
}

impl SimpleSpan {
    pub fn new(start: usize, end: usize, file_id: FileId) -> Self {
        Self {
            start,
            end,
            file_id,
        }
    }

    pub fn dummy(file_id: FileId) -> Self {
        Self::new(0, 0, file_id)
    }
}

impl ariadne::Span for SimpleSpan {
    type SourceId = &'static str;

    fn source(&self) -> &Self::SourceId {
        &self.file_id.0
    }

    fn start(&self) -> usize {
        self.start
    }

    fn end(&self) -> usize {
        self.end
    }
}

pub fn error_report(span: SimpleSpan) -> ReportBuilder<'static, SimpleSpan> {
    Report::build(ReportKind::Error, span)
        .with_config(Config::default().with_index_type(IndexType::Byte))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    pub message: String,
    pub span: SimpleSpan,
    pub notes: Vec<(SimpleSpan, String)>,
    summary: Option<String>,
}

impl Diagnostic {
    pub fn error(span: SimpleSpan, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            span,
            notes: Vec::new(),
            summary: None,
        }
    }

    /// A concise rendering for tools, while the usual human diagnostic keeps full detail.
    pub fn with_summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    pub fn into_summary(mut self) -> Self {
        if let Some(summary) = self.summary.take() {
            self.message = summary;
        }
        self
    }

    pub fn with_note(mut self, span: SimpleSpan, message: impl Into<String>) -> Self {
        self.notes.push((span, message.into()));
        self
    }

    pub fn to_report(self) -> Report<'static, SimpleSpan> {
        let mut builder = error_report(self.span).with_message(&self.message);
        if self.notes.is_empty() {
            builder = builder.with_label(Label::new(self.span).with_message("Here"));
        } else {
            for (span, note) in self.notes {
                builder = builder.with_label(Label::new(span).with_message(note));
            }
        }
        builder.finish()
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Debug, Clone, Copy)]
pub enum LexerError {
    PrivateBuiltin(usize, usize),
    InvalidToken(usize, usize),
}

impl LexerError {
    pub fn span(self, file_id: FileId) -> SimpleSpan {
        let (Self::PrivateBuiltin(start, end) | Self::InvalidToken(start, end)) = self;
        SimpleSpan::new(start, end, file_id)
    }
}

impl fmt::Display for LexerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PrivateBuiltin(..) => f.write_str("Builtin is private to the standard library"),
            Self::InvalidToken(..) => f.write_str("Invalid token"),
        }
    }
}
