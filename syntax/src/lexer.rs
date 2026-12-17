use logos::Logos;

// The token enum
#[derive(Logos, Debug, PartialEq, Clone)]
#[logos(skip r"[ \t\r\n\f]+")]
#[logos(skip r"//[^\n]*")]
#[logos(skip r"/\*[^*]*\*+(?:[^/*][^*]*\*+)*/")]
pub enum Token {
    // Keywords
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
    #[token("ret")]
    Ret,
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

    #[regex(r"[0-9]+\.[0-9]+", |lex| lex.slice().parse().ok())]
    Float(f64),

    #[regex(r"[0-9]+", |lex| lex.slice().parse().ok())]
    Int(i64),

    #[token("true", |_| true)]
    #[token("false", |_| false)]
    Bool(bool),

    #[regex(r#""([^"\\\x00-\x1F]|\\(["\\bnfrt/]|u[a-fA-F0-9]{4}))*""#, |lex| serde_json::from_str::<String>(lex.slice()).ok())]
    String(String),
}

// The lexer that will be used by LALRPOP
pub struct Lexer<'input> {
    lexer: logos::SpannedIter<'input, Token>,
}

impl<'input> Lexer<'input> {
    pub fn new(input: &'input str) -> Self {
        Self {
            lexer: Token::lexer(input).spanned(),
        }
    }
}

// Implement the iterator trait for the lexer
impl<'input> Iterator for Lexer<'input> {
    type Item = Result<(usize, Token, usize), errors::LexerError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.lexer.next().map(|(token, span)| {
            if let Ok(token) = token {
                Ok((span.start, token, span.end))
            } else {
                Err(errors::LexerError::InvalidToken(span.start, span.end))
            }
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
