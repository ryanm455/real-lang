use logos::Logos;

// The token enum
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
    #[regex(r"(\p{XID_Start}|_)\p{XID_Continue}*", |lex| lex.slice().to_string())]
    Ident(String),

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

    fn assert_tokens(input: &str, expected_tokens: Vec<Token>) {
        let lexer = Lexer::new(input);
        let actual_tokens: Vec<Token> = lexer.map(|item| item.unwrap().1).collect();
        assert_eq!(actual_tokens, expected_tokens);
    }

    #[test]
    fn test_nothing_newlines() {
        let input = r#"




"#;
        let expected = vec![];
        assert_tokens(input, expected);
    }

    #[test]
    fn test_simple_assignment() {
        let input = "let a = 10;";
        let expected = vec![
            Token::Let,
            Token::Ident("a".to_string()),
            Token::Assign,
            Token::Int(10),
            Token::Semicolon,
        ];
        assert_tokens(input, expected);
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
        let expected = vec![
            Token::Struct,
            Token::Ident("Int".to_string()),
            Token::LBrace,
            Token::Let,
            Token::Ident("value".to_string()),
            Token::Colon,
            Token::Ident("Builtin".to_string()),
            Token::Dot,
            Token::Ident("Int64".to_string()),
            Token::Semicolon,
            Token::Pub,
            Token::Fn,
            Token::Ident("plus".to_string()),
            Token::LParen,
            Token::Ident("self".to_string()),
            Token::Colon,
            Token::Ident("Int".to_string()),
            Token::Comma,
            Token::Ident("other".to_string()),
            Token::Colon,
            Token::Ident("Int".to_string()),
            Token::RParen,
            Token::Arrow,
            Token::Ident("Int".to_string()),
            Token::LBrace,
            Token::Ret,
            Token::New,
            Token::Ident("Int".to_string()),
            Token::LBrace,
            Token::Ident("value".to_string()),
            Token::Colon,
            Token::Ident("Builtin".to_string()),
            Token::Dot,
            Token::Ident("int64_add".to_string()),
            Token::LParen,
            Token::Ident("self".to_string()),
            Token::Dot,
            Token::Ident("value".to_string()),
            Token::Comma,
            Token::Ident("other".to_string()),
            Token::Dot,
            Token::Ident("value".to_string()),
            Token::RParen,
            Token::RBrace,
            Token::Semicolon,
            Token::RBrace,
            Token::RBrace,
        ];
        assert_tokens(input, expected);
    }

    #[test]
    fn test_test_rl_snippet() {
        let input = r#"
let a: Int = 10;
let b: Int = 20;
let c: Int = a + b;
"#;
        let expected = vec![
            Token::Let,
            Token::Ident("a".to_string()),
            Token::Colon,
            Token::Ident("Int".to_string()),
            Token::Assign,
            Token::Int(10),
            Token::Semicolon,
            Token::Let,
            Token::Ident("b".to_string()),
            Token::Colon,
            Token::Ident("Int".to_string()),
            Token::Assign,
            Token::Int(20),
            Token::Semicolon,
            Token::Let,
            Token::Ident("c".to_string()),
            Token::Colon,
            Token::Ident("Int".to_string()),
            Token::Assign,
            Token::Ident("a".to_string()),
            Token::Add,
            Token::Ident("b".to_string()),
            Token::Semicolon,
        ];
        assert_tokens(input, expected);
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
        let expected = vec![
            Token::Let,
            Token::Ident("x".to_string()),
            Token::Assign,
            Token::Int(1),
            Token::Add,
            Token::Int(2),
            Token::Semicolon,
            Token::Let,
            Token::Ident("y".to_string()),
            Token::Assign,
            Token::Int(3),
            Token::Semicolon,
        ];
        assert_tokens(input, expected);
    }

    #[test]
    fn test_complex_expression() {
        let input = "((10 + 5) * 2) / (3 - 1)";
        let expected = vec![
            Token::LParen,
            Token::LParen,
            Token::Int(10),
            Token::Add,
            Token::Int(5),
            Token::RParen,
            Token::Mul,
            Token::Int(2),
            Token::RParen,
            Token::Div,
            Token::LParen,
            Token::Int(3),
            Token::Sub,
            Token::Int(1),
            Token::RParen,
        ];
        assert_tokens(input, expected);
    }

    #[test]
    fn test_turbofish() {
        let input = "foo::<bar>()";
        let expected = vec![
            Token::Ident("foo".to_string()),
            Token::DoubleColon,
            Token::Lt,
            Token::Ident("bar".to_string()),
            Token::Gt,
            Token::LParen,
            Token::RParen,
        ];
        assert_tokens(input, expected);
    }
}
