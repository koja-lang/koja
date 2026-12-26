use koja_ast::ast::{
    Arg, AssertSource, BinOp, Diagnostic, Edit, Expr, ExprKind, Literal, Name, Statement, UnaryOp,
};
use koja_ast::identifier::Resolution;
use koja_ast::span::Span;
use koja_ast::token::TokenKind;

use crate::parser::Parser;

// =========================================================================
// Binding powers for Pratt parsing
// =========================================================================

pub(crate) const BP_ARROW: u8 = 1;
pub(crate) const BP_RESCUE_L: u8 = 2;
pub(crate) const BP_TERNARY: u8 = 3;
pub(crate) const BP_OR_L: u8 = 6;
pub(crate) const BP_OR_R: u8 = 7;
pub(crate) const BP_AND_L: u8 = 8;
pub(crate) const BP_AND_R: u8 = 9;
pub(crate) const BP_NOT_R: u8 = 9;
pub(crate) const BP_CMP_L: u8 = 10;
pub(crate) const BP_CMP_R: u8 = 11;
pub(crate) const BP_ADD_L: u8 = 12;
pub(crate) const BP_ADD_R: u8 = 13;
pub(crate) const BP_MUL_L: u8 = 14;
pub(crate) const BP_MUL_R: u8 = 15;
pub(crate) const BP_UNARY_R: u8 = 17;
pub(crate) const BP_POSTFIX: u8 = 18;

/// Tokens that continue the previous expression when they start a line.
pub(crate) fn is_leading_continuation(kind: &TokenKind) -> bool {
    match kind {
        TokenKind::Question | TokenKind::Rescue => true,
        TokenKind::Ident(name) => name == "and" || name == "or",
        _ => false,
    }
}

fn infix_bp(kind: &TokenKind) -> Option<(u8, u8)> {
    match kind {
        TokenKind::Ident(name) if name == "or" => Some((BP_OR_L, BP_OR_R)),
        TokenKind::Ident(name) if name == "and" => Some((BP_AND_L, BP_AND_R)),
        TokenKind::EqEq
        | TokenKind::NotEq
        | TokenKind::Lt
        | TokenKind::Gt
        | TokenKind::LtEq
        | TokenKind::GtEq => Some((BP_CMP_L, BP_CMP_R)),
        TokenKind::Plus | TokenKind::Minus | TokenKind::LtGt => Some((BP_ADD_L, BP_ADD_R)),
        TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Some((BP_MUL_L, BP_MUL_R)),
        _ => None,
    }
}

fn token_to_binop(kind: &TokenKind) -> BinOp {
    match kind {
        TokenKind::Plus => BinOp::Add,
        TokenKind::Minus => BinOp::Sub,
        TokenKind::Star => BinOp::Mul,
        TokenKind::Slash => BinOp::Div,
        TokenKind::Percent => BinOp::Mod,
        TokenKind::EqEq => BinOp::Eq,
        TokenKind::NotEq => BinOp::NotEq,
        TokenKind::Lt => BinOp::Lt,
        TokenKind::Gt => BinOp::Gt,
        TokenKind::LtEq => BinOp::LtEq,
        TokenKind::GtEq => BinOp::GtEq,
        TokenKind::Ident(name) if name == "and" => BinOp::And,
        TokenKind::Ident(name) if name == "or" => BinOp::Or,
        TokenKind::LtGt => BinOp::Concat,
        _ => unreachable!("not a binary operator: {:?}", kind),
    }
}

// =========================================================================
// Core Pratt parser
// =========================================================================

impl Parser {
    pub(crate) fn parse_expr(&mut self) -> Expr {
        self.parse_expr_bp(0)
    }

    pub(crate) fn parse_expr_bp(&mut self, min_bp: u8) -> Expr {
        self.parse_expr_bp_with_short_closure(min_bp, false)
    }

    /// Parses one argument of a call. It is the one place that takes a
    /// short closure.
    fn parse_call_arg_expr(&mut self) -> Expr {
        self.parse_expr_bp_with_short_closure(0, true)
    }

