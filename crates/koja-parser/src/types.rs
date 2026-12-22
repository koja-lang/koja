//! Type-expression parser. It handles the following surface shapes:
//!
//! - `Int`, `String` (`Named` with a single segment)
//! - `Pkg.Type` (`Named` with a dotted path, packages are PascalCase)
//! - `List<Int>`, `Pkg.Container<T>` (`Generic`)
//! - `()` (`Unit`)
//! - `(A, B)` (`Tuple`, always arity 2+, `(A)` is grouping)
//! - `(A, B -> C)` and `(A -> C ! E)` (`Function`)
//! - `fn (A, B) -> C` (`Function`, the spelling before 0.22)
//! - `Self` (`Self_`)
//! - `A | B | C` (`Union`)
//!
//! Lowercase primitive aliases (`bool`, `i32`, …) used to be
//! accepted as a backwards-compatible bridge. They were removed
//! once the canonical PascalCase forms (`Bool`, `Int32`) landed in
//! stdlib and project sources alike.

use koja_ast::ast::{Name, TypeExpr, TypeParam};
use koja_ast::labels::type_expr_span;
use koja_ast::span::Span;
use koja_ast::token::TokenKind;

use crate::parser::{ERROR_IDENT, Parser};

impl Parser {
    pub(crate) fn parse_type_expr(&mut self) -> TypeExpr {
        let first = self.parse_primary_type_expr();
        if !self.at(&TokenKind::Pipe) {
            return first;
        }
        let start_span = type_expr_span(&first);
        let mut types = vec![first];
        while self.eat(&TokenKind::Pipe).is_some() {
            types.push(self.parse_primary_type_expr());
        }
        TypeExpr::Union {
            types,
            span: self.span_from(start_span),
        }
    }

    pub(crate) fn parse_primary_type_expr(&mut self) -> TypeExpr {
        match self.peek().clone() {
            TokenKind::Fn => self.parse_function_type(),
            TokenKind::LParen => self.parse_paren_type(),
            TokenKind::TypeIdent(ref name) if name == "Self" => {
                let span = self.current_span();
                self.advance();
                TypeExpr::Self_ {
                    span: self.span_from(span),
                }
            }
            TokenKind::TypeIdent(_) | TokenKind::Ident(_) => self.parse_dotted_type_path(),
            _ => {
                let span = self.current_span();
                self.error(
                    format!("expected type expression, found {}", self.peek()),
                    span,
                );
                self.advance();
                TypeExpr::named(vec![Name::new(ERROR_IDENT, span)], span)
            }
        }
    }

    fn parse_function_type(&mut self) -> TypeExpr {
        let start = self.current_span();
        self.advance(); // fn
        self.expect(&TokenKind::LParen);

        let params = self.comma_separated(&TokenKind::RParen, Self::parse_type_expr);
        self.expect(&TokenKind::RParen);
        self.expect(&TokenKind::Arrow);
        let return_type = self.parse_type_expr();

        TypeExpr::Function {
            params,
            return_type: Box::new(return_type),
            error_type: None,
            span: self.span_from(start),
        }
    }

    /// Parses a type that opens with `(`. The list before an arrow is
    /// the parameter list of a function type. With no arrow, the result
    /// is unit, a grouping, or a tuple.
    fn parse_paren_type(&mut self) -> TypeExpr {
        let start = self.current_span();
        self.advance(); // (
        self.skip_newlines();
        if self.eat(&TokenKind::RParen).is_some() {
            return TypeExpr::Unit {
                span: self.span_from(start),
            };
        }
        if self.at(&TokenKind::Arrow) {
            return self.parse_function_type_tail(Vec::new(), start);
        }

        let mut elements = vec![self.parse_type_expr()];
        let has_comma = self.eat(&TokenKind::Comma).is_some();
        if has_comma {
            self.skip_newlines();
            loop {
                if self.at(&TokenKind::RParen) || self.at(&TokenKind::Arrow) || self.at_eof() {
                    let span = self.current_span();
                    let message = if self.at(&TokenKind::Arrow) {
                        "function types do not allow a trailing comma before `->`"
                    } else {
                        "tuple types do not allow trailing commas"
                    };
                    self.error(message.to_string(), span);
                    break;
                }
                elements.push(self.parse_type_expr());
                if self.eat(&TokenKind::Comma).is_none() {
                    break;
                }
                self.skip_newlines();
            }
        }
        self.skip_newlines();
        if self.at(&TokenKind::Arrow) {
            return self.parse_function_type_tail(elements, start);
        }
        self.expect(&TokenKind::RParen);
        if has_comma {
            return TypeExpr::Tuple {
                elements,
                span: self.span_from(start),
            };
        }
        elements.remove(0)
    }

