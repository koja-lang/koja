//! Compact tree printer for `--emit-ast` output.
//!
//! Replaces Rust's `{:#?}` pretty-debug with a 2-space-indent tree
//! where each node sits on its own line. The header carries the node
//! kind plus a few inlined leaf fields (`name`, `op`, `visibility`,
//! literal payload, ...), and a trailing `@start_line:start_col-
//! end_line:end_col` span suffix. Children hang below at the next
//! indent level.
//!
//! The single public entry point is [`format_file`].
//!
//! Every enum dispatch is exhaustive (no `_` catch-alls) so adding a
//! new AST variant is a compile error until the printer is updated.

use std::fmt::Write as _;

use crate::ast::{
    AliasDecl, AnnotationValue, Arg, BinOp, BinarySegment, BuiltinDecl, ClosureParam, CompoundOp,
    CondArm, Constant, EnumConstructionData, EnumDecl, EnumVariant, EnumVariantData, Expr,
    ExprKind, ExtendBlock, FieldInit, FieldPattern, File, Function, ImplBlock, ImplMember, Item,
    LValue, Literal, MatchArm, Name, Param, Pattern, ProtocolDecl, ProtocolMethod, Statement,
    StringPart, StructDecl, StructField, TestDecl, TypeAlias, TypeExpr, TypeParam, UnaryOp,
    Visibility, path_text,
};
use crate::identifier::{AnonymousKind, Resolution, ResolvedType};
use crate::labels::{function_type_label, function_type_omits_return};
use crate::span::Span;

/// Render `file` as a compact indented tree suitable for `--emit-ast`
/// output. Always returns text that ends with `\n`.
pub fn format_file(file: &File) -> String {
    let mut out = String::new();
    Printer::new(&mut out).file(file);
    out
}

struct Printer<'a> {
    out: &'a mut String,
    depth: usize,
}

impl<'a> Printer<'a> {
    fn new(out: &'a mut String) -> Self {
        Self { out, depth: 0 }
    }

    fn indent_buf(&mut self) {
        for _ in 0..self.depth {
            self.out.push_str("  ");
        }
    }

    /// Emit a label-only line (no span) at the current depth.
    fn line(&mut self, body: &str) {
        self.indent_buf();
        self.out.push_str(body);
        self.out.push('\n');
    }

    /// Emit a header line with a trailing `@span` suffix.
    fn header(&mut self, body: &str, span: Span) {
        self.indent_buf();
        self.out.push_str(body);
        self.out.push(' ');
        self.out.push_str(&format_span(span));
        self.out.push('\n');
    }

    /// Emit `header @span` and run `body` one level deeper.
    fn nested(&mut self, header: &str, span: Span, body: impl FnOnce(&mut Self)) {
        self.header(header, span);
        self.depth += 1;
        body(self);
        self.depth -= 1;
    }

    /// Emit a label-only line and run `body` one level deeper.
    fn section(&mut self, label: &str, body: impl FnOnce(&mut Self)) {
        self.line(label);
        self.depth += 1;
        body(self);
        self.depth -= 1;
    }

