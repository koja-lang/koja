//! `protocol Name<...> ... end`, or `protocol Owner.Name<...>` for a
//! protocol nested under a type.
//!
//! Protocol bodies hold method signatures (optionally with default
//! bodies) and `@annotation`-prefixed signatures. Anything else in
//! the body is a parse error with a guiding diagnostic. Method
//! signatures use the same parameter / return-type grammar as
//! top-level `def`, but the body is optional (omitted bodies indicate
//! a required method without a default).

use koja_ast::ast::{Annotation, FunctionOrigin, Item, ProtocolDecl, ProtocolMethod, Visibility};
use koja_ast::token::TokenKind;

use crate::parser::Parser;

impl Parser {
    pub(crate) fn parse_protocol_item(
        &mut self,
        annotations: Vec<Annotation>,
        visibility: Visibility,
    ) -> Item {
        let start = self.current_span();
        self.advance(); // protocol

        let path = self.parse_decl_path();
        let type_params = self.parse_optional_type_params();

        self.skip_newlines();
        let mut methods = Vec::new();
        while !self.at(&TokenKind::End) && !self.at_eof() {
            self.skip_newlines();
            if self.at(&TokenKind::End) {
                break;
            }
            match self.peek().clone() {
                TokenKind::Def | TokenKind::Fn => {
                    methods.push(self.parse_protocol_method(Vec::new()));
                }
                TokenKind::At => {
                    let anns = self.parse_annotations();
                    self.skip_newlines();
                    if self.at_function_keyword() {
                        methods.push(self.parse_protocol_method(anns));
                    } else {
                        let span = self.current_span();
                        self.error(
                            "annotation in protocol must be followed by a function signature"
                                .to_string(),
                            span,
                        );
                    }
                }
                TokenKind::Test => {
                    let span = self.current_span();
                    self.error_with_hint(
                        "`test` is not valid in a protocol body".to_string(),
                        "a protocol has no concrete type to test. Put the test in the \
                         `impl` block of a conforming type"
                            .to_string(),
                        span,
                    );
                    self.parse_test_decl();
                }
                _ => {
                    let span = self.current_span();
                    self.error(
                        format!(
                            "expected function signature in protocol, found {}",
                            self.peek()
                        ),
                        span,
                    );
                    self.advance();
                }
            }
            self.skip_newlines();
        }
        self.expect(&TokenKind::End);

        Item::Protocol(ProtocolDecl {
            annotations,
            visibility,
            path,
            type_params,
            methods,
            span: self.span_from(start),
        })
    }

    fn parse_protocol_method(&mut self, annotations: Vec<Annotation>) -> ProtocolMethod {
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
        let body = if !self.at(&TokenKind::End)
            && !self.at_next_function(old_spelling)
            && !self.at(&TokenKind::At)
            && !self.at(&TokenKind::Test)
        {
            let stmts = self.parse_block();
            self.expect(&TokenKind::End);
            Some(stmts)
        } else {
            None
        };

        ProtocolMethod {
            annotations,
            origin: FunctionOrigin::Explicit,
            name,
            type_params,
            params,
            return_type,
            error_type,
            body,
            span: self.span_from(start),
        }
    }
}
