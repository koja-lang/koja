//! Closure expressions. Two surface forms:
//!
//! - Block closure: `fn params -> ... end`. The head is `fn ->`,
//!   `fn x ->`, `fn _ ->`, or a parameter list in parentheses, as in
//!   `fn (a, b) ->`. The body holds statements. The two heads from
//!   before 0.22 are errors. One has no arrow (`fn (x) ... end`), and
//!   the other states a return type after the arrow
//!   (`fn (x: Int) -> Int ... end`). Each error has a fix, and the
//!   closure parses as the new form.
//! - Short closure: `x -> expr` or `(params) -> expr`. For a name or
//!   `_`, the Pratt loop in [`crate::expr`] sees the `->` and calls
//!   [`Parser::expr_to_closure_param`] to read the parsed LHS as the
//!   parameter. For a `(` whose matching `)` comes before `->`, it
//!   calls [`Parser::parse_paren_short_closure`], which parses the
//!   same parameter list as the block form. `()` is no parameters.

use koja_ast::ast::{ClosureParam, Diagnostic, Edit, Expr, ExprKind, Name, TypeExpr};
use koja_ast::span::Span;
use koja_ast::token::TokenKind;

use crate::expr::{BP_ARROW, is_leading_continuation};
use crate::parser::Parser;
use crate::types::OLD_FUNCTION_TYPE_MESSAGE;

const CLOSURE_HEAD_HINT: &str = "a closure head is `fn x ->`, `fn ->`, or `fn (a, b) ->`. \
     A function declaration starts with `def`";

const CLOSURE_PARAM_HINT: &str = "a closure parameter is a name (`x` or `x: Int`) or `_`. \
     Destructuring patterns are not valid here";

const CLOSURE_PARAM_TYPES_HINT: &str = "give every parameter a type, as in `(a: Int, b: Int)`, \
     or none, as in `(a, b)`";

impl Parser {
    pub(crate) fn parse_closure_expr(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // fn

        let params = if self.at(&TokenKind::LParen) {
            self.parse_paren_closure_head(start)
        } else {
            self.parse_bare_closure_head()
        };

        let body = self.parse_block();
        self.expect(&TokenKind::End);

        Expr::new(ExprKind::Closure { params, body }, self.span_from(start))
    }

    /// Reads a closure head that has parentheses, from `(` to the
    /// start of the body. `keyword` is the span of `fn`. A head from
    /// before 0.22 gets one error, and the body starts at the same
    /// place as in the new head.
    fn parse_paren_closure_head(&mut self, keyword: Span) -> Vec<ClosureParam> {
        let open = self.advance(); // (
        let errors_before = self.errors.len();
        let params = self.comma_separated(&TokenKind::RParen, Self::parse_closure_param);
        self.expect(&TokenKind::RParen);
        let list = self.span_from(open.span);
        if self.errors.len() == errors_before {
            self.check_closure_param_types(&params, list);
        }
        // One error is enough. A parameter list with an error does not
        // get the error for an old head too.
        let report = self.errors.len() == errors_before;
        match self.eat(&TokenKind::Arrow) {
            Some(arrow) => self.skip_stated_return_type(arrow.span, report),
            None if report => self.report_head_with_no_arrow(keyword, list),
            None => {}
        }
        params
    }

    /// Reports a closure head that has no arrow, as in
    /// `fn (x) x + 1 end`. `keyword` is the span of `fn`, and `list`
    /// is the span of the parameter list with its parentheses.
    fn report_head_with_no_arrow(&mut self, keyword: Span, list: Span) {
        let after_list = Span::new(list.end, list.end, list.file);
        self.report(
            Diagnostic::error_with_hint(
                "a closure body starts after an arrow",
                format!("write `fn {} ->`", self.source_on_one_line(list)),
                keyword.to(list),
            )
            .with_fix(
                "Add `->` after the parameters",
                vec![Edit::replace(after_list, " ->")],
            ),
        );
    }

