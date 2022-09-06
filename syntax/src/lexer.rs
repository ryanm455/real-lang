use std::fmt;

use chumsky::{prelude::*, text::*};

use crate::Token;

pub type Span = std::ops::Range<usize>;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    Str,
    Int,
    Float,
    Bool,
    Char,
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Str => write!(f, "str"),
            Type::Int => write!(f, "int"),
            Type::Float => write!(f, "float"),
            Type::Bool => write!(f, "bool"),
            Type::Char => write!(f, "char"),
        }
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::Fn => write!(f, "fn"),
            Token::Let => write!(f, "let"),
            Token::Ret => write!(f, "ret"),
            Token::If => write!(f, "if"),
            Token::Else => write!(f, "else"),
            Token::Extern => write!(f, "extern"),
            Token::Variadic => write!(f, "..."),
            Token::While => write!(f, "while"),
            Token::For => write!(f, "for"),
            Token::Break => write!(f, "break"),
            Token::Continue => write!(f, "continue"),
            Token::Import => write!(f, "import"),
            Token::As => write!(f, "as"),
            Token::Pub => write!(f, "pub"),
            Token::Then => write!(f, "then"),
            Token::Bool(i) => write!(f, "{}", i),
            Token::Int(i) => write!(f, "{}", i),
            Token::Float(i) => write!(f, "{}", i),
            Token::Str(i) => write!(f, "{}", i),
            Token::Char(i) => write!(f, "{}", i),
            Token::Op(i) => write!(f, "{}", i),
            Token::Ctrl(i) => write!(f, "{}", i),
            Token::Ident(i) => write!(f, "{}", i),
            Token::Type(i) => write!(f, "{}", i),
        }
    }
}

pub fn lexer() -> impl Parser<char, Vec<(Token, Span)>, Error = Simple<char>> {
    let str_escape = just('\\').ignore_then(
        just('\\')
            .or(just('/'))
            .or(just('"'))
            .or(just('n').to('\n'))
            .or(just('r').to('\r'))
            .or(just('t').to('\t'))
            .or(just('b').to('\x08'))
            .or(just('f').to('\x0C'))
            .or(just('x').then(just('1')).then(just('B')).to('\x1B'))
            .or(just('u')
                .ignore_then(
                    filter(|f: &char| (*f).is_alphanumeric())
                        .repeated()
                        .exactly(4)
                        .collect::<String>(),
                )
                .map(|uni| char::from_u32(u32::from_str_radix(&uni, 16).unwrap()).unwrap())),
    );

    let ctrl_op = choice((
        int(10)
            .chain::<char, _, _>(just('.').chain(digits(10)))
            .collect::<String>()
            .map(Token::Float),
        int::<_, Simple<char>>(10).map(Token::Int),
        just('"')
            .ignore_then(
                filter(|f| *f != '"' && *f != '\\')
                    .or(str_escape)
                    .repeated(),
            )
            .then_ignore(just('"'))
            .collect::<String>()
            .map(Token::Str),
        just("'")
            .ignore_then(filter(|f| *f != '\\').or(str_escape))
            .then_ignore(just("'"))
            .map(Token::Char),
        just("...").to(Token::Variadic),
        one_of("*&").map(|c: char| Token::Op(c.to_string())),
        one_of("+-/=><!|") // maybe not repeated test! TODO
            .repeated()
            .at_least(1)
            .collect::<String>()
            .map(Token::Op),
        one_of("()[]{};:,.?").map(|c| Token::Ctrl(c)),
    ));

    let keywords = choice((
        keyword("extern").to(Token::Extern),
        keyword("fn").to(Token::Fn),
        keyword("let").to(Token::Let),
        keyword("ret").to(Token::Ret),
        keyword("if").to(Token::If),
        keyword("else").to(Token::Else),
        keyword("while").to(Token::While),
        keyword("for").to(Token::For),
        keyword("break").to(Token::Break),
        keyword("continue").to(Token::Continue),
        keyword("import").to(Token::Import),
        keyword("as").to(Token::As),
        keyword("pub").to(Token::Pub),
        keyword("then").to(Token::Then),
        keyword("true").to(Token::Bool(true)),
        keyword("false").to(Token::Bool(false)),
        keyword("str").to(Token::Type(Type::Str)),
        keyword("int").to(Token::Type(Type::Int)),
        keyword("float").to(Token::Type(Type::Float)),
        keyword("bool").to(Token::Type(Type::Bool)),
        keyword("char").to(Token::Type(Type::Char)),
    ));

    let token = keywords.or(ctrl_op).or(ident().map(Token::Ident));

    let comment = just("//").then(take_until(just("\n"))).padded().repeated();

    token
        .recover_with(skip_then_retry_until([]))
        .map_with_span(|tok, span| (tok, span))
        .padded_by(comment)
        .padded()
        .repeated()
}

#[cfg(test)]
mod tests {
    use chumsky::Parser;

    use crate::lexer::Token;

    use super::lexer;

    #[test]
    fn ansi_codes() {
        let text = r#""\x1B[31m" "\n\x1B[31m" "\x1B[31m\n""#;

        let (tokens, _) = lexer().parse_recovery(text);

        assert_eq!(
            tokens.and_then(|toks| Some(toks.into_iter().map(|tok| tok.0).collect::<Vec<Token>>())),
            Some(vec![
                Token::Str("\x1B[31m".to_string()),
                Token::Str("\n\x1B[31m".to_string()),
                Token::Str("\x1B[31m\n".to_string()),
            ])
        );
    }

    #[test]
    fn r#char() {
        let text = r#"'h' '\n' '\u0000' '1'"#;

        let (tokens, _) = lexer().parse_recovery(text);

        assert_eq!(
            tokens.and_then(|toks| Some(toks.into_iter().map(|tok| tok.0).collect::<Vec<Token>>())),
            Some(vec![
                Token::Char('h'),
                Token::Char('\n'),
                Token::Char('\u{0000}'),
                Token::Char('1'),
            ])
        );
    }

    #[test]
    fn string_and_number() {
        let text = r#"
        "Hello" 23 123.23
        "#;
        let (tokens, _) = lexer().parse_recovery(text);

        assert_eq!(
            tokens.and_then(|toks| Some(toks.into_iter().map(|tok| tok.0).collect::<Vec<Token>>())),
            Some(vec![
                Token::Str("Hello".to_string()),
                Token::Int("23".to_string()),
                Token::Float("123.23".to_string())
            ])
        );
    }

    #[test]
    fn function() {
        let text = r#"
        fn hello(name) {
            print("Hello, {}", name);
        }

        hello("John");
        "#;
        let (tokens, _) = lexer().parse_recovery(text);

        assert_eq!(
            tokens.and_then(|toks| Some(toks.into_iter().map(|tok| tok.0).collect::<Vec<Token>>())),
            Some(vec![
                Token::Fn,
                Token::Ident("hello".to_string()),
                Token::Ctrl('('),
                Token::Ident("name".to_string()),
                Token::Ctrl(')'),
                Token::Ctrl('{'),
                Token::Ident("print".to_string()),
                Token::Ctrl('('),
                Token::Str("Hello, {}".to_string()),
                Token::Ctrl(','),
                Token::Ident("name".to_string()),
                Token::Ctrl(')'),
                Token::Ctrl(';'),
                Token::Ctrl('}'),
                Token::Ident("hello".to_string()),
                Token::Ctrl('('),
                Token::Str("John".to_string()),
                Token::Ctrl(')'),
                Token::Ctrl(';'),
            ])
        );
    }
}
