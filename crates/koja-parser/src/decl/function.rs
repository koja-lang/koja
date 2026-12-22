//! Function declarations.
//!
//! A function has annotations, visibility (`pub` by default, `priv`
//! to make file-local), a name, optional `<T>` type parameters, a
//! parameter list (which may be empty), an optional `-> ReturnType`,
//! and a body. Bodies are omitted for `@extern` / `@intrinsic`
//! signatures and, inside struct/enum/impl bodies, when the *next*
//! token starts another function declaration.
//!
//! A declaration starts with `def`. The `fn` spelling from before
//! 0.22 reports one error and then reads as `def`.

use koja_ast::ast::{
    Annotation, Diagnostic, Edit, Function, FunctionOrigin, Item, Param, TypeExpr, Visibility,
};
use koja_ast::token::TokenKind;

use crate::parser::{Parser, is_function_keyword};

impl Parser {
    pub(crate) fn parse_function_item(
        &mut self,
        annotations: Vec<Annotation>,
        visibility: Visibility,
    ) -> Item {
        Item::Function(self.parse_function_decl(annotations, visibility))
    }

    pub(crate) fn parse_function_decl(
        &mut self,
        annotations: Vec<Annotation>,
        visibility: Visibility,
    ) -> Function {
        let start = self.current_span();
        let old_spelling = self.report_old_function_keyword();
        self.advance(); // def

        let name = self.expect_name();
        let type_params = self.parse_optional_type_params();

        let params = if self.eat(&TokenKind::LParen).is_some() {
            let params = self.parse_param_list();
            self.expect(&TokenKind::RParen);
            params
        } else {
            Vec::new()
        };

        self.skip_newlines();
        let (return_type, error_type) = self.parse_return_signature();

        self.skip_newlines();
        let bodyless_marker = annotations
            .iter()
            .any(|a| a.name == "extern" || a.name == "intrinsic");
        let body = if bodyless_marker
            || self.at_next_function(old_spelling)
            || self.at(&TokenKind::At)
            || (self.at(&TokenKind::Priv) && is_function_keyword(self.peek_nth(1)))
        {
            None
        } else if self.at(&TokenKind::End) {
            self.advance();
            Some(Vec::new())
        } else {
            let stmts = self.parse_block();
            self.expect(&TokenKind::End);
            Some(stmts)
        };

        Function {
            annotations,
            origin: FunctionOrigin::Explicit,
            visibility,
            name,
            type_params,
            params,
            return_type,
            error_type,
            body,
            span: self.span_from(start),
        }
    }

    /// Reports the `fn` spelling of a function declaration, which
    /// 0.22 removed, and returns whether the cursor is at it. The
    /// caller then reads the declaration as if it started with `def`,
    /// so one old line gives one error. The fix rewrites the keyword,
    /// which is the whole difference between the two spellings.
    pub(crate) fn report_old_function_keyword(&mut self) -> bool {
        if !self.at_old_function_keyword() {
            return false;
        }
        let span = self.current_span();
        self.report(
            Diagnostic::error_with_hint(
                "a function declaration starts with `def`",
                "write `def` in place of `fn`. `fn` makes a closure",
                span,
            )
            .with_fix("Replace `fn` with `def`", vec![Edit::replace(span, "def")]),
        );
        true
    }

    /// Parses the optional `-> T` return type and its optional `! E`
    /// error type. A bare `! E` with no return type declares a unit
    /// success, so `def run(args) ! String` means `-> () ! String`.
    pub(crate) fn parse_return_signature(&mut self) -> (Option<TypeExpr>, Option<TypeExpr>) {
        if self.eat(&TokenKind::Arrow).is_none() {
            if self.eat(&TokenKind::Bang).is_some() {
                return (None, Some(self.parse_type_expr()));
            }
            return (None, None);
        }
        let return_type = self.parse_type_expr();
        let error_type = if self.eat(&TokenKind::Bang).is_some() || self.eat_bang_continuation() {
            Some(self.parse_type_expr())
        } else {
            None
        };
        (Some(return_type), error_type)
    }

    /// Consumes a `!` that starts a continuation line after the return
    /// type, the shape a wrapped `-> T` / `! E` tail formats to. No
    /// statement can start with `!`, so the lookahead is unambiguous.
    fn eat_bang_continuation(&mut self) -> bool {
        if !self.at(&TokenKind::Newline) {
            return false;
        }
        let mut n = 0;
        while matches!(self.peek_nth(n), TokenKind::Newline) {
            n += 1;
        }
        if !matches!(self.peek_nth(n), TokenKind::Bang) {
            return false;
        }
        self.skip_newlines();
        self.advance();
        true
    }

    pub(crate) fn parse_param_list(&mut self) -> Vec<Param> {
        let params = self.comma_separated(&TokenKind::RParen, Self::parse_param);
        self.validate_trailing_default_params(&params);
        params
    }

    fn validate_trailing_default_params(&mut self, params: &[Param]) {
        let mut saw_default = false;
        for param in params {
            match param {
                Param::Regular {
                    default: Some(_), ..
                } => saw_default = true,
                Param::Regular {
                    default: None,
                    span,
                    ..
                }
                | Param::Self_ { span, .. }
                    if saw_default =>
                {
                    self.error_with_hint(
                        "required parameters must come before default parameters".into(),
                        "move this parameter before the first default parameter".into(),
                        *span,
                    );
                }
                Param::Regular { .. } | Param::Self_ { .. } => {}
            }
        }
    }

    fn parse_param(&mut self) -> Param {
        let start = self.current_span();

        if self.eat(&TokenKind::Self_).is_some() {
            return Param::Self_ {
                local_id: None,
                span: self.span_from(start),
            };
        }

        let name = self.expect_name();
        self.expect(&TokenKind::Colon);
        let type_expr = self.parse_type_expr();
        let default = if self.eat(&TokenKind::Eq).is_some() {
            Some(self.parse_expr())
        } else {
            None
        };

        Param::Regular {
            name,
            type_expr,
            default,
            local_id: None,
            span: self.span_from(start),
        }
    }
}
