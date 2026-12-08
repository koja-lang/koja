//! Closure expressions. Two surface forms:
//!
//! - Block closure: `fn(params) -> ReturnType ... end`. Full
//!   parameter list with optional types and an explicit body.
//! - Short closure: `x -> expr` or `(params) -> expr`. For a name or
//!   `_`, the Pratt loop in [`crate::expr`] sees the `->` and calls
//!   [`Parser::expr_to_closure_param`] to read the parsed LHS as the
//!   parameter. For a `(` whose matching `)` comes before `->`, it
//!   calls [`Parser::parse_paren_short_closure`], which parses the
//!   same parameter list as the block form. `()` is no parameters.

use koja_ast::ast::{ClosureParam, Expr, ExprKind, Name};
use koja_ast::span::Span;
use koja_ast::token::TokenKind;

use crate::expr::BP_ARROW;
use crate::parser::Parser;

const CLOSURE_PARAM_HINT: &str = "a closure parameter is a name (`x` or `x: Int`) or `_`. \
     Destructuring patterns are not valid here";

impl Parser {
    pub(crate) fn parse_closure_expr(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // fn

        self.expect(&TokenKind::LParen);
        let params = self.comma_separated(&TokenKind::RParen, Self::parse_closure_param);
        self.expect(&TokenKind::RParen);

        let return_type = if self.eat(&TokenKind::Arrow).is_some() {
            Some(self.parse_type_expr())
        } else {
            None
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
            ExprKind::Ident { name, .. } if name == "_" => ClosureParam::Wildcard {
                local_id: None,
                span: expr.span,
            },
            ExprKind::Ident { name, .. } => ClosureParam::Name {
                local_id: None,
                name: Name::new(name.clone(), expr.span),
                span: expr.span,
                type_expr: None,
            },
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