    fn file(&mut self, file: &File) {
        let mut header = String::from("File");
        if !file.package.is_empty() {
            let _ = write!(header, " {}", file.package);
        }
        if let Some(path) = &file.path {
            let _ = write!(header, " {:?}", path.display().to_string());
        }
        self.nested(&header, file.span, |p| {
            if !file.comments.is_empty() {
                p.section("comments", |p| {
                    for c in &file.comments {
                        p.header(&format!("Comment {:?}", c.text), c.span);
                    }
                });
            }
            if let Some(body) = &file.body {
                p.section("body", |p| {
                    for stmt in body {
                        p.statement(stmt);
                    }
                });
            }
            if !file.items.is_empty() {
                p.section("items", |p| {
                    for item in &file.items {
                        p.item(item);
                    }
                });
            }
        });
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Alias(alias) => self.alias(alias),
            Item::Builtin(b) => self.builtin_decl(b),
            Item::Constant(c) => self.constant(c),
            Item::Enum(e) => self.enum_decl(e),
            Item::Extend(e) => self.extend_block(e),
            Item::Function(f) => self.function("Function", f),
            Item::Impl(i) => self.impl_block(i),
            Item::Protocol(p) => self.protocol(p),
            Item::Struct(s) => self.struct_decl(s),
            Item::Test(t) => self.test_decl(t),
            Item::TypeAlias(t) => self.type_alias(t),
        }
    }

    fn test_decl(&mut self, t: &TestDecl) {
        let header = format!("TestDecl {:?}", t.description);
        self.nested(&header, t.span, |p| {
            p.section("body", |p| {
                for statement in &t.body {
                    p.statement(statement);
                }
            });
        });
    }

    fn alias(&mut self, alias: &AliasDecl) {
        let header = format!("Alias {} as {}", path_text(&alias.path), alias.local_name);
        self.header(&header, alias.span);
    }

    fn constant(&mut self, c: &Constant) {
        let header = format!("Constant {}", path_text(&c.path));
        self.nested(&header, c.span, |p| {
            p.annotations(&c.annotations);
            if let Some(ty) = &c.type_annotation {
                p.line(&format!("type: {}", type_expr_inline(ty)));
            }
            p.section("value", |p| p.expr(&c.value));
        });
    }

    fn enum_decl(&mut self, e: &EnumDecl) {
        let header = format!(
            "EnumDecl {}{}",
            path_text(&e.path),
            format_type_params(&e.type_params)
        );
        self.nested(&header, e.span, |p| {
            p.annotations(&e.annotations);
            if !e.variants.is_empty() {
                p.section("variants", |p| {
                    for v in &e.variants {
                        p.enum_variant(v);
                    }
                });
            }
            if !e.functions.is_empty() {
                p.section("functions", |p| {
                    for f in &e.functions {
                        p.function("Function", f);
                    }
                });
            }
            p.tests_section(&e.tests);
        });
    }

    fn enum_variant(&mut self, v: &EnumVariant) {
        match &v.data {
            EnumVariantData::Unit => {
                self.header(&format!("EnumVariant {} (Unit)", v.name), v.span);
            }
            EnumVariantData::Tuple(types) => {
                self.nested(&format!("EnumVariant {} (Tuple)", v.name), v.span, |p| {
                    for ty in types {
                        p.line(&format!("type: {}", type_expr_inline(ty)));
                    }
                });
            }
            EnumVariantData::Struct(fields) => {
                self.nested(&format!("EnumVariant {} (Struct)", v.name), v.span, |p| {
                    for f in fields {
                        p.struct_field(f);
                    }
                });
            }
        }
    }

    fn function(&mut self, kind: &str, f: &Function) {
        let header = format!(
            "{} {} ({}){}",
            kind,
            f.name,
            format_visibility(f.visibility),
            format_type_params(&f.type_params),
        );
        self.nested(&header, f.span, |p| {
            p.annotations(&f.annotations);
            if !f.params.is_empty() {
                p.section("params", |p| {
                    for param in &f.params {
                        p.param(param);
                    }
                });
            }
            if let Some(ret) = &f.return_type {
                p.line(&format!("return: {}", type_expr_inline(ret)));
            }
            if let Some(err) = &f.error_type {
                p.line(&format!("error: {}", type_expr_inline(err)));
            }
            match &f.body {
                Some(body) => p.section("body", |p| {
                    for stmt in body {
                        p.statement(stmt);
                    }
                }),
                None => p.line("body: <none>"),
            }
        });
    }

    fn impl_block(&mut self, i: &ImplBlock) {
        self.nested("ImplBlock", i.span, |p| {
            p.line(&format!("target: {}", type_expr_inline(&i.target)));
            if !i.target_bounds.is_empty() {
                p.line(&format!(
                    "target_bounds: {}",
                    format_type_params(&i.target_bounds),
                ));
            }
            p.line(&format!("trait: {}", type_expr_inline(&i.trait_expr)));
            if !i.members.is_empty() {
                p.section("members", |p| {
                    for m in &i.members {
                        p.impl_member(m);
                    }
                });
            }
            p.tests_section(&i.tests);
        });
    }

    fn extend_block(&mut self, e: &ExtendBlock) {
        self.nested("ExtendBlock", e.span, |p| {
            p.line(&format!("target: {}", type_expr_inline(&e.target)));
            if !e.members.is_empty() {
                p.section("members", |p| {
                    for m in &e.members {
                        p.impl_member(m);
                    }
                });
            }
            p.tests_section(&e.tests);
        });
    }

    fn impl_member(&mut self, m: &ImplMember) {
        match m {
            ImplMember::Function(f) => self.function("Function", f),
            ImplMember::TypeAlias(t) => self.type_alias(t),
        }
    }

    fn protocol(&mut self, p: &ProtocolDecl) {
        let header = format!(
            "ProtocolDecl {}{}",
            path_text(&p.path),
            format_type_params(&p.type_params),
        );
        self.nested(&header, p.span, |printer| {
            printer.annotations(&p.annotations);
            if !p.methods.is_empty() {
                printer.section("methods", |printer| {
                    for method in &p.methods {
                        printer.protocol_method(method);
                    }
                });
            }
        });
    }

    fn protocol_method(&mut self, m: &ProtocolMethod) {
        let header = format!(
            "ProtocolMethod {}{}",
            m.name,
            format_type_params(&m.type_params)
        );
        self.nested(&header, m.span, |p| {
            p.annotations(&m.annotations);
            if !m.params.is_empty() {
                p.section("params", |p| {
                    for param in &m.params {
                        p.param(param);
                    }
                });
            }
            if let Some(ret) = &m.return_type {
                p.line(&format!("return: {}", type_expr_inline(ret)));
            }
            if let Some(err) = &m.error_type {
                p.line(&format!("error: {}", type_expr_inline(err)));
            }
            match &m.body {
                Some(body) => p.section("body", |p| {
                    for stmt in body {
                        p.statement(stmt);
                    }
                }),
                None => p.line("body: <required>"),
            }
        });
    }

    fn builtin_decl(&mut self, b: &BuiltinDecl) {
        let header = format!(
            "BuiltinDecl {}{}",
            path_text(&b.path),
            format_type_params(&b.type_params)
        );
        self.nested(&header, b.span, |p| {
            p.annotations(&b.annotations);
            if !b.functions.is_empty() {
                p.section("functions", |p| {
                    for f in &b.functions {
                        p.function("Function", f);
                    }
                });
            }
            p.tests_section(&b.tests);
        });
    }

    fn struct_decl(&mut self, s: &StructDecl) {
        let header = format!(
            "StructDecl {}{}",
            path_text(&s.path),
            format_type_params(&s.type_params)
        );
        self.nested(&header, s.span, |p| {
            p.annotations(&s.annotations);
            if !s.fields.is_empty() {
                p.section("fields", |p| {
                    for f in &s.fields {
                        p.struct_field(f);
                    }
                });
            }
            if !s.functions.is_empty() {
                p.section("functions", |p| {
                    for f in &s.functions {
                        p.function("Function", f);
                    }
                });
            }
            p.tests_section(&s.tests);
        });
    }

    fn tests_section(&mut self, tests: &[TestDecl]) {
        if tests.is_empty() {
            return;
        }
        self.section("tests", |p| {
            for t in tests {
                p.test_decl(t);
            }
        });
    }

    fn struct_field(&mut self, f: &StructField) {
        let header = format!("{}: {}", f.name, type_expr_inline(&f.type_expr));
        if f.default.is_some() {
            self.nested(&header, f.span, |p| {
                if let Some(expr) = &f.default {
                    p.section("default", |p| p.expr(expr));
                }
            });
        } else {
            self.header(&header, f.span);
        }
    }

    fn type_alias(&mut self, t: &TypeAlias) {
        let header = format!("TypeAlias {}", t.name);
        self.nested(&header, t.span, |p| {
            p.annotations(&t.annotations);
            p.line(&format!("type: {}", type_expr_inline(&t.type_expr)));
        });
    }

    fn statement(&mut self, stmt: &Statement) {
        match stmt {
            Statement::Expr(expr) => self.expr(expr),
            Statement::Assignment {
                target,
                type_annotation,
                value,
                span,
            } => self.nested("Assignment", *span, |p| {
                p.line(&format!("target: {}", format_lvalue(target)));
                if let Some(ty) = type_annotation {
                    p.line(&format!("type: {}", type_expr_inline(ty)));
                }
                p.section("value", |p| p.expr(value));
            }),
            Statement::CompoundAssign {
                target,
                op,
                value,
                span,
            } => self.nested(
                &format!("CompoundAssign {}", format_compound_op(*op)),
                *span,
                |p| {
                    p.line(&format!("target: {}", format_lvalue(target)));
                    p.section("value", |p| p.expr(value));
                },
            ),
            Statement::Return { value, span } => match value {
                Some(expr) => self.nested("Return", *span, |p| p.expr(expr)),
                None => self.header("Return", *span),
            },
            Statement::Break { span } => self.header("Break", *span),
            Statement::Destructure {
                pattern,
                value,
                span,
            } => self.nested("Destructure", *span, |p| {
                p.section("pattern", |p| p.pattern(pattern));
                p.section("value", |p| p.expr(value));
            }),
        }
    }

    fn expr(&mut self, expr: &Expr) {
        let head = expr_header(expr);
        let has_children = expr_has_children(&expr.kind);
        if has_children {
            self.nested(&head, expr.span, |p| p.expr_children(&expr.kind));
        } else {
            self.header(&head, expr.span);
        }
    }

    fn expr_children(&mut self, kind: &ExprKind) {
        match kind {
            ExprKind::Assert {
                condition, message, ..
            } => {
                self.expr(condition);
                if let Some(message) = message {
                    self.expr(message);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                self.expr(left);
                self.expr(right);
            }
            ExprKind::BinaryLiteral { segments } => {
                for seg in segments {
                    self.binary_segment(seg);
                }
            }
            ExprKind::Call { callee, args, .. } => {
                self.section("callee", |p| p.expr(callee));
                if !args.is_empty() {
                    self.section("args", |p| {
                        for arg in args {
                            p.arg(arg);
                        }
                    });
                }
            }
            ExprKind::Closure {
                params,
                return_type,
                body,
            } => {
                if !params.is_empty() {
                    self.section("params", |p| {
                        for param in params {
                            p.closure_param(param);
                        }
                    });
                }
                if let Some(ret) = return_type {
                    self.line(&format!("return: {}", type_expr_inline(ret)));
                }
                self.section("body", |p| {
                    for stmt in body {
                        p.statement(stmt);
                    }
                });
            }
            ExprKind::Cond { arms, else_body } => {
                for arm in arms {
                    self.cond_arm(arm);
                }
                if let Some(body) = else_body {
                    self.section("else", |p| {
                        for stmt in body {
                            p.statement(stmt);
                        }
                    });
                }
            }
            ExprKind::EnumConstruction { data, .. } => match data {
                EnumConstructionData::Unit => {}
                EnumConstructionData::Tuple(values) => {
                    for v in values {
                        self.expr(v);
                    }
                }
                EnumConstructionData::Struct(fields) => {
                    for f in fields {
                        self.field_init(f);
                    }
                }
            },
            ExprKind::Fail { value } => self.expr(value),
            ExprKind::FieldAccess { receiver, .. } => {
                self.expr(receiver);
            }
            ExprKind::For {
                pattern,
                iterable,
                body,
            } => {
                self.section("pattern", |p| p.pattern(pattern));
                self.section("iterable", |p| p.expr(iterable));
                self.section("body", |p| {
                    for stmt in body {
                        p.statement(stmt);
                    }
                });
            }
            ExprKind::Group { expr } => self.expr(expr),
            ExprKind::Ident { .. } => {}
            ExprKind::If {
                condition,
                then_body,
                else_body,
            } => {
                self.section("condition", |p| p.expr(condition));
                self.section("then", |p| {
                    for stmt in then_body {
                        p.statement(stmt);
                    }
                });
                if let Some(body) = else_body {
                    self.section("else", |p| {
                        for stmt in body {
                            p.statement(stmt);
                        }
                    });
                }
            }
            ExprKind::List { elements } => {
                for e in elements {
                    self.expr(e);
                }
            }
            ExprKind::Literal { .. } => {}
            ExprKind::Loop { body } => {
                for stmt in body {
                    self.statement(stmt);
                }
            }
            ExprKind::Map { entries } => {
                for (key, value) in entries {
                    self.section("entry", |p| {
                        p.section("key", |p| p.expr(key));
                        p.section("value", |p| p.expr(value));
                    });
                }
            }
            ExprKind::Match { subject, arms } => {
                self.section("subject", |p| p.expr(subject));
                for arm in arms {
                    self.match_arm(arm);
                }
            }
            ExprKind::NamedFunctionReference { .. } => {}
            ExprKind::MethodCall { receiver, args, .. } => {
                self.section("receiver", |p| p.expr(receiver));
                if !args.is_empty() {
                    self.section("args", |p| {
                        for arg in args {
                            p.arg(arg);
                        }
                    });
                }
            }
            ExprKind::Receive {
                arms,
                after_timeout,
                after_body,
            } => {
                for arm in arms {
                    self.match_arm(arm);
                }
                if let Some(timeout) = after_timeout {
                    self.section("after_timeout", |p| p.expr(timeout));
                    self.section("after_body", |p| {
                        for stmt in after_body {
                            p.statement(stmt);
                        }
                    });
                }
            }
            ExprKind::Rescue {
                subject, handler, ..
            } => {
                self.section("subject", |p| p.expr(subject));
                self.section("handler", |p| p.expr(handler));
            }
            ExprKind::Self_ { .. } => {}
            ExprKind::ShortClosure { params, body } => {
                if !params.is_empty() {
                    self.section("params", |p| {
                        for param in params {
                            p.closure_param(param);
                        }
                    });
                }
                self.section("body", |p| p.expr(body));
            }
            ExprKind::Spawn { expr } => self.expr(expr),
            ExprKind::String { parts, .. } => {
                for part in parts {
                    self.string_part(part);
                }
            }
            ExprKind::StructConstruction { fields, .. } => {
                for f in fields {
                    self.field_init(f);
                }
            }
            ExprKind::Ternary {
                condition,
                then_expr,
                else_expr,
            } => {
                self.section("condition", |p| p.expr(condition));
                self.section("then", |p| p.expr(then_expr));
                self.section("else", |p| p.expr(else_expr));
            }
            ExprKind::Try { expr } => self.expr(expr),
            ExprKind::Tuple { elements } => {
                for e in elements {
                    self.expr(e);
                }
            }
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::While { condition, body } => {
                self.section("condition", |p| p.expr(condition));
                self.section("body", |p| {
                    for stmt in body {
                        p.statement(stmt);
                    }
                });
            }
        }
    }

    fn match_arm(&mut self, arm: &MatchArm) {
        self.nested("arm", arm.span, |p| {
            p.section("pattern", |p| p.pattern(&arm.pattern));
            if let Some(guard) = &arm.guard {
                p.section("guard", |p| p.expr(guard));
            }
            p.section("body", |p| {
                for stmt in &arm.body {
                    p.statement(stmt);
                }
            });
        });
    }

    fn cond_arm(&mut self, arm: &CondArm) {
        self.nested("arm", arm.span, |p| {
            p.section("condition", |p| p.expr(&arm.condition));
            p.section("body", |p| {
                for stmt in &arm.body {
                    p.statement(stmt);
                }
            });
        });
    }

    fn arg(&mut self, arg: &Arg) {
        let header = match &arg.name {
            Some(name) => format!("Arg {name}:"),
            None => String::from("Arg"),
        };
        self.nested(&header, arg.span, |p| p.expr(&arg.value));
    }

    fn field_init(&mut self, f: &FieldInit) {
        self.nested(&format!("field {}", f.name), f.span, |p| p.expr(&f.value));
    }

    fn string_part(&mut self, part: &StringPart) {
        match part {
            StringPart::Literal { value, span } => {
                self.header(&format!("literal {value:?}"), *span);
            }
            StringPart::Interpolation { expr, format, span } => {
                let header = match format {
                    Some(fmt) => format!("interpolation fmt={fmt:?}"),
                    None => String::from("interpolation"),
                };
                self.nested(&header, *span, |p| p.expr(expr));
            }
        }
    }

    fn binary_segment(&mut self, seg: &BinarySegment) {
        self.nested("segment", seg.span, |p| {
            p.section("value", |p| p.expr(&seg.value));
            if let Some(size) = &seg.size {
                p.section("size", |p| p.expr(size));
            }
            p.line(&format!("unit: {:?}", seg.unit));
            if let Some(s) = seg.signedness {
                p.line(&format!("signedness: {s:?}"));
            }
            if let Some(e) = seg.endianness {
                p.line(&format!("endianness: {e:?}"));
            }
            if let Some(ann) = &seg.type_ann {
                p.line(&format!("type: {}", type_expr_inline(ann)));
            }
        });
    }

    fn param(&mut self, param: &Param) {
        match param {
            Param::Self_ { span, .. } => {
                self.header("Self", *span);
            }
            Param::Regular {
                name,
                type_expr,
                default,
                span,
                ..
            } => {
                let header = format!("Regular {}: {}", name, type_expr_inline(type_expr));
                if default.is_some() {
                    self.nested(&header, *span, |p| {
                        if let Some(def) = default {
                            p.section("default", |p| p.expr(def));
                        }
                    });
                } else {
                    self.header(&header, *span);
                }
            }
        }
    }

    fn closure_param(&mut self, param: &ClosureParam) {
        match param {
            ClosureParam::Name {
                name,
                span,
                type_expr,
                ..
            } => {
                let mut header = format!("Name {name}");
                if let Some(ty) = type_expr {
                    let _ = write!(header, ": {}", type_expr_inline(ty));
                }
                self.header(&header, *span);
            }
            ClosureParam::Wildcard {
                span, type_expr, ..
            } => {
                let mut header = String::from("Wildcard");
                if let Some(ty) = type_expr {
                    let _ = write!(header, ": {}", type_expr_inline(ty));
                }
                self.header(&header, *span);
            }
        }
    }

    fn pattern(&mut self, pat: &Pattern) {
        match pat {
            Pattern::Wildcard { span } => self.header("Wildcard", *span),
            Pattern::Literal { value, span, .. } => {
                self.header(&format!("Literal {}", format_literal(value)), *span);
            }
            Pattern::Binary { segments, span } => {
                self.nested("Binary", *span, |p| {
                    for seg in segments {
                        p.binary_segment(seg);
                    }
                });
            }
            Pattern::Binding { name, span, .. } => {
                self.header(&format!("Binding {name}"), *span);
            }
            Pattern::EnumUnit {
                type_path,
                variant,
                span,
                ..
            } => {
                let header = enum_pattern_header("EnumUnit", type_path, variant);
                self.header(&header, *span);
            }
            Pattern::EnumTuple {
                type_path,
                variant,
                elements,
                span,
                ..
            } => {
                let header = enum_pattern_header("EnumTuple", type_path, variant);
                self.nested(&header, *span, |p| {
                    for e in elements {
                        p.pattern(e);
                    }
                });
            }
            Pattern::EnumStruct {
                type_path,
                variant,
                fields,
                span,
                ..
            } => {
                let header = enum_pattern_header("EnumStruct", type_path, variant);
                self.nested(&header, *span, |p| {
                    for f in fields {
                        p.field_pattern(f);
                    }
                });
            }
            Pattern::Constructor {
                name,
                elements,
                span,
            } => {
                let header = format!("Constructor {name}");
                self.nested(&header, *span, |p| {
                    for e in elements {
                        p.pattern(e);
                    }
                });
            }
            Pattern::Struct {
                type_path,
                fields,
                span,
                ..
            } => {
                let header = format!("Struct {}", path_text(type_path));
                self.nested(&header, *span, |p| {
                    for f in fields {
                        p.field_pattern(f);
                    }
                });
            }
            Pattern::TypedBinding {
                name,
                type_expr,
                span,
                ..
            } => {
                self.header(
                    &format!("TypedBinding {name}: {}", type_expr_inline(type_expr)),
                    *span,
                );
            }
            Pattern::UnionMember {
                member_type,
                pattern,
                span,
            } => {
                let header = format!("UnionMember {}", format_resolved_type(member_type));
                self.nested(&header, *span, |p| p.pattern(pattern));
            }
            Pattern::List { elements, span } => {
                self.nested("List", *span, |p| {
                    for e in elements {
                        p.pattern(e);
                    }
                });
            }
            Pattern::Tuple { elements, span } => {
                self.nested("Tuple", *span, |p| {
                    for e in elements {
                        p.pattern(e);
                    }
                });
            }
            Pattern::Or { patterns, span } => {
                self.nested("Or", *span, |p| {
                    for pat in patterns {
                        p.pattern(pat);
                    }
                });
            }
        }
    }

    fn field_pattern(&mut self, f: &FieldPattern) {
        self.nested(&format!("field {}", f.name), f.span, |p| {
            p.pattern(&f.pattern)
        });
    }

    fn annotations(&mut self, annotations: &[crate::ast::Annotation]) {
        if annotations.is_empty() {
            return;
        }
        self.section("annotations", |p| {
            for a in annotations {
                let header = match &a.value {
                    None => format!("@{}", a.name),
                    Some(AnnotationValue::String(s)) => format!("@{} {s:?}", a.name),
                    Some(AnnotationValue::False) => format!("@{} false", a.name),
                };
                p.header(&header, a.span);
            }
        });
    }
}

