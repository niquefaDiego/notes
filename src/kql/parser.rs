use thiserror::Error;

use crate::kql::ast::*;
use crate::kql::lexer::{tokenize, LexError, Token, TokenKind};

#[derive(Debug, Error)]
pub enum KqlParseError {
    #[error(transparent)]
    Lex(#[from] LexError),
    #[error("KQL parse error at line {line}, column {col}: {message}")]
    Syntax {
        line: usize,
        col: usize,
        message: String,
    },
}

pub fn parse_script(input: &str) -> Result<Script, KqlParseError> {
    let tokens = tokenize(input)?;
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_script()
}

/// Parses a standalone filter predicate, accepting `=` as an alias for `==`.
pub fn parse_predicate(input: &str) -> Result<Expr, KqlParseError> {
    let mut tokens = tokenize(input)?;
    for token in &mut tokens {
        if matches!(token.kind, TokenKind::Assign) {
            token.kind = TokenKind::Eq;
        }
    }
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.parse_expr()?;
    if !parser.is_eof() {
        return parser.err("expected a single KQL predicate");
    }
    Ok(expr)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek_at(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn advance(&mut self) -> &Token {
        let tok = self.tokens.get(self.pos).unwrap_or_else(|| self.tokens.last().unwrap());
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn err<T>(&self, message: impl Into<String>) -> Result<T, KqlParseError> {
        let t = self.peek();
        Err(KqlParseError::Syntax {
            line: t.line,
            col: t.col,
            message: message.into(),
        })
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek().kind, TokenKind::Eof)
    }

    fn peek_keyword(&self, kw: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(s) if s.eq_ignore_ascii_case(kw))
    }

    fn eat_keyword(&mut self, kw: &str) -> bool {
        if self.peek_keyword(kw) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, expected: &TokenKind) -> Result<(), KqlParseError> {
        if &self.peek().kind == expected {
            self.advance();
            Ok(())
        } else {
            self.err(format!(
                "expected {:?}, found {:?}",
                expected,
                self.peek().kind
            ))
        }
    }

    fn parse_ident_or_escaped(&mut self) -> Result<String, KqlParseError> {
        match &self.peek().kind {
            TokenKind::Ident(s) => {
                let s = s.clone();
                self.advance();
                Ok(s)
            }
            TokenKind::LBracket => {
                self.advance();
                let name = match &self.peek().kind {
                    TokenKind::String(s) => {
                        let s = s.clone();
                        self.advance();
                        s
                    }
                    _ => return self.err("expected quoted string inside ['...'] identifier"),
                };
                self.expect(&TokenKind::RBracket)?;
                Ok(name)
            }
            _ => self.err(format!(
                "expected identifier or ['escaped name'], found {:?}",
                self.peek().kind
            )),
        }
    }

    fn parse_script(&mut self) -> Result<Script, KqlParseError> {
        let mut statements = Vec::new();
        while !self.is_eof() {
            while matches!(self.peek().kind, TokenKind::Semi) {
                self.advance();
            }
            if self.is_eof() {
                break;
            }
            if self.peek_keyword("let") {
                statements.push(self.parse_let()?);
            } else {
                statements.push(Statement::Query(self.parse_tabular_query()?));
            }
            if matches!(self.peek().kind, TokenKind::Semi) {
                self.advance();
            }
        }
        if statements.is_empty() {
            return self.err("empty KQL query");
        }
        Ok(Script { statements })
    }

    fn parse_let(&mut self) -> Result<Statement, KqlParseError> {
        self.advance(); // let
        let name = self.parse_ident_or_escaped()?;
        self.expect(&TokenKind::Assign)?;

        // Heuristic: if it starts with `union`, `print`, `range`, or `ident | ...` or `['...'] | ...`, parse as tabular.
        let save = self.pos;
        if self.looks_like_tabular() {
            if let Ok(query) = self.parse_tabular_query() {
                if matches!(self.peek().kind, TokenKind::Semi | TokenKind::Eof) {
                    return Ok(Statement::LetTabular { name, query });
                }
            }
            self.pos = save;
        }

        let expr = self.parse_expr()?;
        Ok(Statement::LetScalar { name, expr })
    }

    fn looks_like_tabular(&self) -> bool {
        if self.peek_keyword("union") || self.peek_keyword("print") || self.peek_keyword("range") {
            return true;
        }
        // Check `Table | ...` or `['Table'] | ...`
        match &self.peek().kind {
            TokenKind::Ident(_) => matches!(self.peek_at(1).kind, TokenKind::Pipe),
            TokenKind::LBracket => {
                matches!(self.peek_at(1).kind, TokenKind::String(_))
                    && matches!(self.peek_at(2).kind, TokenKind::RBracket)
                    && matches!(self.peek_at(3).kind, TokenKind::Pipe)
            }
            _ => false,
        }
    }

    fn parse_tabular_query(&mut self) -> Result<TabularQuery, KqlParseError> {
        let source = self.parse_tabular_source()?;
        let mut operators = Vec::new();
        while matches!(self.peek().kind, TokenKind::Pipe) {
            self.advance();
            operators.push(self.parse_tabular_op()?);
        }
        Ok(TabularQuery { source, operators })
    }

    fn parse_tabular_source(&mut self) -> Result<TabularSource, KqlParseError> {
        if self.peek_keyword("union") {
            self.advance();
            let (withsource, targets) = self.parse_union_args()?;
            return Ok(TabularSource::Union {
                withsource,
                targets,
            });
        }
        if self.peek_keyword("print") {
            self.advance();
            let items = self.parse_named_expr_list()?;
            return Ok(TabularSource::Print(items));
        }
        if self.peek_keyword("range") {
            self.advance();
            let column = self.parse_ident_or_escaped()?;
            if !self.eat_keyword("from") {
                return self.err("expected 'from' in range operator");
            }
            let from = self.parse_expr()?;
            if !self.eat_keyword("to") {
                return self.err("expected 'to' in range operator");
            }
            let to = self.parse_expr()?;
            if !self.eat_keyword("step") {
                return self.err("expected 'step' in range operator");
            }
            let step = self.parse_expr()?;
            return Ok(TabularSource::Range {
                column,
                from,
                to,
                step,
            });
        }

        let table = self.parse_ident_or_escaped()?;
        Ok(TabularSource::Table(table))
    }

    fn parse_union_args(&mut self) -> Result<(Option<String>, Vec<UnionTarget>), KqlParseError> {
        let mut withsource = None;
        loop {
            if self.peek_keyword("withsource") {
                self.advance();
                self.expect(&TokenKind::Assign)?;
                withsource = Some(self.parse_ident_or_escaped()?);
            } else if self.peek_keyword("kind") || self.peek_keyword("isfuzzy") {
                // Accept optional KQL union parameters like kind=outer / isfuzzy=true
                self.advance();
                self.expect(&TokenKind::Assign)?;
                self.advance();
            } else {
                break;
            }
        }

        let mut targets = Vec::new();
        loop {
            if matches!(self.peek().kind, TokenKind::Star) {
                self.advance();
                targets.push(UnionTarget::Wildcard("*".to_string()));
            } else if matches!(self.peek().kind, TokenKind::LParen) {
                self.advance();
                let sub = self.parse_tabular_query()?;
                self.expect(&TokenKind::RParen)?;
                targets.push(UnionTarget::Subquery(Box::new(sub)));
            } else {
                let name = self.parse_ident_or_escaped()?;
                if matches!(self.peek().kind, TokenKind::Star) {
                    self.advance();
                    targets.push(UnionTarget::Wildcard(format!("{name}*")));
                } else {
                    targets.push(UnionTarget::Table(name));
                }
            }

            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }

        if targets.is_empty() {
            return self.err("union requires at least one table or wildcard");
        }
        Ok((withsource, targets))
    }

    fn parse_tabular_op(&mut self) -> Result<TabularOp, KqlParseError> {
        let kw = match &self.peek().kind {
            TokenKind::Ident(s) => s.to_ascii_lowercase(),
            _ => return self.err(format!("expected tabular operator after '|', found {:?}", self.peek().kind)),
        };

        // Handle hyphenated operators: project-away, project-keep, project-rename, project-reorder, mv-expand
        if matches!(self.peek_at(1).kind, TokenKind::Minus) {
            if let TokenKind::Ident(second) = &self.peek_at(2).kind {
                let combined = format!("{}-{}", kw, second.to_ascii_lowercase());
                match combined.as_str() {
                    "project-away" => {
                        self.advance();
                        self.advance();
                        self.advance();
                        return Ok(TabularOp::ProjectAway(self.parse_ident_list()?));
                    }
                    "project-keep" => {
                        self.advance();
                        self.advance();
                        self.advance();
                        return Ok(TabularOp::ProjectKeep(self.parse_ident_list()?));
                    }
                    "project-rename" => {
                        self.advance();
                        self.advance();
                        self.advance();
                        let mut renames = Vec::new();
                        loop {
                            let new_name = self.parse_ident_or_escaped()?;
                            self.expect(&TokenKind::Assign)?;
                            let old_name = self.parse_ident_or_escaped()?;
                            renames.push((new_name, old_name));
                            if matches!(self.peek().kind, TokenKind::Comma) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        return Ok(TabularOp::ProjectRename(renames));
                    }
                    "project-reorder" => {
                        self.advance();
                        self.advance();
                        self.advance();
                        return Ok(TabularOp::ProjectReorder(self.parse_ident_list()?));
                    }
                    "mv-expand" => {
                        self.advance();
                        self.advance();
                        self.advance();
                        let item = self.parse_named_expr()?;
                        return Ok(TabularOp::MvExpand {
                            alias: item.alias,
                            expr: item.expr,
                        });
                    }
                    _ => {}
                }
            }
        }

        self.advance();
        match kw.as_str() {
            "where" | "filter" => {
                let expr = self.parse_expr()?;
                Ok(TabularOp::Where(expr))
            }
            "project" => Ok(TabularOp::Project(self.parse_named_expr_list()?)),
            "extend" => Ok(TabularOp::Extend(self.parse_named_expr_list()?)),
            "summarize" => {
                let mut aggs = Vec::new();
                if !self.peek_keyword("by")
                    && !matches!(
                        self.peek().kind,
                        TokenKind::Pipe | TokenKind::Semi | TokenKind::RParen | TokenKind::Eof
                    )
                {
                    aggs = self.parse_named_expr_list()?;
                }
                let by = if self.eat_keyword("by") {
                    self.parse_named_expr_list()?
                } else {
                    Vec::new()
                };
                Ok(TabularOp::Summarize { aggs, by })
            }
            "sort" | "order" => {
                if !self.eat_keyword("by") {
                    return self.err("expected 'by' after sort/order");
                }
                let mut items = Vec::new();
                loop {
                    items.push(self.parse_sort_item()?);
                    if matches!(self.peek().kind, TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                Ok(TabularOp::Sort(items))
            }
            "top" => {
                let count = self.parse_expr()?;
                if !self.eat_keyword("by") {
                    return self.err("expected 'by' in top operator");
                }
                let by = self.parse_sort_item()?;
                Ok(TabularOp::Top { count, by })
            }
            "take" | "limit" => {
                let count = self.parse_expr()?;
                Ok(TabularOp::Take(count))
            }
            "count" => Ok(TabularOp::Count),
            "distinct" => {
                if matches!(self.peek().kind, TokenKind::Star) {
                    self.advance();
                    Ok(TabularOp::DistinctAll)
                } else {
                    Ok(TabularOp::Distinct(self.parse_ident_list()?))
                }
            }
            "union" => {
                let (withsource, targets) = self.parse_union_args()?;
                Ok(TabularOp::Union {
                    withsource,
                    targets,
                })
            }
            "search" => {
                let mut case_sensitive = false;
                if self.peek_keyword("kind") {
                    self.advance();
                    self.expect(&TokenKind::Assign)?;
                    if let TokenKind::Ident(val) = &self.peek().kind {
                        case_sensitive = val.eq_ignore_ascii_case("case_sensitive");
                        self.advance();
                    }
                }
                let term = self.parse_expr()?;
                Ok(TabularOp::Search {
                    case_sensitive,
                    term,
                })
            }
            other => self.err(format!("unsupported tabular operator '{other}'")),
        }
    }

    fn parse_sort_item(&mut self) -> Result<SortItem, KqlParseError> {
        let expr = self.parse_expr()?;
        let mut asc = false; // KQL default sort order is descending!
        if self.eat_keyword("asc") {
            asc = true;
        } else if self.eat_keyword("desc") {
            asc = false;
        }
        let mut nulls_first = None;
        if self.eat_keyword("nulls") {
            if self.eat_keyword("first") {
                nulls_first = Some(true);
            } else if self.eat_keyword("last") {
                nulls_first = Some(false);
            } else {
                return self.err("expected 'first' or 'last' after 'nulls'");
            }
        }
        Ok(SortItem {
            expr,
            asc,
            nulls_first,
        })
    }

    fn parse_ident_list(&mut self) -> Result<Vec<String>, KqlParseError> {
        let mut idents = Vec::new();
        loop {
            idents.push(self.parse_ident_or_escaped()?);
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(idents)
    }

    fn parse_named_expr_list(&mut self) -> Result<Vec<NamedExpr>, KqlParseError> {
        let mut items = Vec::new();
        loop {
            items.push(self.parse_named_expr()?);
            if matches!(self.peek().kind, TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        Ok(items)
    }

    fn parse_named_expr(&mut self) -> Result<NamedExpr, KqlParseError> {
        // Check for `alias = expr` or `['alias'] = expr`
        let save = self.pos;
        if let Ok(alias) = self.parse_ident_or_escaped() {
            if matches!(self.peek().kind, TokenKind::Assign) {
                self.advance();
                let expr = self.parse_expr()?;
                return Ok(NamedExpr {
                    alias: Some(alias),
                    expr,
                });
            }
        }
        self.pos = save;
        let expr = self.parse_expr()?;
        Ok(NamedExpr { alias: None, expr })
    }

    // ---- Expression Parsing (precedence climbing) ----

    fn parse_expr(&mut self) -> Result<Expr, KqlParseError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, KqlParseError> {
        let mut left = self.parse_and()?;
        while self.eat_keyword("or") {
            let right = self.parse_and()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::Or,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, KqlParseError> {
        let mut left = self.parse_comparison()?;
        while self.eat_keyword("and") {
            let right = self.parse_comparison()?;
            left = Expr::Binary {
                left: Box::new(left),
                op: BinaryOp::And,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_comparison(&mut self) -> Result<Expr, KqlParseError> {
        let mut left = self.parse_additive()?;

        loop {
            // Check `!` prefixed string/in/between operators: `!contains`, `!has`, `!startswith`, `!endswith`, `!in`, `!in~`, `!between`
            if matches!(self.peek().kind, TokenKind::Bang) {
                if let TokenKind::Ident(kw) = &self.peek_at(1).kind {
                    let kw_lower = kw.to_ascii_lowercase();
                    match kw_lower.as_str() {
                        "contains" | "contains_cs" | "has" | "has_cs" | "startswith"
                        | "startswith_cs" | "endswith" | "endswith_cs" => {
                            self.advance(); // !
                            self.advance(); // kw
                            let op = match kw_lower.as_str() {
                                "contains" => BinaryOp::NotContains,
                                "contains_cs" => BinaryOp::NotContainsCs,
                                "has" => BinaryOp::NotHas,
                                "has_cs" => BinaryOp::NotHasCs,
                                "startswith" => BinaryOp::NotStartsWith,
                                "startswith_cs" => BinaryOp::NotStartsWithCs,
                                "endswith" => BinaryOp::NotEndsWith,
                                "endswith_cs" => BinaryOp::NotEndsWithCs,
                                _ => unreachable!(),
                            };
                            let right = self.parse_additive()?;
                            left = Expr::Binary {
                                left: Box::new(left),
                                op,
                                right: Box::new(right),
                            };
                            continue;
                        }
                        "in" => {
                            self.advance(); // !
                            self.advance(); // in
                            let case_insensitive = matches!(self.peek().kind, TokenKind::Tilde);
                            if case_insensitive {
                                self.advance();
                            }
                            let list = self.parse_in_list()?;
                            left = Expr::In {
                                expr: Box::new(left),
                                list,
                                negated: true,
                                case_insensitive,
                            };
                            continue;
                        }
                        "between" => {
                            self.advance(); // !
                            self.advance(); // between
                            let (low, high) = self.parse_between_bounds()?;
                            left = Expr::Between {
                                expr: Box::new(left),
                                low: Box::new(low),
                                high: Box::new(high),
                                negated: true,
                            };
                            continue;
                        }
                        _ => {}
                    }
                }
            }

            // Standard binary comparison operators
            let op = match &self.peek().kind {
                TokenKind::Eq => Some(BinaryOp::Eq),
                TokenKind::Neq => Some(BinaryOp::Neq),
                TokenKind::EqCi => Some(BinaryOp::EqCi),
                TokenKind::NeqCi => Some(BinaryOp::NeqCi),
                TokenKind::Lt => Some(BinaryOp::Lt),
                TokenKind::Le => Some(BinaryOp::Le),
                TokenKind::Gt => Some(BinaryOp::Gt),
                TokenKind::Ge => Some(BinaryOp::Ge),
                TokenKind::Ident(kw) => match kw.to_ascii_lowercase().as_str() {
                    "contains" => Some(BinaryOp::Contains),
                    "contains_cs" => Some(BinaryOp::ContainsCs),
                    "has" => Some(BinaryOp::Has),
                    "has_cs" => Some(BinaryOp::HasCs),
                    "startswith" => Some(BinaryOp::StartsWith),
                    "startswith_cs" => Some(BinaryOp::StartsWithCs),
                    "endswith" => Some(BinaryOp::EndsWith),
                    "endswith_cs" => Some(BinaryOp::EndsWithCs),
                    "matches" => {
                        self.advance();
                        if !self.eat_keyword("regex") {
                            return self.err("expected 'regex' after 'matches'");
                        }
                        let right = self.parse_additive()?;
                        left = Expr::Binary {
                            left: Box::new(left),
                            op: BinaryOp::MatchesRegex,
                            right: Box::new(right),
                        };
                        continue;
                    }
                    "in" => {
                        self.advance();
                        let case_insensitive = matches!(self.peek().kind, TokenKind::Tilde);
                        if case_insensitive {
                            self.advance();
                        }
                        let list = self.parse_in_list()?;
                        left = Expr::In {
                            expr: Box::new(left),
                            list,
                            negated: false,
                            case_insensitive,
                        };
                        continue;
                    }
                    "between" => {
                        self.advance();
                        let (low, high) = self.parse_between_bounds()?;
                        left = Expr::Between {
                            expr: Box::new(left),
                            low: Box::new(low),
                            high: Box::new(high),
                            negated: false,
                        };
                        continue;
                    }
                    _ => None,
                },
                _ => None,
            };

            if let Some(op) = op {
                self.advance();
                let right = self.parse_additive()?;
                left = Expr::Binary {
                    left: Box::new(left),
                    op,
                    right: Box::new(right),
                };
            } else {
                break;
            }
        }

        Ok(left)
    }

    fn parse_in_list(&mut self) -> Result<Vec<Expr>, KqlParseError> {
        self.expect(&TokenKind::LParen)?;
        let mut list = Vec::new();
        if !matches!(self.peek().kind, TokenKind::RParen) {
            loop {
                list.push(self.parse_expr()?);
                if matches!(self.peek().kind, TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen)?;
        Ok(list)
    }

    fn parse_between_bounds(&mut self) -> Result<(Expr, Expr), KqlParseError> {
        self.expect(&TokenKind::LParen)?;
        let low = self.parse_expr()?;
        self.expect(&TokenKind::DotDot)?;
        let high = self.parse_expr()?;
        self.expect(&TokenKind::RParen)?;
        Ok((low, high))
    }

    fn parse_additive(&mut self) -> Result<Expr, KqlParseError> {
        let mut left = self.parse_multiplicative()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_multiplicative()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_multiplicative(&mut self) -> Result<Expr, KqlParseError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Mod,
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            left = Expr::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, KqlParseError> {
        if matches!(self.peek().kind, TokenKind::Minus) {
            self.advance();
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(expr),
            });
        }
        if self.peek_keyword("not") && !matches!(self.peek_at(1).kind, TokenKind::LParen) {
            self.advance();
            let expr = self.parse_unary()?;
            return Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(expr),
            });
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<Expr, KqlParseError> {
        let mut expr = self.parse_primary()?;
        loop {
            match self.peek().kind {
                TokenKind::Dot => {
                    self.advance();
                    let field = self.parse_ident_or_escaped()?;
                    expr = Expr::FieldAccess {
                        expr: Box::new(expr),
                        field,
                    };
                }
                TokenKind::LBracket => {
                    self.advance();
                    let index = self.parse_expr()?;
                    self.expect(&TokenKind::RBracket)?;
                    expr = Expr::IndexAccess {
                        expr: Box::new(expr),
                        index: Box::new(index),
                    };
                }
                _ => break,
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, KqlParseError> {
        match self.peek().kind.clone() {
            TokenKind::Int(v) => {
                self.advance();
                Ok(Expr::Int(v))
            }
            TokenKind::Real(v) => {
                self.advance();
                Ok(Expr::Real(v))
            }
            TokenKind::String(s) => {
                self.advance();
                Ok(Expr::String(s))
            }
            TokenKind::Timespan(ms) => {
                self.advance();
                Ok(Expr::Timespan(ms))
            }
            TokenKind::LParen => {
                self.advance();
                let expr = self.parse_expr()?;
                self.expect(&TokenKind::RParen)?;
                Ok(expr)
            }
            TokenKind::LBracket => {
                // Escaped column name `['col name']`
                let name = self.parse_ident_or_escaped()?;
                Ok(Expr::Ident(name))
            }
            TokenKind::Ident(ident) => {
                let lower = ident.to_ascii_lowercase();
                if lower == "true" {
                    self.advance();
                    return Ok(Expr::Bool(true));
                }
                if lower == "false" {
                    self.advance();
                    return Ok(Expr::Bool(false));
                }
                if lower == "null" {
                    self.advance();
                    return Ok(Expr::Null);
                }
                if lower == "dynamic" && matches!(self.peek_at(1).kind, TokenKind::LParen) {
                    self.advance(); // dynamic
                    self.advance(); // (
                    let val = self.parse_dynamic_literal()?;
                    self.expect(&TokenKind::RParen)?;
                    return Ok(val);
                }
                if matches!(self.peek_at(1).kind, TokenKind::LParen) {
                    self.advance(); // fn name
                    self.advance(); // (
                    let mut args = Vec::new();
                    if !matches!(self.peek().kind, TokenKind::RParen) {
                        loop {
                            args.push(self.parse_expr()?);
                            if matches!(self.peek().kind, TokenKind::Comma) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                    }
                    self.expect(&TokenKind::RParen)?;
                    return Ok(Expr::Call { name: ident, args });
                }

                self.advance();
                Ok(Expr::Ident(ident))
            }
            other => self.err(format!("unexpected token in expression: {other:?}")),
        }
    }

    fn parse_dynamic_literal(&mut self) -> Result<Expr, KqlParseError> {
        match self.peek().kind {
            TokenKind::LBracket => {
                self.advance();
                let mut items = Vec::new();
                if !matches!(self.peek().kind, TokenKind::RBracket) {
                    loop {
                        items.push(self.parse_dynamic_literal()?);
                        if matches!(self.peek().kind, TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RBracket)?;
                Ok(Expr::DynamicArray(items))
            }
            TokenKind::LBrace => {
                self.advance();
                let mut entries = Vec::new();
                if !matches!(self.peek().kind, TokenKind::RBrace) {
                    loop {
                        let key = match self.peek().kind.clone() {
                            TokenKind::String(s) | TokenKind::Ident(s) => {
                                self.advance();
                                s
                            }
                            _ => return self.err("expected key in dynamic object literal"),
                        };
                        self.expect(&TokenKind::Colon)?;
                        let val = self.parse_dynamic_literal()?;
                        entries.push((key, val));
                        if matches!(self.peek().kind, TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                }
                self.expect(&TokenKind::RBrace)?;
                Ok(Expr::DynamicObject(entries))
            }
            _ => self.parse_expr(),
        }
    }
}
