pub mod ast;

pub mod lexer;
pub mod modules;
pub mod ty;
pub mod type_provider;

use ast::{SourceUnit, Stmt};
use errors::FileId;
use lalrpop_util::lalrpop_mod;
use type_provider::TypeStorage;

// LALRPOP inserts a blank line before its generated __ToTriple trait.
lalrpop_mod!(
    #[allow(clippy::empty_line_after_outer_attr)]
    grammar
);

pub fn parse(filename: &'static str, source: &str, type_store: TypeStorage) -> ParseResult {
    parse_source(filename, source, type_store, SourceOrigin::User)
}

type ParseResult = Result<(Vec<Stmt>, TypeStorage), errors::Located<errors::SyntaxError>>;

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
        return Err(errors::Located::new(
            errors::SyntaxError {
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
) -> Result<(SourceUnit, TypeStorage), errors::Located<errors::SyntaxError>> {
    let file_id = FileId::new(filename);
    if origin == SourceOrigin::StandardLibrary {
        type_store.mark_stdlib_file(file_id);
    }
    let parser = grammar::ProgramParser::new();
    let lexer = lexer::Lexer::new(source).map(|token| {
        if origin == SourceOrigin::User
            && let Ok((start, lexer::Token::Ident(name), end)) = &token
            && (name == "Builtin" || name.starts_with("Builtin_"))
        {
            return Err(errors::LexerError::PrivateBuiltin(*start, *end));
        }
        token
    });

    let ast = parser
        .parse(file_id, &mut type_store, lexer)
        .map_err(|err| {
            let (message, span) = match err {
                lalrpop_util::ParseError::InvalidToken { location } => (
                    "Invalid token".to_string(),
                    errors::SimpleSpan::new(location, location + 1, file_id),
                ),
                lalrpop_util::ParseError::UnrecognizedEof { location, expected } => (
                    format!(
                        "Unexpected end of file, expected one of: {}",
                        expected.join(", ")
                    ),
                    errors::SimpleSpan::new(location, location, file_id),
                ),
                lalrpop_util::ParseError::UnrecognizedToken { token, expected } => (
                    format!(
                        "Unexpected token: {:?}, expected one of: {}",
                        token.1,
                        expected.join(", ")
                    ),
                    errors::SimpleSpan::new(token.0, token.2, file_id),
                ),
                lalrpop_util::ParseError::ExtraToken { token } => (
                    format!("Extra token: {:?}", token.1),
                    errors::SimpleSpan::new(token.0, token.2, file_id),
                ),
                lalrpop_util::ParseError::User {
                    error:
                        error @ (errors::LexerError::PrivateBuiltin(start, end)
                        | errors::LexerError::InvalidToken(start, end)),
                } => (
                    error.to_string(),
                    errors::SimpleSpan::new(start, end, file_id),
                ),
                lalrpop_util::ParseError::User { error } => (
                    format!("Lexer error: {:?}", error),
                    errors::SimpleSpan::new(0, 0, file_id),
                ),
            };

            errors::Located::new(errors::SyntaxError { message }, span)
        })?;

    Ok((ast, type_store))
}