// Header helpers, pure functions producing the single-line label for
// each node. Keeping these separate from Printer keeps the walker
// small and makes header shape easy to eyeball.

fn expr_header(expr: &Expr) -> String {
    let mut out = match &expr.kind {
        ExprKind::Assert { .. } => String::from("Assert"),
        ExprKind::Binary { op, .. } => format!("Binary {}", format_bin_op(*op)),
        ExprKind::BinaryLiteral { .. } => String::from("BinaryLiteral"),
        ExprKind::Call { .. } => String::from("Call"),
        ExprKind::Closure { .. } => String::from("Closure"),
        ExprKind::Cond { .. } => String::from("Cond"),
        ExprKind::EnumConstruction {
            type_path,
            variant,
            data,
        } => format!(
            "EnumConstruction {}.{} ({})",
            path_text(type_path),
            variant,
            enum_ctor_data_label(data),
        ),
        ExprKind::Fail { .. } => String::from("Fail"),
        ExprKind::FieldAccess { field, .. } => format!("FieldAccess .{field}"),
        ExprKind::For { .. } => String::from("For"),
        ExprKind::Group { .. } => String::from("Group"),
        ExprKind::Ident { name, resolution } => match resolution {
            Resolution::Global(id) => format!("Ident {name} -> {id}"),
            Resolution::Local(local_id) => format!("Ident {name} -> local {local_id}"),
            Resolution::TypeParam { owner, index } => {
                format!("Ident {name} -> type param of {owner} #{index}")
            }
            Resolution::Unresolved => format!("Ident {name}"),
        },
        ExprKind::If { .. } => String::from("If"),
        ExprKind::List { elements } => format!("List ({} elems)", elements.len()),
        ExprKind::Literal { value } => format!("Literal {}", format_literal(value)),
        ExprKind::Loop { .. } => String::from("Loop"),
        ExprKind::Map { entries } => format!("Map ({} entries)", entries.len()),
        ExprKind::Match { .. } => String::from("Match"),
        ExprKind::MethodCall { method, .. } => format!("MethodCall .{method}"),
        ExprKind::NamedFunctionReference {
            path,
            arity,
            target,
        } => match target {
            Resolution::Global(id) => {
                format!(
                    "NamedFunctionReference &{}/{} -> {id}",
                    path_text(path),
                    arity
                )
            }
            Resolution::Local(local_id) => format!(
                "NamedFunctionReference &{}/{} -> local {local_id}",
                path_text(path),
                arity,
            ),
            Resolution::TypeParam { owner, index } => format!(
                "NamedFunctionReference &{}/{} -> type param of {owner} #{index}",
                path_text(path),
                arity,
            ),
            Resolution::Unresolved => {
                format!("NamedFunctionReference &{}/{}", path_text(path), arity)
            }
        },
        ExprKind::Receive { .. } => String::from("Receive"),
        ExprKind::Rescue { binder, .. } => match binder {
            Some(name) => format!("Rescue {name}"),
            None => String::from("Rescue _"),
        },
        ExprKind::Self_ { .. } => String::from("Self"),
        ExprKind::ShortClosure { .. } => String::from("ShortClosure"),
        ExprKind::Spawn { .. } => String::from("Spawn"),
        ExprKind::String { multiline, .. } => {
            if *multiline {
                String::from("String (multiline)")
            } else {
                String::from("String")
            }
        }
        ExprKind::StructConstruction { type_path, .. } => {
            format!("StructConstruction {}", path_text(type_path))
        }
        ExprKind::Ternary { .. } => String::from("Ternary"),
        ExprKind::Try { .. } => String::from("Try"),
        ExprKind::Tuple { elements } => format!("Tuple ({} elems)", elements.len()),
        ExprKind::Unary { op, .. } => format!("Unary {}", format_unary_op(*op)),
        ExprKind::While { .. } => String::from("While"),
    };
    if !matches!(expr.resolution, ResolvedType::Unresolved) {
        let _ = write!(out, " ~> {}", format_resolved_type(&expr.resolution));
    }
    out
}