    fn parse_expr_bp_with_short_closure(&mut self, min_bp: u8, allow_short_closure: bool) -> Expr {
        let mut lhs = if min_bp <= BP_ARROW
            && let Some(close) = self.short_closure_params_end()
        {
            self.parse_paren_short_closure(close, allow_short_closure)
        } else {
            self.parse_prefix()
        };

        loop {
            if matches!(self.peek(), TokenKind::Arrow) && min_bp <= BP_ARROW {
                lhs = self.parse_short_closure_tail(lhs, allow_short_closure);
                continue;
            }

            if BP_POSTFIX >= min_bp && self.postfix_at(min_bp) {
                lhs = self.parse_postfix(lhs, min_bp);
                continue;
            }

            if matches!(self.peek(), TokenKind::Rescue) && BP_RESCUE_L >= min_bp {
                lhs = self.parse_rescue_tail(lhs);
                continue;
            }

            if self.consume_continuation_newlines(min_bp) {
                continue;
            }

            if let Some((l_bp, r_bp)) = infix_bp(self.peek()) {
                if l_bp < min_bp {
                    break;
                }
                let op_token = self.advance();
                let op = token_to_binop(&op_token.kind);
                let rhs = self.parse_expr_bp(r_bp);
                let span = lhs.span.to(rhs.span);
                lhs = Expr::new(
                    ExprKind::Binary {
                        op,
                        left: Box::new(lhs),
                        right: Box::new(rhs),
                    },
                    span,
                );
                continue;
            }

            break;
        }

        lhs
    }

    fn consume_continuation_newlines(&mut self, min_bp: u8) -> bool {
        if !matches!(self.peek(), TokenKind::Newline) {
            return false;
        }

        let saved = self.save_pos();
        self.skip_newlines();
        let continues = is_leading_continuation(self.peek())
            && match self.peek() {
                TokenKind::Question => BP_TERNARY >= min_bp,
                TokenKind::Rescue => BP_RESCUE_L >= min_bp,
                kind => infix_bp(kind).is_some_and(|(left_bp, _)| left_bp >= min_bp),
            };
        if !continues {
            self.restore_pos(saved);
        }
        continues
    }

    fn parse_call_postfix(&mut self, callee: Expr) -> Expr {
        self.advance(); // (
        let args = self.parse_arg_list();
        self.expect(&TokenKind::RParen);
        let span = self.span_from(callee.span);
        Expr::new(
            ExprKind::Call {
                callee: Box::new(callee),
                args,
                type_args: Vec::new(),
            },
            span,
        )
    }

    fn parse_dot_postfix(&mut self, receiver: Expr) -> Expr {
        self.advance(); // .
        match self.peek().clone() {
            TokenKind::Ident(_) => {
                let name = self.expect_name();
                if self.at(&TokenKind::LParen) {
                    self.advance(); // (
                    let args = self.parse_arg_list();
                    self.expect(&TokenKind::RParen);
                    let span = self.span_from(receiver.span);
                    Expr::new(
                        ExprKind::MethodCall {
                            receiver: Box::new(receiver),
                            method: name,
                            args,
                            target: Resolution::Unresolved,
                            type_args: Vec::new(),
                        },
                        span,
                    )
                } else {
                    let span = self.span_from(receiver.span);
                    Expr::new(
                        ExprKind::FieldAccess {
                            receiver: Box::new(receiver),
                            field: name,
                        },
                        span,
                    )
                }
            }
            TokenKind::TypeIdent(_) => {
                let variant = self.expect_type_name();
                let type_path = self.extract_type_path(&receiver);
                self.parse_enum_construction_tail(type_path, variant, receiver.span)
            }
            _ => {
                let field_span = self.current_span();
                let span = self.span_from(receiver.span);
                self.error("expected field name or method after '.'".into(), span);
                Expr::new(
                    ExprKind::FieldAccess {
                        receiver: Box::new(receiver),
                        field: Name::new(String::new(), field_span),
                    },
                    span,
                )
            }
        }
    }

    fn parse_postfix(&mut self, lhs: Expr, min_bp: u8) -> Expr {
        match self.peek() {
            TokenKind::Dot => self.parse_dot_postfix(lhs),
            TokenKind::LParen => self.parse_call_postfix(lhs),
            TokenKind::Question if BP_TERNARY >= min_bp => self.parse_ternary_tail(lhs, min_bp),
            token => unreachable!("not a postfix token: {token:?}"),
        }
    }

    fn parse_short_closure_tail(&mut self, lhs: Expr, allowed: bool) -> Expr {
        let errors_before = self.errors.len();
        let param = self.expr_to_closure_param(&lhs);
        // One error is enough. A parameter with an error does not get
        // the call argument error too.
        let allowed = allowed || self.errors.len() > errors_before;
        self.parse_short_closure_body(vec![param], lhs.span, allowed)
    }