    /// Skips a return type after the arrow of a closure head, as in
    /// `fn (n: Int) -> Int n + 1 end`, and reports it when `report` is
    /// true. `arrow` is the span of the arrow. The cursor does not
    /// move when the text after the arrow is the body.
    fn skip_stated_return_type(&mut self, arrow: Span, report: bool) {
        // The lexer drops the newline after an arrow, so the line
        // numbers tell whether the arrow ends its line.
        let arrow_ends_line = arrow.end.line < self.current_span().start.line;
        if arrow_ends_line || !self.at_type_start() {
            return;
        }
        let saved = self.save_pos();
        let first_token = self.pos;
        let first_error = self.errors.len();
        let start = self.current_span();
        self.parse_type_expr();
        let type_span = self.span_from(start);
        if !(self.read_a_type(first_token, first_error) && self.body_follows_type()) {
            self.pending_token = None;
            self.restore_pos(saved);
            return;
        }
        // The type goes, so an old function type in it gets no error
        // of its own.
        self.errors.truncate(first_error);
        if report {
            self.report_stated_return_type(arrow, type_span);
        }
    }

    /// Whether the tokens from `first_token` to the cursor are a type
    /// and no more. A lowercase name makes them a value, as in
    /// `(b, a)`. A dot at the end starts a call, as in
    /// `Int.max(a, b)`.
    fn read_a_type(&self, first_token: usize, first_error: usize) -> bool {
        let tokens = &self.tokens[first_token..self.pos];
        let has_name = tokens
            .iter()
            .any(|token| matches!(token.kind, TokenKind::Ident(_)));
        let ends_with_dot = matches!(tokens.last(), Some(token) if token.kind == TokenKind::Dot);
        let parsed = self.errors[first_error..]
            .iter()
            .all(|error| error.message == OLD_FUNCTION_TYPE_MESSAGE);
        parsed && self.pending_token.is_none() && !has_name && !ends_with_dot
    }

    /// Whether the body of a closure starts after the type that ends
    /// at the cursor. The body starts with an expression on the same
    /// line, or with a statement on a later line.
    fn body_follows_type(&self) -> bool {
        if !matches!(self.peek(), TokenKind::Newline) {
            return starts_an_expression(self.peek());
        }
        let next = self.tokens[self.pos..]
            .iter()
            .map(|token| &token.kind)
            .find(|kind| !matches!(kind, TokenKind::Newline));
        match next {
            None | Some(TokenKind::End | TokenKind::EndOfFile) => false,
            Some(kind) => !is_leading_continuation(kind),
        }
    }

    /// Reports the return type at `type_span` in a closure head.
    /// `arrow` is the span of the arrow. The fix removes the type and
    /// the space before it.
    fn report_stated_return_type(&mut self, arrow: Span, type_span: Span) {
        let removed = Span::new(arrow.end, type_span.end, type_span.file);
        self.report(
            Diagnostic::error_with_hint(
                "a closure states no return type",
                format!(
                    "remove `{}`. The body gives the return type, or the place the closure \
                     goes gives it",
                    self.source_on_one_line(type_span),
                ),
                type_span,
            )
            .with_fix("Remove the return type", vec![Edit::delete(removed)]),
        );
    }

    /// Whether a type can start at the cursor. A type starts with a
    /// type name, `(`, or the `fn (` of the old function type. It
    /// never starts with a lowercase name.
    fn at_type_start(&self) -> bool {
        match self.peek() {
            TokenKind::TypeIdent(_) | TokenKind::LParen => true,
            TokenKind::Fn => matches!(self.peek_nth(1), TokenKind::LParen),
            _ => false,
        }
    }