/// Compact rendering of a [`ResolvedType`] for `--emit-ast` output.
/// `Named` leaves show the head `<id>`, and generics show `<id><arg, ...>`
/// recursively. Anonymous function types render as
/// `(T, U -> R)`. Unresolved heads render as `?` and a failed
/// node as `!` so partial resolution states are visible during
/// development.
fn format_resolved_type(ty: &ResolvedType) -> String {
    match ty {
        ResolvedType::Anonymous(AnonymousKind::Function { params, ret }) => {
            let rendered_params: Vec<String> = params.iter().map(format_resolved_type).collect();
            function_type_label(&rendered_params, Some(&format_resolved_type(ret)), None)
        }
        ResolvedType::Anonymous(AnonymousKind::Tuple { elements }) => {
            let rendered: Vec<String> = elements.iter().map(format_resolved_type).collect();
            format!("({})", rendered.join(", "))
        }
        ResolvedType::Anonymous(AnonymousKind::Union { members }) => members
            .iter()
            .map(format_resolved_type)
            .collect::<Vec<_>>()
            .join(" | "),
        ResolvedType::Named {
            resolution,
            type_args,
        } => {
            let head = match resolution {
                Resolution::Global(id) => id.to_string(),
                Resolution::Local(local_id) => format!("local {local_id}"),
                Resolution::TypeParam { owner, index } => format!("typeparam {owner}#{index}"),
                Resolution::Unresolved => String::from("?"),
            };
            if type_args.is_empty() {
                head
            } else {
                let args: Vec<String> = type_args.iter().map(format_resolved_type).collect();
                format!("{head}<{}>", args.join(", "))
            }
        }
        ResolvedType::Failed => String::from("!"),
        ResolvedType::Unresolved => String::from("?"),
    }
}

