pub mod ast;
pub mod lexer;
pub mod modules;
pub mod ty;
pub mod type_provider;
pub mod visit;

use ast::{SourceUnit, Stmt};
use errors::{FileId, LexerError, Located, SimpleSpan, SyntaxError};
use lalrpop_util::lalrpop_mod;
use type_provider::TypeStorage;

// LALRPOP inserts a blank line before its generated __ToTriple trait.
lalrpop_mod!(
    #[allow(clippy::empty_line_after_outer_attr)]
    grammar
);

type ParseResult = Result<(Vec<Stmt>, TypeStorage), Located<SyntaxError>>;

pub fn parse(filename: &'static str, source: &str, type_store: TypeStorage) -> ParseResult {
    parse_source(filename, source, type_store, SourceOrigin::User)
}

/// Only the compiler's embedded sources are trusted. A filename never grants access.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SourceOrigin {
    User,
    StandardLibrary,
}

pub fn parse_source(
    filename: &'static str,
    source: &str,
    type_store: TypeStorage,
    origin: SourceOrigin,
) -> ParseResult {
    let (unit, types) = parse_unit(filename, source, type_store, origin)?;
    if let Some(import) = unit.imports.first() {
        return Err(Located::new(
            SyntaxError {
                message: "Imports require the multi-file compiler driver".into(),
            },
            import.span,
        ));
    }
    Ok((unit.statements, types))
}

pub fn parse_unit(
    filename: &'static str,
    source: &str,
    mut type_store: TypeStorage,
    origin: SourceOrigin,
) -> Result<(SourceUnit, TypeStorage), Located<SyntaxError>> {
    let file_id = FileId::new(filename);
    if origin == SourceOrigin::StandardLibrary {
        type_store.mark_stdlib_file(file_id);
    }
    let parser = grammar::ProgramParser::new();
    let lexer = lexer::Lexer::new(source).map(|token| {
        if origin == SourceOrigin::User
            && let Ok((start, lexer::Token::Ident(name), end)) = &token
            && (name.as_str() == "Builtin" || name.as_str().starts_with("Builtin_"))
        {
            return Err(LexerError::PrivateBuiltin(*start, *end));
        }
        token
    });

    let ast = parser
        .parse(file_id, &mut type_store, lexer)
        .map_err(|err| {
            let (message, span) = match err {
                lalrpop_util::ParseError::InvalidToken { location } => (
                    "Invalid token".to_string(),
                    SimpleSpan::new(location, location + 1, file_id),
                ),
                lalrpop_util::ParseError::UnrecognizedEof { location, expected } => (
                    format!(
                        "Unexpected end of file, expected one of: {}",
                        expected.join(", ")
                    ),
                    SimpleSpan::new(location, location, file_id),
                ),
                lalrpop_util::ParseError::UnrecognizedToken { token, expected } => (
                    format!(
                        "Unexpected token: {:?}, expected one of: {}",
                        token.1,
                        expected.join(", ")
                    ),
                    SimpleSpan::new(token.0, token.2, file_id),
                ),
                lalrpop_util::ParseError::ExtraToken { token } => (
                    format!("Extra token: {:?}", token.1),
                    SimpleSpan::new(token.0, token.2, file_id),
                ),
                lalrpop_util::ParseError::User {
                    error: error @ (LexerError::PrivateBuiltin(start, end) | LexerError::InvalidToken(start, end)),
                } => (error.to_string(), SimpleSpan::new(start, end, file_id)),
            };
            Located::new(SyntaxError { message }, span)
        })?;

    Ok((ast, type_store))
}