    /// Reads a closure head that has no parentheses, after `fn`. The
    /// head is `->` alone, or one bare name or `_` and then `->`.
    fn parse_bare_closure_head(&mut self) -> Vec<ClosureParam> {
        let start = self.current_span();
        if matches!(self.peek(), TokenKind::Ident(_))
            && matches!(self.peek_nth(1), TokenKind::Colon)
        {
            return self.parse_typed_head_with_no_parens();
        }
        let params = match self.peek().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                vec![bare_closure_param(name, start)]
            }
            _ => Vec::new(),
        };
        if self.eat(&TokenKind::Arrow).is_none() {
            self.error_with_hint(
                format!("expected `->` in closure head, found {}", self.peek()),
                CLOSURE_HEAD_HINT.into(),
                self.current_span(),
            );
            self.skip_rest_of_closure_head();
        }
        params
    }

    /// Reports a typed parameter list that has no parentheses after
    /// `fn`, as in `fn n: Int ->`, and reads it as the list. The hint
    /// shows the list in parentheses.
    fn parse_typed_head_with_no_parens(&mut self) -> Vec<ClosureParam> {
        let start = self.current_span();
        let mut params = vec![self.parse_closure_param()];
        while self.eat(&TokenKind::Comma).is_some() {
            params.push(self.parse_closure_param());
        }
        let list = self.span_from(start);
        self.error_with_hint(
            "a closure parameter with a type takes parentheses".into(),
            format!("write `fn ({}) ->`", self.source_slice(list)),
            list,
        );
        if self.eat(&TokenKind::Arrow).is_none() {
            self.skip_rest_of_closure_head();
        }
        params
    }

    /// Skips a closure head that is not valid, through its arrow or to
    /// the end of its line, so the body gives no second error.
    fn skip_rest_of_closure_head(&mut self) {
        while !matches!(
            self.peek(),
            TokenKind::Arrow | TokenKind::Newline | TokenKind::End | TokenKind::EndOfFile
        ) {
            self.advance();
        }
        self.eat(&TokenKind::Arrow);
    }

    fn parse_closure_param(&mut self) -> ClosureParam {
        let start = self.current_span();
        match self.peek().clone() {
            TokenKind::Ident(name) if name == "_" => {
                self.advance();
                let type_expr = self.parse_closure_param_type();
                ClosureParam::Wildcard {
                    local_id: None,
                    span: self.span_from(start),
                    type_expr,
                }
            }
            TokenKind::Ident(_) => {
                let name = self.expect_name();
                let type_expr = self.parse_closure_param_type();
                ClosureParam::Name {
                    local_id: None,
                    name,
                    span: self.span_from(start),
                    type_expr,
                }
            }
            _ => {
                let span = self.current_span();
                self.error_with_hint(
                    format!("expected closure parameter, found {}", self.peek()),
                    CLOSURE_PARAM_HINT.into(),
                    span,
                );
                self.advance();
                ClosureParam::Wildcard {
                    local_id: None,
                    span,
                    type_expr: None,
                }
            }
        }
    }

    /// Reads the type of a closure parameter, when a colon follows
    /// the name or the `_`.
    fn parse_closure_param_type(&mut self) -> Option<TypeExpr> {
        self.eat(&TokenKind::Colon)?;
        Some(self.parse_type_expr())
    }

    /// Reports a parameter list in which some parameters state a type
    /// and some do not. `list` is the span of the list with its
    /// parentheses.
    fn check_closure_param_types(&mut self, params: &[ClosureParam], list: Span) {
        let typed = params
            .iter()
            .filter(|param| param.type_expr().is_some())
            .count();
        if typed == 0 || typed == params.len() {
            return;
        }
        self.error_with_hint(
            "closure parameters are all typed or all untyped".into(),
            CLOSURE_PARAM_TYPES_HINT.into(),
            list,
        );
    }

    /// The index of the `)` that closes a short closure parameter list
    /// at the cursor. `None` when the cursor is not at `(` or no `->`
    /// follows the matching `)`.
    pub(crate) fn short_closure_params_end(&self) -> Option<usize> {
        if !self.at(&TokenKind::LParen) {
            return None;
        }
        let mut depth = 0u32;
        for (index, token) in self.tokens.iter().enumerate().skip(self.pos) {
            match token.kind {
                TokenKind::LParen | TokenKind::LBrace | TokenKind::LBracket => depth += 1,
                TokenKind::RParen | TokenKind::RBrace | TokenKind::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        let arrow_follows = self
                            .tokens
                            .get(index + 1)
                            .is_some_and(|next| matches!(next.kind, TokenKind::Arrow));
                        let closes_paren = matches!(token.kind, TokenKind::RParen);
                        return (closes_paren && arrow_follows).then_some(index);
                    }
                }
                TokenKind::EndOfFile => return None,
                _ => {}
            }
        }
        None
    }

    /// Parses `(params) -> body`. The cursor is at `(`, and `close` is
    /// the index from [`Parser::short_closure_params_end`]. `allowed`
    /// is true in a call argument, the one place that takes a short
    /// closure.
    pub(crate) fn parse_paren_short_closure(&mut self, close: usize, allowed: bool) -> Expr {
        let start = self.current_span();
        self.advance(); // (
        let errors_before = self.errors.len();
        let params = self.comma_separated(&TokenKind::RParen, Self::parse_closure_param);
        if self.pos != close || self.pending_token.is_some() {
            if self.errors.len() == errors_before {
                self.error_with_hint(
                    format!(
                        "expected `,` or `)` after closure parameter, found {}",
                        self.peek()
                    ),
                    CLOSURE_PARAM_HINT.into(),
                    self.current_span(),
                );
            }
            // One error is enough. Resume at the closing paren.
            self.pending_token = None;
            self.pos = close;
        }
        self.advance(); // )
        if self.errors.len() == errors_before {
            self.check_closure_param_types(&params, self.span_from(start));
        }
        // One error is enough. A parameter list with an error does not
        // get the call argument error too.
        let allowed = allowed || self.errors.len() > errors_before;
        self.parse_short_closure_body(params, start, allowed)
    }

    /// Parses `-> body` after short closure parameters that begin at
    /// `start`. A short closure is valid only as a call argument, so
    /// any other place passes `allowed` as false and gets one error.
    pub(crate) fn parse_short_closure_body(
        &mut self,
        params: Vec<ClosureParam>,
        start: Span,
        allowed: bool,
    ) -> Expr {
        if !allowed {
            self.report_short_closure_outside_call(&params, start);
        }
        self.advance(); // ->
        let body = self.parse_expr_bp(BP_ARROW);
        let span = start.to(body.span);
        Expr::new(
            ExprKind::ShortClosure {
                params,
                body: Box::new(body),
            },
            span,
        )
    }

    /// Reports a short closure that is not a call argument. The cursor
    /// is at the arrow, and the parameters begin at `start`. The hint
    /// shows the block closure head with the same parameters.
    fn report_short_closure_outside_call(&mut self, params: &[ClosureParam], start: Span) {
        let arrow = self.current_span();
        let head = if params.is_empty() {
            "fn ->".to_string()
        } else {
            let list = Span::new(start.start, arrow.start, start.file);
            format!("fn {} ->", self.source_on_one_line(list))
        };
        self.error_with_hint(
            "short closures are only valid as call arguments".into(),
            format!("write `{head} ... end` here"),
            start.to(arrow),
        );
    }

    /// Whether a short closure starts at the cursor. This is a
    /// parameter list in parentheses or one name, with an arrow after
    /// it.
    pub(crate) fn at_short_closure(&self) -> bool {
        self.short_closure_params_end().is_some()
            || matches!(self.peek(), TokenKind::Ident(_))
                && matches!(self.peek_nth(1), TokenKind::Arrow)
    }

    /// Reads the expression before a short closure arrow as the one
    /// parameter. `x -> ...` gives a name and `_ -> ...` a wildcard.
    /// Anything else is a syntax error.
    pub(crate) fn expr_to_closure_param(&mut self, expr: &Expr) -> ClosureParam {
        match &expr.kind {
            ExprKind::Ident { name, .. } => bare_closure_param(name.clone(), expr.span),
            _ => {
                self.error_with_hint(
                    "expected closure parameter before `->`".into(),
                    CLOSURE_PARAM_HINT.into(),
                    expr.span,
                );
                ClosureParam::Wildcard {
                    local_id: None,
                    span: expr.span,
                    type_expr: None,
                }
            }
        }
    }
}