fn expr_has_children(kind: &ExprKind) -> bool {
    match kind {
        ExprKind::Assert { .. }
        | ExprKind::Binary { .. }
        | ExprKind::BinaryLiteral { .. }
        | ExprKind::Call { .. }
        | ExprKind::Closure { .. }
        | ExprKind::Cond { .. }
        | ExprKind::Fail { .. }
        | ExprKind::FieldAccess { .. }
        | ExprKind::For { .. }
        | ExprKind::Group { .. }
        | ExprKind::If { .. }
        | ExprKind::Loop { .. }
        | ExprKind::Match { .. }
        | ExprKind::MethodCall { .. }
        | ExprKind::Receive { .. }
        | ExprKind::Rescue { .. }
        | ExprKind::ShortClosure { .. }
        | ExprKind::Spawn { .. }
        | ExprKind::Ternary { .. }
        | ExprKind::Try { .. }
        | ExprKind::Tuple { .. }
        | ExprKind::Unary { .. }
        | ExprKind::While { .. } => true,
        ExprKind::EnumConstruction { data, .. } => !matches!(data, EnumConstructionData::Unit),
        ExprKind::List { elements } => !elements.is_empty(),
        ExprKind::Map { entries } => !entries.is_empty(),
        ExprKind::String { parts, .. } => !parts.is_empty(),
        ExprKind::StructConstruction { fields, .. } => !fields.is_empty(),
        ExprKind::Ident { .. }
        | ExprKind::Literal { .. }
        | ExprKind::NamedFunctionReference { .. }
        | ExprKind::Self_ { .. } => false,
    }
}