    /// Parses the rest of a function type, from the arrow to the closing
    /// parenthesis. A `!` right after the arrow gives a unit return type.
    fn parse_function_type_tail(&mut self, params: Vec<TypeExpr>, start: Span) -> TypeExpr {
        self.advance(); // ->
        self.skip_newlines();
        let return_type = if self.at(&TokenKind::Bang) {
            TypeExpr::Unit {
                span: self.current_span().as_synthetic(),
            }
        } else {
            self.parse_type_expr()
        };
        self.skip_newlines();
        let error_type = self
            .eat(&TokenKind::Bang)
            .map(|_| Box::new(self.parse_type_expr()));
        self.skip_newlines();
        self.expect(&TokenKind::RParen);

        TypeExpr::Function {
            params,
            return_type: Box::new(return_type),
            error_type,
            span: self.span_from(start),
        }
    }

    /// Parse a possibly-dotted type path. Both segments are
    /// canonically `TypeIdent` (e.g. `JSON.Decoder`) since
    /// packages adopted PascalCase, but the parser also accepts a
    /// leading `Ident.` for legacy / mistaken inputs so the
    /// resolver can produce a "package names are PascalCase"
    /// diagnostic later instead of bailing here.
    fn parse_dotted_type_path(&mut self) -> TypeExpr {
        let start = self.current_span();
        let mut path = Vec::new();

        loop {
            match self.peek().clone() {
                TokenKind::Ident(_) => path.push(self.expect_name()),
                TokenKind::TypeIdent(_) => {
                    path.push(self.expect_type_name());
                    while self.eat(&TokenKind::Dot).is_some() {
                        if matches!(self.peek(), TokenKind::TypeIdent(_)) {
                            path.push(self.expect_type_name());
                        } else {
                            break;
                        }
                    }
                    return self.parse_optional_generic_args(path, start);
                }
                _ => break,
            }
            if self.eat(&TokenKind::Dot).is_none() {
                return TypeExpr::named(path, self.span_from(start));
            }
        }

        self.parse_optional_generic_args(path, start)
    }

    fn parse_optional_generic_args(&mut self, path: Vec<Name>, start: Span) -> TypeExpr {
        if self.eat(&TokenKind::Lt).is_none() {
            return TypeExpr::named(path, self.span_from(start));
        }
        let mut args = vec![self.parse_type_expr()];
        while self.eat(&TokenKind::Comma).is_some() {
            args.push(self.parse_type_expr());
        }
        self.expect_gt();
        // Note: we don't route this through `comma_separated`
        // because the closing token here (`Gt` or the `>>`
        // ambiguity) needs the special `expect_gt` handling.
        TypeExpr::generic(path, args, self.span_from(start))
    }

    /// Parse an `impl ... for <target>` type expression. A bare
    /// type-param arg may carry inline conditional-conformance
    /// bounds (`impl Equality for List<T: Equality & Hash>`), which
    /// collect as [`TypeParam`]s while the returned target stays a
    /// plain [`TypeExpr`]. Only impl targets admit this syntax.
    /// Non-nominal targets fall back to [`Self::parse_type_expr`].
    pub(crate) fn parse_impl_target(&mut self) -> (TypeExpr, Vec<TypeParam>) {
        if !matches!(self.peek(), TokenKind::TypeIdent(_)) {
            return (self.parse_type_expr(), Vec::new());
        }
        let start = self.current_span();
        let mut path = vec![self.expect_type_name()];
        while self.eat(&TokenKind::Dot).is_some() {
            if matches!(self.peek(), TokenKind::TypeIdent(_)) {
                path.push(self.expect_type_name());
            } else {
                break;
            }
        }
        if self.eat(&TokenKind::Lt).is_none() {
            let target = TypeExpr::named(path, self.span_from(start));
            return (target, Vec::new());
        }
        let mut args = Vec::new();
        let mut bounds = Vec::new();
        loop {
            args.push(self.parse_impl_target_arg(&mut bounds));
            if self.eat(&TokenKind::Comma).is_none() {
                break;
            }
        }
        self.expect_gt();
        let target = TypeExpr::generic(path, args, self.span_from(start));
        (target, bounds)
    }

    /// One generic arg of an impl target. A `:` after the arg reads
    /// a `Bound (& Bound)*` list into `bounds`, legal only when the
    /// arg is a bare single-segment name (a type param).
    fn parse_impl_target_arg(&mut self, bounds: &mut Vec<TypeParam>) -> TypeExpr {
        let arg = self.parse_type_expr();
        if self.eat(&TokenKind::Colon).is_none() {
            return arg;
        }
        let span = type_expr_span(&arg);
        let mut protocols = vec![self.parse_primary_type_expr()];
        while self.eat(&TokenKind::Ampersand).is_some() {
            protocols.push(self.parse_primary_type_expr());
        }
        match &arg {
            TypeExpr::Named { path, .. } if path.len() == 1 => bounds.push(TypeParam {
                name: path[0].clone(),
                bounds: protocols,
                span,
            }),
            _ => self.error(
                "bounds in an impl target only apply to bare type parameters".to_string(),
                span,
            ),
        }
        arg
    }
}