/// Whether `kind` starts an expression and cannot continue one. `(`,
/// `-`, `and`, and `or` can each continue an expression, so they do
/// not count.
fn starts_an_expression(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::Ident(name) => name != "and" && name != "or",
        TokenKind::Ampersand
        | TokenKind::Assert
        | TokenKind::Cond
        | TokenKind::Fail
        | TokenKind::False
        | TokenKind::FloatLit(_)
        | TokenKind::Fn
        | TokenKind::For
        | TokenKind::If
        | TokenKind::IntLit(_)
        | TokenKind::LBracket
        | TokenKind::Loop
        | TokenKind::LtLt
        | TokenKind::Match
        | TokenKind::MultilineStringStart
        | TokenKind::Not
        | TokenKind::Receive
        | TokenKind::Return
        | TokenKind::Self_
        | TokenKind::Spawn
        | TokenKind::StringStart
        | TokenKind::True
        | TokenKind::Try
        | TokenKind::TypeIdent(_)
        | TokenKind::While => true,
        _ => false,
    }
}

/// The closure parameter for one bare name at `span`. `_` gives a
/// wildcard.
fn bare_closure_param(name: String, span: Span) -> ClosureParam {
    if name == "_" {
        return ClosureParam::Wildcard {
            local_id: None,
            span,
            type_expr: None,
        };
    }
    ClosureParam::Name {
        local_id: None,
        name: Name::new(name, span),
        span,
        type_expr: None,
    }
}