fn enum_ctor_data_label(data: &EnumConstructionData) -> &'static str {
    match data {
        EnumConstructionData::Unit => "Unit",
        EnumConstructionData::Tuple(_) => "Tuple",
        EnumConstructionData::Struct(_) => "Struct",
    }
}

fn enum_pattern_header(kind: &str, type_path: &[Name], variant: &Name) -> String {
    format!("{kind} {}.{variant}", path_text(type_path))
}

fn format_span(span: Span) -> String {
    format!("@{span}")
}

fn format_bin_op(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "Add",
        BinOp::And => "And",
        BinOp::Concat => "Concat",
        BinOp::Div => "Div",
        BinOp::Eq => "Eq",
        BinOp::Gt => "Gt",
        BinOp::GtEq => "GtEq",
        BinOp::Lt => "Lt",
        BinOp::LtEq => "LtEq",
        BinOp::Mod => "Mod",
        BinOp::Mul => "Mul",
        BinOp::NotEq => "NotEq",
        BinOp::Or => "Or",
        BinOp::Sub => "Sub",
    }
}

fn format_unary_op(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Neg => "Neg",
        UnaryOp::Not => "Not",
    }
}

fn format_visibility(v: Visibility) -> &'static str {
    match v {
        Visibility::Private => "Private",
        Visibility::Public => "Public",
    }
}

