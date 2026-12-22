use std::ops::Range;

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

impl From<SimpleSpan> for Range<usize> {
    fn from(span: SimpleSpan) -> Self {
        span.start..span.end
    }
}

impl SimpleSpan {
    pub fn from_range_with_file_id(range: Range<usize>, file_id: FileId) -> Self {
        Self {
            start: range.start,
            end: range.end,
            file_id,
        }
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

#[derive(Debug, Error, Clone)]
pub enum LexerError {
    #[error("Builtin is private to the standard library")]
    PrivateBuiltin(usize, usize),
    #[error("Invalid character: {character}")]
    InvalidCharacter { character: char, file_id: FileId },
    #[error("Invalid token")]
    InvalidToken(usize, usize),
}

#[derive(Debug, Error, Clone)]
#[error("{message}")]
pub struct SyntaxError {
    pub message: String,
}

impl IntoDiagnosticReport for Located<SyntaxError> {
    fn to_diagnostic_report(self) -> Report<'static, SimpleSpan> {
        error_report(self.span)
            .with_message(self.value.message)
            .with_label(Label::new(self.span).with_message("Here"))
            .finish()
    }
}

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
    #[error("Invalid assignment: {message}")]
    InvalidAssignment { message: String },
    #[error("Function not found: {name}")]
    FunctionNotFound { name: String },
    #[error("Mismatched argument count: expected {expected}, found {found}")]
    MismatchedArgumentCount { expected: usize, found: usize },
    #[error("Invalid return type: expected {expected}, found {found}")]
    InvalidReturnType { expected: String, found: String },
    #[error("Break statement outside of loop")]
    BreakOutsideLoop,
    #[error("Continue statement outside of loop")]
    ContinueOutsideLoop,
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
    #[error("Invalid type access: {message}")]
    InvalidTypeAccess { message: String },
    #[error("Invalid number of arguments for builtin function: expected {expected}, found {found}")]
    InvalidBuiltinArgumentCount { expected: usize, found: usize },
    #[error("Invalid argument type for builtin function: expected {expected}, found {found}")]
    InvalidBuiltinArgumentType { expected: String, found: String },
    #[error("Cannot infer type for {name}")]
    CannotInferType { name: String },
    #[error("Cannot assign to immutable variable: {name}")]
    ImmutableAssignment { name: String },
    #[error("Invalid array indexing: {message}")]
    InvalidArrayIndexing { message: String },
    #[error("Invalid struct instantiation: {message}")]
    InvalidStructInstantiation { message: String },
    #[error("Duplicate struct field: {name}")]
    DuplicateStructField { name: String },
    #[error("Duplicate struct method: {name}")]
    DuplicateStructMethod { name: String },
    #[error("Invalid main function: {message}")]
    InvalidMainFunction { message: String },
    #[error("Invalid type declaration: {message}")]
    InvalidTypeDeclaration { message: String },
    #[error("Invalid variable declaration: {message}")]
    InvalidVariableDeclaration { message: String },
    #[error("Invalid return statement: {message}")]
    InvalidReturnStatement { message: String },
    #[error("Invalid while loop: {message}")]
    InvalidWhileLoop { message: String },
    #[error("Invalid for loop: {message}")]
    InvalidForLoop { message: String },
    #[error("Invalid if statement: {message}")]
    InvalidIfStatement { message: String },
    #[error("Invalid expression statement: {message}")]
    InvalidExpressionStatement { message: String },
    #[error("Invalid assignment operation: {message}")]
    InvalidAssignmentOperation { message: String },
    #[error("Invalid binary operation: {message}")]
    InvalidBinaryOperation { message: String },
    #[error("Invalid unary operation: {message}")]
    InvalidUnaryOperation { message: String },
    #[error("Cyclic type definition: {name}")]
    CyclicTypeDefinition { name: String },
    #[error("Invalid literal: {message}")]
    InvalidLiteral { message: String },
    #[error("Invalid variable expression: {message}")]
    InvalidVariableExpression { message: String },
    #[error("Invalid grouped expression: {message}")]
    InvalidGroupedExpression { message: String },
    #[error("Invalid call expression: {message}")]
    InvalidCallExpression { message: String },
    #[error("Invalid access expression: {message}")]
    InvalidAccessExpression { message: String },
    #[error("Invalid index expression: {message}")]
    InvalidIndexExpression { message: String },
    #[error("Invalid parameter: {message}")]
    InvalidParameter { message: String },
    #[error("Invalid prototype: {message}")]
    InvalidPrototype { message: String },
    #[error("Invalid function: {message}")]
    InvalidFunction { message: String },
    #[error("Invalid method: {message}")]
    InvalidMethod { message: String },
    #[error("Invalid struct body: {message}")]
    InvalidStructBody { message: String },
    #[error("Invalid struct statement: {message}")]
    InvalidStructStatement { message: String },
    #[error("Invalid top level statement: {message}")]
    InvalidTopLevelStatement { message: String },
    #[error("Invalid statement: {message}")]
    InvalidStatement { message: String },
    #[error("Invalid program: {message}")]
    InvalidProgram { message: String },
    #[error("Other semantic error: {message}")]
    Other { message: String },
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

impl IntoDiagnosticReport for Located<SemanticError> {
    fn to_diagnostic_report(self) -> Report<'static, SimpleSpan> {
        if let SemanticError::UseAfterMove { moved_at, .. } = &self.value {
            return error_report(self.span)
                .with_message(self.value.to_string())
                .with_label(Label::new(*moved_at).with_message("Ownership moved here"))
                .with_label(Label::new(self.span).with_message("Used after move"))
                .finish();
        }
        let message = self.value.to_string();
        error_report(self.span)
            .with_message(message)
            .with_label(Label::new(self.span).with_message("Here"))
            .finish()
    }
}

