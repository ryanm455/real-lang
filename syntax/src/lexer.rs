use logos::Logos;
use symbols::interner::Symbol;

#[derive(Logos, Debug, PartialEq, Clone)]
#[logos(skip r"[ \t\r\n\f]+")]
#[logos(skip r"//[^\n]*")]
#[logos(skip r"/\*[^*]*\*+(?:[^/*][^*]*\*+)*/")]
pub enum Token {
    // Keywords
    #[token("import")]
    Import,
    #[token("from")]
    From,
    #[token("fn")]
    Fn,
    #[token("extern")]
    Extern,
    #[token("let")]
    Let,
    #[token("mut")]
    Mut,
    #[token("consuming")]
    Consuming,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("while")]
    While,
    #[token("for")]
    For,
    #[token("in")]
    In,
    #[token("ret")]
    Ret,
    #[token("try")]
    Try,
    #[token("break")]
    Break,
    #[token("continue")]
    Continue,
    #[token("enum")]
    Enum,
    #[token("case")]
    Case,
    #[token("match")]
    Match,
    #[token("=>")]
    FatArrow,
    #[token("?")]
    Question,
    #[token("struct")]
    Struct,
    #[token("new")]
    New,
    #[token("type")]
    Type,
    #[token("Nil")]
    Nil,
    #[token("pub")]
    Pub,
    #[token("static")]
    Static,
    #[token("impl")]
    Impl,
    #[token("where")]
    Where,
    #[token("protocol")]
    Protocol,

    // Punctuation
    #[token("->")]
    Arrow,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token(",")]
    Comma,
    #[token(";")]
    Semicolon,
    #[token("::")]
    DoubleColon,
    #[token(":")]
    Colon,
    #[token(".")]
    Dot,

    // Operators
    #[token("||")]
    Or,
    #[token("&&")]
    And,
    #[token("==")]
    Eq,
    #[token("=")]
    Assign,
    #[token("!=")]
    Ne,
    #[token(">=")]
    Ge,
    #[token("<=")]
    Le,
    #[token(">")]
    Gt,
    #[token("<")]
    Lt,
    #[token("+")]
    Add,
    #[token("-")]
    Sub,
    #[token("*")]
    Mul,
    #[token("/")]
    Div,
    #[token("%")]
    Mod,
    #[token("+=")]
    AddAssign,
    #[token("-=")]
    SubAssign,
    #[token("*=")]
    MulAssign,
    #[token("/=")]
    DivAssign,
    #[token("!")]
    Not,

    // Literals and Identifiers
    #[regex(r"(\p{XID_Start}|_)\p{XID_Continue}*", |lex| Symbol::intern(lex.slice()))]
    Ident(Symbol),

    #[regex(r"([0-9]+\.[0-9]+([eE][+-]?[0-9]+)?|[0-9]+[eE][+-]?[0-9]+)", |lex| lex.slice().parse::<f64>().ok().filter(|value| value.is_finite()))]
    Float(f64),

    #[regex(r"[0-9]+", |lex| lex.slice().parse().ok())]
    Int(i64),

    #[token("true", |_| true)]
    #[token("false", |_| false)]
    Bool(bool),

    // The wrapper scans text until the closing quote or an interpolation.
    #[token("\"")]
    Quote,
    String(String),
    StringStart(String),
    StringMiddle(String),
    StringEnd(String),
}

type Spanned = Result<(usize, Token, usize), errors::LexerError>;

pub struct Lexer<'input> {
    lexer: logos::Lexer<'input, Token>,
    // Each open interpolation tracks ordinary parentheses in its expression.
    interpolation: Vec<usize>,
}

impl<'input> Lexer<'input> {
    pub fn new(input: &'input str) -> Self {
        Self {
            lexer: Token::lexer(input),
            interpolation: Vec::new(),
        }
    }

    fn string_segment(&mut self, first: bool) -> Spanned {
        let start = self.lexer.span().start;
        let text = self.lexer.remainder();
        let mut chars = text.char_indices();
        while let Some((i, ch)) = chars.next() {
            let more = match ch {
                '"' => false,
                '\\' if chars.next().is_some_and(|(_, next)| next == '(') => true,
                _ => continue,
            };
            // Decode each segment independently with the same JSON escape rules.
            let end = start + 1 + i + if more { 2 } else { 1 };
            self.lexer.bump(end - start - 1);
            let value = if first && !more {
                serde_json::from_str(self.lexer.slice())
            } else {
                serde_json::from_str(&format!("\"{}\"", &text[..i]))
            }
            .map_err(|_| errors::LexerError::InvalidToken(start, end))?;
            if more {
                self.interpolation.push(0);
            }
            let token = match (first, more) {
                (true, false) => Token::String(value),
                (true, true) => Token::StringStart(value),
                (false, true) => Token::StringMiddle(value),
                (false, false) => Token::StringEnd(value),
            };
            return Ok((start, token, end));
        }
        self.lexer.bump(text.len());
        Err(errors::LexerError::InvalidToken(
            start,
            start + 1 + text.len(),
        ))
    }
}