    /// Reads `rescue binder -> handler end` after `subject`.
    fn parse_rescue_tail(&mut self, subject: Expr) -> Expr {
        let keyword = self.advance().span; // rescue
        let binder_span = self.current_span();
        let binder = match self.peek().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                (name != "_").then_some(name)
            }
            _ => {
                self.error_with_hint(
                    "expected error binding after `rescue`".into(),
                    "write `rescue e -> handler end`, or `rescue _ -> handler end` to ignore \
                     the error"
                        .into(),
                    binder_span,
                );
                None
            }
        };
        let arrow = self.expect(&TokenKind::Arrow).span;
        let handler = self.parse_rescue_handler(keyword, arrow);
        let span = self.span_from(subject.span);
        Expr::new(
            ExprKind::Rescue {
                subject: Box::new(subject),
                binder,
                binder_span,
                handler,
            },
            span,
        )
    }

    /// Reads the handler of a `rescue` and the `end` that closes it.
    /// A handler on the line of the arrow is one statement, and a
    /// handler on the next line is a block.
    fn parse_rescue_handler(&mut self, keyword: Span, arrow: Span) -> Vec<Statement> {
        // The lexer drops the newline after an arrow, so the line
        // numbers tell whether the arrow ends its line.
        let arrow_ends_line = arrow.end.line < self.current_span().start.line;
        if arrow_ends_line {
            let handler = self.parse_block();
            self.expect(&TokenKind::End);
            return handler;
        }
        if self.eat(&TokenKind::End).is_some() {
            return Vec::new();
        }
        let errors_before = self.errors.len();
        let handler = vec![self.parse_statement()];
        // One error is enough. A handler with an error does not get
        // the error for a missing `end` too.
        if self.eat(&TokenKind::End).is_none() && self.errors.len() == errors_before {
            self.report_rescue_with_no_end(keyword);
        }
        handler
    }

    /// Reports a `rescue` handler that has no `end` on its line, as in
    /// `load() rescue _ -> 0`. `keyword` is the span of `rescue`, and
    /// the cursor is after the handler.
    fn report_rescue_with_no_end(&mut self, keyword: Span) {
        let handler = self.span_from(keyword);
        let after = Span::new(handler.end, handler.end, handler.file);
        self.report(
            Diagnostic::error_with_hint(
                "a `rescue` handler closes with `end`",
                format!("write `{} end`", self.source_on_one_line(handler)),
                handler,
            )
            .with_fix(
                "Add `end` after the handler",
                vec![Edit::replace(after, " end")],
            ),
        );
    }

    fn parse_ternary_tail(&mut self, condition: Expr, min_bp: u8) -> Expr {
        let question_span = self.current_span();
        self.reject_nested_ternary(&condition, question_span);
        self.advance(); // ?
        self.skip_newlines();
        let then_expr = self.parse_expr_bp(0);
        self.reject_nested_ternary(&then_expr, then_expr.span);
        self.skip_newlines();
        self.expect(&TokenKind::Colon);
        // The else branch binds tighter than the closure arrow. A short
        // closure here parses whole, so it gets the call argument error
        // and not an error about its parameter. A `cond` condition
        // stops before the arrow of its arm, so an arrow there is not a
        // closure.
        let else_bp = if min_bp <= BP_ARROW && self.at_short_closure() {
            BP_ARROW
        } else {
            BP_TERNARY + 1
        };
        let else_expr = self.parse_expr_bp(else_bp);
        self.reject_nested_ternary(&else_expr, else_expr.span);
        let span = condition.span.to(else_expr.span);
        Expr::new(
            ExprKind::Ternary {
                condition: Box::new(condition),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            },
            span,
        )
    }

    fn postfix_at(&self, min_bp: u8) -> bool {
        matches!(self.peek(), TokenKind::Dot | TokenKind::LParen)
            || matches!(self.peek(), TokenKind::Question) && BP_TERNARY >= min_bp
    }

    fn reject_nested_ternary(&mut self, expr: &Expr, span: Span) {
        if matches!(expr.kind, ExprKind::Ternary { .. }) {
            self.error_with_hint(
                "nested ternary is not valid".into(),
                "use `cond` for multi-way branching".into(),
                span,
            );
        }
    }

    // =========================================================================
    // Prefix dispatch
    // =========================================================================

    fn parse_prefix(&mut self) -> Expr {
        match self.peek().clone() {
            TokenKind::Ampersand => self.parse_function_reference_prefix(),
            TokenKind::Assert => self.parse_assert_prefix(),
            TokenKind::Break => self.parse_break_recovery(),
            TokenKind::Cond => self.parse_cond_expr(),
            TokenKind::Fail => self.parse_fail_prefix(),
            TokenKind::False => self.parse_literal_prefix(Literal::Bool(false)),
            TokenKind::FloatLit(text) => self.parse_literal_prefix(Literal::Float(text)),
            TokenKind::Fn => self.parse_closure_expr(),
            TokenKind::For => self.parse_for_expr(),
            TokenKind::Ident(name) => self.parse_identifier_prefix(name),
            TokenKind::If => self.parse_if_expr(),
            TokenKind::IntLit(text) => self.parse_literal_prefix(Literal::Int(text)),
            TokenKind::LBracket => self.parse_list_expr(),
            TokenKind::LParen => self.parse_paren_expr(),
            TokenKind::Loop => self.parse_loop_expr(),
            TokenKind::LtLt => self.parse_binary_literal(),
            TokenKind::Match => self.parse_match_expr(),
            TokenKind::Minus => self.parse_unary_prefix(UnaryOp::Neg, BP_UNARY_R),
            TokenKind::MultilineStringStart => self.parse_string_expr(true),
            TokenKind::Not => self.parse_unary_prefix(UnaryOp::Not, BP_NOT_R),
            TokenKind::Receive => self.parse_receive_expr(),
            TokenKind::Return => self.parse_return_recovery(),
            TokenKind::Self_ => self.parse_self_prefix(),
            TokenKind::Spawn => self.parse_spawn_prefix(),
            TokenKind::StringStart => self.parse_string_expr(false),
            TokenKind::True => self.parse_literal_prefix(Literal::Bool(true)),
            TokenKind::Try => self.parse_try_prefix(),
            TokenKind::TypeIdent(_) => self.parse_type_construction(),
            TokenKind::Unless => self.parse_unless_removed(),
            TokenKind::While => self.parse_while_expr(),
            _ => self.parse_unknown_prefix(),
        }
    }

    fn parse_break_recovery(&mut self) -> Expr {
        let start = self.current_span();
        self.error_with_hint(
            "`break` is only valid as a statement".into(),
            "put `break` on its own line inside a loop body".into(),
            start,
        );
        self.advance();
        Expr::new(
            ExprKind::Literal {
                value: Literal::Unit,
            },
            self.span_from(start),
        )
    }

    fn parse_fail_prefix(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // fail
        let value = self.parse_expr();
        Expr::new(
            ExprKind::Fail {
                value: Box::new(value),
            },
            self.span_from(start),
        )
    }

    /// `assert cond` or `assert cond, message`. The condition's source
    /// text and its line are sliced here, where the text is in hand.
    fn parse_assert_prefix(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // assert
        let condition = self.parse_expr();
        let message = if self.eat(&TokenKind::Comma).is_some() {
            self.skip_newlines();
            Some(Box::new(self.parse_expr()))
        } else {
            None
        };
        let source = AssertSource {
            expression: self.source_slice(condition.span).to_string(),
            file: self.display_path.clone(),
            source_line: self.source_line(condition.span).to_string(),
        };
        Expr::new(
            ExprKind::Assert {
                condition: Box::new(condition),
                message,
                source,
            },
            self.span_from(start),
        )
    }

    fn parse_function_reference_prefix(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // &

        let mut path = Vec::new();
        if let Some(segment) = self.parse_function_reference_segment() {
            path.push(segment);
        }
        while self.eat(&TokenKind::Dot).is_some() {
            if let Some(segment) = self.parse_function_reference_segment() {
                path.push(segment);
            } else {
                break;
            }
        }

        self.expect(&TokenKind::Slash);
        let arity_span = self.current_span();
        let arity = match self.peek().clone() {
            TokenKind::IntLit(text) => {
                self.advance();
                text.replace('_', "").parse::<usize>().unwrap_or_else(|_| {
                    self.error(
                        "function reference arity must be a decimal integer".into(),
                        arity_span,
                    );
                    0
                })
            }
            _ => {
                self.error(
                    format!(
                        "expected function reference arity after `/`, found {}",
                        self.peek()
                    ),
                    arity_span,
                );
                0
            }
        };

        Expr::new(
            ExprKind::NamedFunctionReference {
                path,
                arity,
                target: Resolution::Unresolved,
            },
            self.span_from(start),
        )
    }

    fn parse_function_reference_segment(&mut self) -> Option<Name> {
        let span = self.current_span();
        match self.peek().clone() {
            TokenKind::Ident(name) | TokenKind::TypeIdent(name) => {
                self.advance();
                Some(Name::new(name, span))
            }
            _ => {
                self.error(
                    format!(
                        "expected function name in named function reference, found {}",
                        self.peek()
                    ),
                    span,
                );
                None
            }
        }
    }

    fn parse_identifier_prefix(&mut self, name: String) -> Expr {
        let start = self.current_span();
        self.advance();
        Expr::new(
            ExprKind::Ident {
                name,
                resolution: Resolution::Unresolved,
            },
            self.span_from(start),
        )
    }

    fn parse_literal_prefix(&mut self, value: Literal) -> Expr {
        let start = self.current_span();
        self.advance();
        Expr::new(ExprKind::Literal { value }, self.span_from(start))
    }

    fn parse_return_recovery(&mut self) -> Expr {
        let start = self.current_span();
        self.error_with_hint(
            "`return` is only valid as a statement".into(),
            "put `return` on its own line inside a function or closure body".into(),
            start,
        );
        self.advance();
        if matches!(
            self.peek(),
            TokenKind::Newline | TokenKind::End | TokenKind::EndOfFile | TokenKind::RParen
        ) {
            return Expr::new(
                ExprKind::Literal {
                    value: Literal::Unit,
                },
                self.span_from(start),
            );
        }
        self.parse_expr()
    }

    fn parse_self_prefix(&mut self) -> Expr {
        let start = self.current_span();
        self.advance();
        Expr::new(ExprKind::Self_ { local_id: None }, self.span_from(start))
    }

    fn parse_spawn_prefix(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // spawn
        let expr = self.parse_expr();
        Expr::new(
            ExprKind::Spawn {
                expr: Box::new(expr),
            },
            self.span_from(start),
        )
    }

    /// `try` binds like unary minus: it takes the postfix chain
    /// (`try socket.read(n)` propagates the read), while binary
    /// operators apply to the unwrapped value.
    fn parse_try_prefix(&mut self) -> Expr {
        let start = self.current_span();
        self.advance(); // try
        let expr = self.parse_expr_bp(BP_UNARY_R);
        Expr::new(
            ExprKind::Try {
                expr: Box::new(expr),
            },
            self.span_from(start),
        )
    }

    fn parse_unary_prefix(&mut self, op: UnaryOp, binding_power: u8) -> Expr {
        let start = self.current_span();
        self.advance();
        let operand = self.parse_expr_bp(binding_power);
        Expr::new(
            ExprKind::Unary {
                op,
                operand: Box::new(operand),
            },
            self.span_from(start),
        )
    }

    fn parse_unknown_prefix(&mut self) -> Expr {
        let span = self.current_span();
        self.error(format!("expected expression, found {}", self.peek()), span);
        self.advance();
        Expr::new(
            ExprKind::Literal {
                value: Literal::Unit,
            },
            span,
        )
    }

    // =========================================================================
    // Argument list
    // =========================================================================

    pub(crate) fn parse_arg_list(&mut self) -> Vec<Arg> {
        self.comma_separated(&TokenKind::RParen, Self::parse_arg)
    }

    fn parse_arg(&mut self) -> Arg {
        let start = self.current_span();

        if let TokenKind::Ident(name) = self.peek().clone()
            && matches!(self.peek_nth(1), TokenKind::Colon)
        {
            self.advance(); // ident
            self.advance(); // :
            let value = self.parse_call_arg_expr();
            return Arg {
                name: Some(name),
                value,
                span: self.span_from(start),
            };
        }

        let value = self.parse_call_arg_expr();
        Arg {
            name: None,
            value,
            span: self.span_from(start),
        }
    }

    pub(crate) fn parse_literal_value(&mut self) -> Literal {
        match self.peek().clone() {
            TokenKind::IntLit(s) => {
                self.advance();
                Literal::Int(s)
            }
            TokenKind::FloatLit(s) => {
                self.advance();
                Literal::Float(s)
            }
            TokenKind::True => {
                self.advance();
                Literal::Bool(true)
            }
            TokenKind::False => {
                self.advance();
                Literal::Bool(false)
            }
            _ => {
                self.error(
                    format!("expected literal, found {}", self.peek()),
                    self.current_span(),
                );
                Literal::Unit
            }
        }
    }
}
