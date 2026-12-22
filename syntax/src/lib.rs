pub mod ast;
pub mod lexer;
pub mod modules;
pub mod ty;
pub mod type_provider;
pub mod visit;

use ast::{SourceUnit, Stmt};
use errors::{Diagnostic, FileId, LexerError, SimpleSpan};
use lalrpop_util::lalrpop_mod;
use type_provider::TypeStorage;

// LALRPOP inserts a blank line before its generated __ToTriple trait.
lalrpop_mod!(
    #[allow(clippy::empty_line_after_outer_attr)]
    grammar
);

/// Names reserved for compiler-private standard library intrinsics and fields.
pub fn is_private_builtin(name: &str) -> bool {
    name == "Builtin" || name.starts_with("Builtin_")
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
) -> Result<(Vec<Stmt>, TypeStorage), Diagnostic> {
    let (unit, types) = parse_unit(filename, source, type_store, origin)?;
    if let Some(import) = unit.imports.first() {
        return Err(Diagnostic::error(
            import.span,
            "Imports require the multi-file compiler driver",
        ));
    }
    Ok((unit.statements, types))
}

pub fn parse_unit(
    filename: &'static str,
    source: &str,
    mut type_store: TypeStorage,
    origin: SourceOrigin,
) -> Result<(SourceUnit, TypeStorage), Diagnostic> {
    let file_id = FileId::new(filename);
    if origin == SourceOrigin::StandardLibrary {
        type_store.mark_stdlib_file(file_id);
    }
    let parser = grammar::ProgramParser::new();
    let lexer = lexer::Lexer::new(source).map(|token| {
        if origin == SourceOrigin::User
            && let Ok((start, lexer::Token::Ident(name), end)) = &token
            && is_private_builtin(name.as_str())
        {
            return Err(LexerError::PrivateBuiltin(*start, *end));
        }
        token
    });

    let ast = parser
        .parse(file_id, &mut type_store, lexer)
        .map_err(|err| {
            use lalrpop_util::ParseError;

            let (message, span, summary) = match err {
                ParseError::InvalidToken { location } => (
                    "Invalid token".to_string(),
                    SimpleSpan::new(location, location + 1, file_id),
                    None,
                ),
                ParseError::UnrecognizedEof { location, expected } => (
                    format!(
                        "Unexpected end of file, expected one of: {}",
                        expected.join(", ")
                    ),
                    SimpleSpan::new(location, location, file_id),
                    Some(concise_expected("Unexpected end of file", &expected)),
                ),
                ParseError::UnrecognizedToken { token, expected } => {
                    let span = SimpleSpan::new(token.0, token.2, file_id);
                    let text = source.get(token.0..token.2).unwrap_or("");
                    let excerpt: String = text.chars().take(24).collect();
                    let suffix = if excerpt.len() < text.len() {
                        "…"
                    } else {
                        ""
                    };
                    (
                        format!(
                            "Unexpected token: {:?}, expected one of: {}",
                            token.1,
                            expected.join(", ")
                        ),
                        span,
                        Some(concise_expected(
                            &format!("Unexpected token {excerpt:?}{suffix}"),
                            &expected,
                        )),
                    )
                }
                ParseError::ExtraToken { token } => (
                    format!("Extra token: {:?}", token.1),
                    SimpleSpan::new(token.0, token.2, file_id),
                    None,
                ),
                ParseError::User { error } => (error.to_string(), error.span(file_id), None),
            };
            let diagnostic = Diagnostic::error(span, message);
            match summary {
                Some(summary) => diagnostic.with_summary(summary),
                None => diagnostic,
            }
        })?;

    Ok((ast, type_store))
}

fn concise_expected(unexpected: &str, expected: &[String]) -> String {
    if expected.is_empty() {
        return unexpected.to_owned();
    }
    let mut labels: Vec<_> = expected.iter().map(String::as_str).collect();
    // A delimiter is often useful when a token on the following line triggered
    // the error. List valid alternatives; do not assert a delimiter is missing.
    labels.sort_by_key(|label| match *label {
        "\";\"" => 0,
        "\")\"" | "\"]\"" | "\"}\"" | "\",\"" => 1,
        _ => 2,
    });
    let omitted = labels.len().saturating_sub(4);
    labels.truncate(4);
    let alternatives = labels.join(", ");
    if omitted > 0 {
        format!("{unexpected}; expected {alternatives} or {omitted} other alternatives")
    } else {
        format!("{unexpected}; expected {alternatives}")
    }
}