impl Iterator for Lexer<'_> {
    type Item = Spanned;

    fn next(&mut self) -> Option<Self::Item> {
        let token = self.lexer.next()?;
        let span = self.lexer.span();
        Some(match (token, self.interpolation.last_mut()) {
            (Ok(Token::Quote), _) => self.string_segment(true),
            (Ok(Token::LParen), Some(depth)) => {
                *depth += 1;
                Ok((span.start, Token::LParen, span.end))
            }
            (Ok(Token::RParen), Some(0)) => {
                self.interpolation.pop();
                self.string_segment(false)
            }
            (Ok(Token::RParen), Some(depth)) => {
                *depth -= 1;
                Ok((span.start, Token::RParen, span.end))
            }
            (Ok(token), _) => Ok((span.start, token, span.end)),
            (Err(_), _) => Err(errors::LexerError::InvalidToken(span.start, span.end)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Lexer, Token};
    use symbols::interner::Symbol;

    fn id(name: &str) -> Token {
        Token::Ident(Symbol::intern(name))
    }

    fn assert_tokens(input: &str, expected: Vec<Token>) {
        let actual: Vec<Token> = Lexer::new(input).map(|item| item.unwrap().1).collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn test_nothing_newlines() {
        assert_tokens("\n\n\n\n\n", vec![]);
    }

    #[test]
    fn test_simple_assignment() {
        assert_tokens(
            "let a = 10;",
            vec![
                Token::Let,
                id("a"),
                Token::Assign,
                Token::Int(10),
                Token::Semicolon,
            ],
        );
    }

    #[test]
    fn test_std_int_rl_snippet() {
        let input = r#"
struct Int {
    let value: Builtin.Int64;
    pub fn plus(self: Int, other: Int) -> Int {
        ret new Int { value: Builtin.int64_add(self.value, other.value) };
    }
}
"#;
        use Token::*;
        assert_tokens(
            input,
            vec![
                Struct,
                id("Int"),
                LBrace,
                Let,
                id("value"),
                Colon,
                id("Builtin"),
                Dot,
                id("Int64"),
                Semicolon,
                Pub,
                Fn,
                id("plus"),
                LParen,
                id("self"),
                Colon,
                id("Int"),
                Comma,
                id("other"),
                Colon,
                id("Int"),
                RParen,
                Arrow,
                id("Int"),
                LBrace,
                Ret,
                New,
                id("Int"),
                LBrace,
                id("value"),
                Colon,
                id("Builtin"),
                Dot,
                id("int64_add"),
                LParen,
                id("self"),
                Dot,
                id("value"),
                Comma,
                id("other"),
                Dot,
                id("value"),
                RParen,
                RBrace,
                Semicolon,
                RBrace,
                RBrace,
            ],
        );
    }

    #[test]
    fn test_test_rl_snippet() {
        let input = "\nlet a: Int = 10;\nlet b: Int = 20;\nlet c: Int = a + b;\n";
        use Token::*;
        assert_tokens(
            input,
            vec![
                Let,
                id("a"),
                Colon,
                id("Int"),
                Assign,
                Int(10),
                Semicolon,
                Let,
                id("b"),
                Colon,
                id("Int"),
                Assign,
                Int(20),
                Semicolon,
                Let,
                id("c"),
                Colon,
                id("Int"),
                Assign,
                id("a"),
                Add,
                id("b"),
                Semicolon,
            ],
        );
    }

    #[test]
    fn test_comments_and_whitespace() {
        let input = r#"
// This is a single-line comment
let x = 1 + 2; // Another comment
/*
    This is a multi-line comment
    with multiple lines.
*/
let y = 3;
"#;
        use Token::*;
        assert_tokens(
            input,
            vec![
                Let,
                id("x"),
                Assign,
                Int(1),
                Add,
                Int(2),
                Semicolon,
                Let,
                id("y"),
                Assign,
                Int(3),
                Semicolon,
            ],
        );
    }

    #[test]
    fn test_complex_expression() {
        use Token::*;
        assert_tokens(
            "((10 + 5) * 2) / (3 - 1)",
            vec![
                LParen,
                LParen,
                Int(10),
                Add,
                Int(5),
                RParen,
                Mul,
                Int(2),
                RParen,
                Div,
                LParen,
                Int(3),
                Sub,
                Int(1),
                RParen,
            ],
        );
    }

    #[test]
    fn test_turbofish() {
        use Token::*;
        assert_tokens(
            "foo::<bar>()",
            vec![id("foo"), DoubleColon, Lt, id("bar"), Gt, LParen, RParen],
        );
    }
}