fn format_compound_op(op: CompoundOp) -> &'static str {
    match op {
        CompoundOp::Add => "Add",
        CompoundOp::Div => "Div",
        CompoundOp::Mul => "Mul",
        CompoundOp::Sub => "Sub",
    }
}

fn format_literal(lit: &Literal) -> String {
    match lit {
        Literal::Bool(b) => format!("Bool {b}"),
        Literal::Float(s) => format!("Float {s}"),
        Literal::Int(s) => format!("Int {s}"),
        Literal::String(s) => format!("String {s:?}"),
        Literal::Unit => String::from("Unit"),
    }
}

fn format_lvalue(lv: &LValue) -> String {
    path_text(&lv.segments)
}

fn format_type_params(params: &[TypeParam]) -> String {
    if params.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = params
        .iter()
        .map(|p| {
            if p.bounds.is_empty() {
                p.name.text.clone()
            } else {
                format!(
                    "{}: {}",
                    p.name,
                    p.bounds
                        .iter()
                        .map(type_expr_brief)
                        .collect::<Vec<_>>()
                        .join(" & "),
                )
            }
        })
        .collect();
    format!("<{}>", parts.join(", "))
}

/// Single-line, source-like rendering of a [`TypeExpr`] suitable for
/// inlining on a header. Retains the AST kind tag on the outermost
/// level (`Named`, `Generic`, ...) but renders inner type arguments
/// without the tag so nested generics stay readable.
fn type_expr_inline(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Named { path, .. } => format!("Named {}", path_text(path)),
        TypeExpr::Generic { path, args, .. } => format!(
            "Generic {}<{}>",
            path_text(path),
            args.iter()
                .map(type_expr_brief)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        TypeExpr::Unit { .. } => String::from("Unit"),
        TypeExpr::Self_ { .. } => String::from("Self"),
        TypeExpr::Function {
            params,
            return_type,
            error_type,
            ..
        } => format!(
            "Function {}",
            function_type_brief(params, return_type, error_type.as_deref()),
        ),
        TypeExpr::Tuple { elements, .. } => format!(
            "Tuple ({})",
            elements
                .iter()
                .map(type_expr_brief)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        TypeExpr::Union { types, .. } => format!(
            "Union {}",
            types
                .iter()
                .map(type_expr_brief)
                .collect::<Vec<_>>()
                .join(" | "),
        ),
    }
}

/// Compact source-like rendering with no AST kind tag. Used when a
/// `TypeExpr` appears inside a `Generic` / `Function` / `Union`
/// argument where context already disambiguates.
fn type_expr_brief(t: &TypeExpr) -> String {
    match t {
        TypeExpr::Named { path, .. } => path_text(path),
        TypeExpr::Generic { path, args, .. } => format!(
            "{}<{}>",
            path_text(path),
            args.iter()
                .map(type_expr_brief)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        TypeExpr::Unit { .. } => String::from("()"),
        TypeExpr::Self_ { .. } => String::from("Self"),
        TypeExpr::Function {
            params,
            return_type,
            error_type,
            ..
        } => function_type_brief(params, return_type, error_type.as_deref()),
        TypeExpr::Tuple { elements, .. } => format!(
            "({})",
            elements
                .iter()
                .map(type_expr_brief)
                .collect::<Vec<_>>()
                .join(", "),
        ),
        TypeExpr::Union { types, .. } => types
            .iter()
            .map(type_expr_brief)
            .collect::<Vec<_>>()
            .join(" | "),
    }
}

/// Source-like rendering of a function type with no AST kind tag.
fn function_type_brief(
    params: &[TypeExpr],
    return_type: &TypeExpr,
    error_type: Option<&TypeExpr>,
) -> String {
    let params: Vec<String> = params.iter().map(type_expr_brief).collect();
    let return_type = (!function_type_omits_return(return_type, error_type))
        .then(|| type_expr_brief(return_type));
    let error_type = error_type.map(type_expr_brief);
    function_type_label(&params, return_type.as_deref(), error_type.as_deref())
}
