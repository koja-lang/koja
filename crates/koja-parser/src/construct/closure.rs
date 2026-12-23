//! Closure expressions. Two surface forms:
//!
//! - Block closure: `fn params -> ... end`. The head is `fn ->`,
//!   `fn x ->`, `fn _ ->`, or a parameter list in parentheses, as in
//!   `fn (a, b) ->`. The body holds statements. The head from before
//!   0.22 still parses. It always has parentheses, and it has a
//!   return type after the arrow (`fn (x: Int) -> Int ... end`) or no
//!   arrow (`fn (x) ... end`). After a list in parentheses, a type
//!   that starts on the line of the arrow is that return type.
//! - Short closure: `x -> expr` or `(params) -> expr`. For a name or
//!   `_`, the Pratt loop in [`crate::expr`] sees the `->` and calls
//!   [`Parser::expr_to_closure_param`] to read the parsed LHS as the
//!   parameter. For a `(` whose matching `)` comes before `->`, it
//!   calls [`Parser::parse_paren_short_closure`], which parses the
//!   same parameter list as the block form. `()` is no parameters.

use koja_ast::ast::{ClosureParam, Expr, ExprKind, Name, TypeExpr};
use koja_ast::span::Span;
use koja_ast::token::TokenKind;

use crate::expr::BP_ARROW;
use crate::parser::Parser;

const CLOSURE_HEAD_HINT: &str = "a closure head is `fn x ->`, `fn ->`, or `fn (a, b) ->`. \
     A function declaration starts with `def`";

const CLOSURE_PARAM_HINT: &str = "a closure parameter is a name (`x` or `x: Int`) or `_`. \
     Destructuring patterns are not valid here";

impl Parser {
    pub(crate) fn parse_closure_expr(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // fn

        let (params, return_type) = if self.at(&TokenKind::LParen) {
            self.parse_paren_closure_head()
        } else {
            (self.parse_bare_closure_head(), None)
        };

        let body = self.parse_block();
        self.expect(&TokenKind::End);

        Expr::new(
            ExprKind::Closure {
                params,
                return_type,
                body,
            },
            self.span_from(start),
        )
    }

    /// Reads a closure head that has parentheses, from `(` to the
    /// start of the body. The head is the old one when it has no
    /// arrow, or when a type starts after the arrow on the same line,
    /// as in `fn (n: Int) -> Int`. Any other head is new, and its body
    /// starts after the arrow.
    fn parse_paren_closure_head(&mut self) -> (Vec<ClosureParam>, Option<TypeExpr>) {
        self.advance(); // (
        let params = self.comma_separated(&TokenKind::RParen, Self::parse_closure_param);
        self.expect(&TokenKind::RParen);

        let Some(arrow) = self.eat(&TokenKind::Arrow) else {
            return (params, None);
        };
        // The lexer drops the newline after an arrow, so the line
        // numbers tell whether the arrow ends its line.
        let arrow_ends_line = arrow.span.end.line < self.current_span().start.line;
        if arrow_ends_line || !self.at_type_start() {
            return (params, None);
        }
        (params, Some(self.parse_type_expr()))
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
                ClosureParam::Wildcard {
                    local_id: None,
                    span: self.span_from(start),
                }
            }
            TokenKind::Ident(_) => {
                let name = self.expect_name();
                let type_expr = if self.eat(&TokenKind::Colon).is_some() {
                    Some(self.parse_type_expr())
                } else {
                    None
                };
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
                }
            }
        }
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
    /// the index from [`Parser::short_closure_params_end`].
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
        self.parse_short_closure_body(params, start, allowed)
    }

    /// Parses `-> body` after short closure parameters that begin at
    /// `start`.
    pub(crate) fn parse_short_closure_body(
        &mut self,
        params: Vec<ClosureParam>,
        start: Span,
        allowed: bool,
    ) -> Expr {
        if !allowed {
            self.error_with_hint(
                "short closures are only valid as call arguments".into(),
                "use `fn (...) -> ... end` outside a call argument".into(),
                self.current_span(),
            );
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
                }
            }
        }
    }
}

/// The closure parameter for one bare name at `span`. `_` gives a
/// wildcard.
fn bare_closure_param(name: String, span: Span) -> ClosureParam {
    if name == "_" {
        return ClosureParam::Wildcard {
            local_id: None,
            span,
        };
    }
    ClosureParam::Name {
        local_id: None,
        name: Name::new(name, span),
        span,
        type_expr: None,
    }
}
