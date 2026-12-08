use thiserror::Error;

#[derive(Debug, Error)]
pub enum LexError {
    #[error("KQL lex error at line {line}, column {col}: {message}")]
    Invalid {
        line: usize,
        col: usize,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Ident(String),
    String(String),
    Int(i64),
    Real(f64),
    /// Timespan duration stored in milliseconds.
    Timespan(i64),

    // Punctuation & symbols
    Pipe,      // |
    Semi,      // ;
    Comma,     // ,
    Dot,       // .
    DotDot,    // ..
    LParen,    // (
    RParen,    // )
    LBracket,  // [
    RBracket,  // ]
    LBrace,    // {
    RBrace,    // }
    Colon,     // :

    // Operators
    Assign,    // =
    Eq,        // ==
    Neq,       // != or <>
    EqCi,      // =~
    NeqCi,     // !~
    Lt,        // <
    Le,        // <=
    Gt,        // >
    Ge,        // >=
    Plus,      // +
    Minus,     // -
    Star,      // *
    Slash,     // /
    Percent,   // %
    Bang,      // !
    Tilde,     // ~

    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

pub fn tokenize(input: &str) -> Result<Vec<Token>, LexError> {
    let mut chars = input.chars().peekable();
    let mut tokens = Vec::new();
    let mut line = 1usize;
    let mut col = 1usize;

    let advance = |chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
                   line: &mut usize,
                   col: &mut usize|
     -> Option<char> {
        let ch = chars.next()?;
        if ch == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += 1;
        }
        Some(ch)
    };

    while let Some(&ch) = chars.peek() {
        // Whitespace
        if ch.is_whitespace() {
            advance(&mut chars, &mut line, &mut col);
            continue;
        }

        let start_line = line;
        let start_col = col;

        // Comments: // ...
        if ch == '/' {
            let mut look = chars.clone();
            look.next();
            if look.peek() == Some(&'/') {
                while let Some(c) = advance(&mut chars, &mut line, &mut col) {
                    if c == '\n' {
                        break;
                    }
                }
                continue;
            }
            if look.peek() == Some(&'*') {
                advance(&mut chars, &mut line, &mut col);
                advance(&mut chars, &mut line, &mut col);
                let mut closed = false;
                while let Some(c) = advance(&mut chars, &mut line, &mut col) {
                    if c == '*' && chars.peek() == Some(&'/') {
                        advance(&mut chars, &mut line, &mut col);
                        closed = true;
                        break;
                    }
                }
                if !closed {
                    return Err(LexError::Invalid {
                        line: start_line,
                        col: start_col,
                        message: "unterminated block comment".to_string(),
                    });
                }
                continue;
            }
        }

        // Verbatim string literal: @"..." or @'...'
        if ch == '@' {
            let mut look = chars.clone();
            look.next();
            if matches!(look.peek(), Some(&'"') | Some(&'\'')) {
                advance(&mut chars, &mut line, &mut col); // @
                let quote = advance(&mut chars, &mut line, &mut col).unwrap();
                let mut s = String::new();
                let mut closed = false;
                while let Some(c) = advance(&mut chars, &mut line, &mut col) {
                    if c == quote {
                        if chars.peek() == Some(&quote) {
                            advance(&mut chars, &mut line, &mut col);
                            s.push(quote);
                        } else {
                            closed = true;
                            break;
                        }
                    } else {
                        s.push(c);
                    }
                }
                if !closed {
                    return Err(LexError::Invalid {
                        line: start_line,
                        col: start_col,
                        message: "unterminated verbatim string literal".to_string(),
                    });
                }
                tokens.push(Token {
                    kind: TokenKind::String(s),
                    line: start_line,
                    col: start_col,
                });
                continue;
            }
        }

        // Quoted string literal: "..." or '...'
        if ch == '"' || ch == '\'' {
            let quote = advance(&mut chars, &mut line, &mut col).unwrap();
            let mut s = String::new();
            let mut closed = false;
            while let Some(c) = advance(&mut chars, &mut line, &mut col) {
                if c == '\\' {
                    match advance(&mut chars, &mut line, &mut col) {
                        Some('n') => s.push('\n'),
                        Some('r') => s.push('\r'),
                        Some('t') => s.push('\t'),
                        Some('\\') => s.push('\\'),
                        Some('"') => s.push('"'),
                        Some('\'') => s.push('\''),
                        Some(other) => {
                            s.push('\\');
                            s.push(other);
                        }
                        None => break,
                    }
                } else if c == quote {
                    closed = true;
                    break;
                } else {
                    s.push(c);
                }
            }
            if !closed {
                return Err(LexError::Invalid {
                    line: start_line,
                    col: start_col,
                    message: "unterminated string literal".to_string(),
                });
            }
            tokens.push(Token {
                kind: TokenKind::String(s),
                line: start_line,
                col: start_col,
            });
            continue;
        }

        // Numbers and timespan literals (e.g. 42, 3.14, 7d, 1.5h, 500ms)
        if ch.is_ascii_digit() {
            let mut num = String::new();
            let mut is_float = false;
            while let Some(&c) = chars.peek() {
                if c.is_ascii_digit() {
                    num.push(advance(&mut chars, &mut line, &mut col).unwrap());
                } else if c == '.' {
                    let mut look = chars.clone();
                    look.next();
                    if look.peek().is_some_and(|n| n.is_ascii_digit()) && !is_float {
                        is_float = true;
                        num.push(advance(&mut chars, &mut line, &mut col).unwrap());
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }

            // Optional timespan suffix (d, h, m, s, ms, min, sec, hr, day, days)
            let mut suffix = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_ascii_alphabetic() {
                    suffix.push(advance(&mut chars, &mut line, &mut col).unwrap());
                } else {
                    break;
                }
            }

            if !suffix.is_empty() {
                let val: f64 = num.parse().map_err(|_| LexError::Invalid {
                    line: start_line,
                    col: start_col,
                    message: format!("invalid number '{num}'"),
                })?;
                let ms = match suffix.to_ascii_lowercase().as_str() {
                    "ms" => val,
                    "s" | "sec" => val * 1_000.0,
                    "m" | "min" => val * 60_000.0,
                    "h" | "hr" => val * 3_600_000.0,
                    "d" | "day" | "days" => val * 86_400_000.0,
                    _ => {
                        return Err(LexError::Invalid {
                            line: start_line,
                            col: start_col,
                            message: format!("unknown numeric/timespan suffix '{suffix}'"),
                        });
                    }
                };
                tokens.push(Token {
                    kind: TokenKind::Timespan(ms.round() as i64),
                    line: start_line,
                    col: start_col,
                });
            } else if is_float {
                let val: f64 = num.parse().map_err(|_| LexError::Invalid {
                    line: start_line,
                    col: start_col,
                    message: format!("invalid float '{num}'"),
                })?;
                tokens.push(Token {
                    kind: TokenKind::Real(val),
                    line: start_line,
                    col: start_col,
                });
            } else {
                let val: i64 = num.parse().map_err(|_| LexError::Invalid {
                    line: start_line,
                    col: start_col,
                    message: format!("invalid integer '{num}'"),
                })?;
                tokens.push(Token {
                    kind: TokenKind::Int(val),
                    line: start_line,
                    col: start_col,
                });
            }
            continue;
        }

        // Identifiers (including $title, $parent, $children, $file, $body)
        if ch.is_ascii_alphabetic() || ch == '_' || ch == '$' {
            let mut ident = String::new();
            ident.push(advance(&mut chars, &mut line, &mut col).unwrap());
            while let Some(&c) = chars.peek() {
                if c.is_ascii_alphanumeric() || c == '_' {
                    ident.push(advance(&mut chars, &mut line, &mut col).unwrap());
                } else {
                    break;
                }
            }
            tokens.push(Token {
                kind: TokenKind::Ident(ident),
                line: start_line,
                col: start_col,
            });
            continue;
        }

        // Operators and punctuation
        advance(&mut chars, &mut line, &mut col);
        let kind = match ch {
            '|' => TokenKind::Pipe,
            ';' => TokenKind::Semi,
            ',' => TokenKind::Comma,
            '(' => TokenKind::LParen,
            ')' => TokenKind::RParen,
            '[' => TokenKind::LBracket,
            ']' => TokenKind::RBracket,
            '{' => TokenKind::LBrace,
            '}' => TokenKind::RBrace,
            ':' => TokenKind::Colon,
            '+' => TokenKind::Plus,
            '-' => TokenKind::Minus,
            '*' => TokenKind::Star,
            '/' => TokenKind::Slash,
            '%' => TokenKind::Percent,
            '~' => TokenKind::Tilde,
            '.' => {
                if chars.peek() == Some(&'.') {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::DotDot
                } else {
                    TokenKind::Dot
                }
            }
            '=' => match chars.peek() {
                Some(&'=') => {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::Eq
                }
                Some(&'~') => {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::EqCi
                }
                _ => TokenKind::Assign,
            },
            '!' => match chars.peek() {
                Some(&'=') => {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::Neq
                }
                Some(&'~') => {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::NeqCi
                }
                _ => TokenKind::Bang,
            },
            '<' => match chars.peek() {
                Some(&'=') => {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::Le
                }
                Some(&'>') => {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::Neq
                }
                _ => TokenKind::Lt,
            },
            '>' => {
                if chars.peek() == Some(&'=') {
                    advance(&mut chars, &mut line, &mut col);
                    TokenKind::Ge
                } else {
                    TokenKind::Gt
                }
            }
            other => {
                return Err(LexError::Invalid {
                    line: start_line,
                    col: start_col,
                    message: format!("unexpected character '{other}'"),
                });
            }
        };

        tokens.push(Token {
            kind,
            line: start_line,
            col: start_col,
        });
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        line,
        col,
    });
    Ok(tokens)
}