#[derive(Debug, Error, Clone)]
pub enum IRError {
    #[error("Undefined variable: {name}")]
    UndefinedVariable { name: String },
    #[error("Undefined block: {name}")]
    UndefinedBlock { name: String },
    #[error("Undefined function: {name}")]
    UndefinedFunction { name: String },
    #[error("Unsupported operation: {message}")]
    UnsupportedOperation { message: String },
    #[error("Invalid IR: {message}")]
    InvalidIR { message: String },
    #[error("Other IR error: {message}")]
    Other { message: String },
}

impl IntoDiagnosticReport for Located<IRError> {
    fn to_diagnostic_report(self) -> Report<'static, SimpleSpan> {
        let message = self.value.to_string();
        error_report(self.span)
            .with_message(message)
            .with_label(Label::new(self.span).with_message("Here"))
            .finish()
    }
}

#[derive(Debug, Error, Clone)]
pub enum CodegenError {
    #[error("Undefined variable: {name}")]
    UndefinedVariable { name: String },
    #[error("Undefined block: {name}")]
    UndefinedBlock { name: String },
    #[error("Undefined function: {name}")]
    UndefinedFunction { name: String },
    #[error("Unsupported operation: {message}")]
    UnsupportedOperation { message: String },
    #[error("Emission error: {message}")]
    EmissionError { message: String },
    #[error("Function compilation error: {message}")]
    FunctionCompilationError { message: String },
    #[error("Semantic processing failure: {message}")]
    SemanticProcessingFailure { message: String },
    #[error("Field not found: {struct_name}.{field_name}")]
    FieldNotFound {
        struct_name: String,
        field_name: String,
    },
    #[error("Other codegen error: {message}")]
    Other { message: String },
}

impl IntoDiagnosticReport for Located<CodegenError> {
    fn to_diagnostic_report(self) -> Report<'static, SimpleSpan> {
        let message = self.value.to_string();
        error_report(self.span)
            .with_message(message)
            .with_label(Label::new(self.span).with_message("Here"))
            .finish()
    }
}
