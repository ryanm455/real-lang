use std::fmt::Display;

use ariadne::{Config, IndexType, Label, Report, ReportBuilder, ReportKind};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileId(&'static str);

impl FileId {
    pub fn new(filename: &'static str) -> Self {
        Self(filename)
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Located<T> {
    pub value: T,
    pub span: SimpleSpan,
}

impl<T> Located<T> {
    pub fn new(value: T, span: SimpleSpan) -> Self {
        Self { value, span }
    }
}

pub fn error_report(span: SimpleSpan) -> ReportBuilder<'static, SimpleSpan> {
    Report::build(ReportKind::Error, span)
        .with_config(Config::default().with_index_type(IndexType::Byte))
}

pub trait IntoDiagnosticReport {
    fn to_diagnostic_report(self) -> Report<'static, SimpleSpan>;
}

trait Diagnostic: Display {
    fn to_report(&self, span: SimpleSpan) -> Report<'static, SimpleSpan> {
        error_report(span)
            .with_message(self.to_string())
            .with_label(Label::new(span).with_message("Here"))
            .finish()
    }
}

impl<T: Diagnostic> IntoDiagnosticReport for Located<T> {
    fn to_diagnostic_report(self) -> Report<'static, SimpleSpan> {
        self.value.to_report(self.span)
    }
}

#[derive(Debug, Error, Clone)]
pub enum LexerError {
    #[error("Builtin is private to the standard library")]
    PrivateBuiltin(usize, usize),
    #[error("Invalid token")]
    InvalidToken(usize, usize),
}

#[derive(Debug, Error, Clone)]
#[error("{message}")]
pub struct SyntaxError {
    pub message: String,
}

impl Diagnostic for SyntaxError {}

#[derive(Debug, Error, Clone)]
pub enum SemanticError {
    #[error("Use of moved value: {name}")]
    UseAfterMove { name: String, moved_at: SimpleSpan },
    #[error("Undeclared variable: {name}")]
    UndeclaredVariable { name: String },
    #[error("Type mismatch: expected {expected}, found {found}")]
    TypeMismatch { expected: String, found: String },
    #[error("Redeclaration of variable: {name}")]
    Redeclaration { name: String },
    #[error("Mismatched argument count: expected {expected}, found {found}")]
    MismatchedArgumentCount { expected: usize, found: usize },
    #[error("Invalid return type: expected {expected}, found {found}")]
    InvalidReturnType { expected: String, found: String },
    #[error("Invalid operation: {message}")]
    InvalidOperation { message: String },
    #[error("Struct not found: {name}")]
    StructNotFound { name: String },
    #[error("Field not found in struct {struct_name}: {field_name}")]
    FieldNotFound {
        struct_name: String,
        field_name: String,
    },
    #[error("Method not found in struct {struct_name}: {method_name}")]
    MethodNotFound {
        struct_name: String,
        method_name: String,
    },
    #[error("Invalid type: {message}")]
    InvalidType { message: String },
    #[error("Type not found: {name}")]
    TypeNotFound { name: String },
    #[error("Cannot infer type for {name}")]
    CannotInferType { name: String },
    #[error("Cannot assign to immutable variable: {name}")]
    ImmutableAssignment { name: String },
    #[error("Duplicate struct field: {name}")]
    DuplicateStructField { name: String },
    #[error("Invalid type declaration: {message}")]
    InvalidTypeDeclaration { message: String },
    #[error("Invalid return statement: {message}")]
    InvalidReturnStatement { message: String },
    #[error("Invalid expression statement: {message}")]
    InvalidExpressionStatement { message: String },
    #[error("Cyclic type definition: {name}")]
    CyclicTypeDefinition { name: String },
    #[error("Invalid call expression: {message}")]
    InvalidCallExpression { message: String },
    #[error("Invalid access expression: {message}")]
    InvalidAccessExpression { message: String },
    #[error("Invalid prototype: {message}")]
    InvalidPrototype { message: String },
    #[error("Invalid struct body: {message}")]
    InvalidStructBody { message: String },
    #[error("Invalid top level statement: {message}")]
    InvalidTopLevelStatement { message: String },
    #[error("Invalid statement: {message}")]
    InvalidStatement { message: String },
    #[error("Given identifier is not a protocol: {name}")]
    NotAProtocol { name: String },
    #[error("Given protocol was not found: {name}")]
    ProtocolNotFound { name: String },
    #[error("Type parameter {parameter} has no declared requirement for `{member}`")]
    MissingRequirement { parameter: String, member: String },
    #[error("{actual} does not conform to protocol {protocol} required by {parameter}")]
    ProtocolConstraint {
        actual: String,
        protocol: String,
        parameter: String,
    },
    #[error("Type is not generic: {name}")]
    NotAGenericType { name: String },
}

impl Diagnostic for SemanticError {
    fn to_report(&self, span: SimpleSpan) -> Report<'static, SimpleSpan> {
        if let Self::UseAfterMove { moved_at, .. } = self {
            return error_report(span)
                .with_message(self.to_string())
                .with_label(Label::new(*moved_at).with_message("Ownership moved here"))
                .with_label(Label::new(span).with_message("Used after move"))
                .finish();
        }
        error_report(span)
            .with_message(self.to_string())
            .with_label(Label::new(span).with_message("Here"))
            .finish()
    }
}

#[derive(Debug, Error, Clone)]
pub enum IRError {
    #[error("Invalid IR: {message}")]
    InvalidIR { message: String },
}

impl Diagnostic for IRError {}

#[derive(Debug, Error, Clone)]
pub enum CodegenError {
    #[error("Undefined variable: {name}")]
    UndefinedVariable { name: String },
    #[error("Undefined function: {name}")]
    UndefinedFunction { name: String },
    #[error("Unsupported operation: {message}")]
    UnsupportedOperation { message: String },
    #[error("Emission error: {message}")]
    EmissionError { message: String },
    #[error("Semantic processing failure: {message}")]
    SemanticProcessingFailure { message: String },
}

impl Diagnostic for CodegenError {}
