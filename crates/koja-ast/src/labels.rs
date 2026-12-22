//! Short, stable labels for AST shapes used in diagnostics and panics.
//! `expr_kind_label` returns a compact kind name (e.g. `"binary"`), and
//! `bin_op_label` renders the literal source token (`"+"`, `"and"`).
//! `function_type_label` gives every printer one spelling of a
//! function type.

use crate::ast::{BinOp, CompoundOp, ExprKind, Pattern, TypeExpr};
use crate::span::Span;

pub fn expr_kind_label(kind: &ExprKind) -> &'static str {
    match kind {
        ExprKind::Assert { .. } => "assert",
        ExprKind::Binary { .. } => "binary",
        ExprKind::BinaryLiteral { .. } => "binary-literal",
        ExprKind::Call { .. } => "call",
        ExprKind::Closure { .. } => "closure",
        ExprKind::Cond { .. } => "cond",
        ExprKind::EnumConstruction { .. } => "enum-construction",
        ExprKind::Fail { .. } => "fail",
        ExprKind::FieldAccess { .. } => "field-access",
        ExprKind::For { .. } => "for",
        ExprKind::Group { .. } => "group",
        ExprKind::Ident { .. } => "ident",
        ExprKind::If { .. } => "if",
        ExprKind::List { .. } => "list",
        ExprKind::Literal { .. } => "literal",
        ExprKind::Loop { .. } => "loop",
        ExprKind::Map { .. } => "map",
        ExprKind::Match { .. } => "match",
        ExprKind::MethodCall { .. } => "method-call",
        ExprKind::NamedFunctionReference { .. } => "named-function-reference",
        ExprKind::Receive { .. } => "receive",
        ExprKind::Rescue { .. } => "rescue",
        ExprKind::Self_ { .. } => "self",
        ExprKind::ShortClosure { .. } => "short-closure",
        ExprKind::Spawn { .. } => "spawn",
        ExprKind::String { .. } => "string",
        ExprKind::StructConstruction { .. } => "struct-construction",
        ExprKind::Ternary { .. } => "ternary",
        ExprKind::Try { .. } => "try",
        ExprKind::Tuple { .. } => "tuple",
        ExprKind::Unary { .. } => "unary",
        ExprKind::While { .. } => "while",
    }
}

pub fn pattern_kind_label(pattern: &Pattern) -> &'static str {
    match pattern {
        Pattern::Binary { .. } => "binary",
        Pattern::Binding { .. } => "binding",
        Pattern::Constructor { .. } => "constructor",
        Pattern::EnumStruct { .. } => "enum-struct",
        Pattern::EnumTuple { .. } => "enum-tuple",
        Pattern::EnumUnit { .. } => "enum-unit",
        Pattern::List { .. } => "list",
        Pattern::Literal { .. } => "literal",
        Pattern::Or { .. } => "or",
        Pattern::Struct { .. } => "struct",
        Pattern::Tuple { .. } => "tuple",
        Pattern::TypedBinding { .. } => "typed-binding",
        Pattern::UnionMember { .. } => "union-member",
        Pattern::Wildcard { .. } => "wildcard",
    }
}

pub fn pattern_span(pattern: &Pattern) -> Span {
    match pattern {
        Pattern::Binary { span, .. }
        | Pattern::Binding { span, .. }
        | Pattern::Constructor { span, .. }
        | Pattern::EnumStruct { span, .. }
        | Pattern::EnumTuple { span, .. }
        | Pattern::EnumUnit { span, .. }
        | Pattern::List { span, .. }
        | Pattern::Literal { span, .. }
        | Pattern::Or { span, .. }
        | Pattern::Struct { span, .. }
        | Pattern::Tuple { span, .. }
        | Pattern::TypedBinding { span, .. }
        | Pattern::UnionMember { span, .. }
        | Pattern::Wildcard { span, .. } => *span,
    }
}

pub fn type_expr_span(type_expr: &TypeExpr) -> Span {
    match type_expr {
        TypeExpr::Function { span, .. }
        | TypeExpr::Generic { span, .. }
        | TypeExpr::Named { span, .. }
        | TypeExpr::Self_ { span }
        | TypeExpr::Tuple { span, .. }
        | TypeExpr::Union { span, .. }
        | TypeExpr::Unit { span } => *span,
    }
}

/// The source text of a function type, such as `(Int, String -> Bool)`.
/// The caller renders each part. A `None` return type with an error
/// type gives the short form `(Int -> ! E)`.
pub fn function_type_label(
    params: &[String],
    return_type: Option<&str>,
    error_type: Option<&str>,
) -> String {
    let mut out = String::from("(");
    if !params.is_empty() {
        out.push_str(&params.join(", "));
        out.push(' ');
    }
    out.push_str("->");
    if let Some(return_type) = return_type {
        out.push(' ');
        out.push_str(return_type);
    }
    if let Some(error_type) = error_type {
        out.push_str(" ! ");
        out.push_str(error_type);
    }
    out.push(')');
    out
}

/// Returns `true` when a function type prints no return type. This is
/// a unit return type that has an error type after it.
pub fn function_type_omits_return(return_type: &TypeExpr, error_type: Option<&TypeExpr>) -> bool {
    error_type.is_some() && matches!(return_type, TypeExpr::Unit { .. })
}

pub fn bin_op_label(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::And => "and",
        BinOp::Concat => "<>",
        BinOp::Div => "/",
        BinOp::Eq => "==",
        BinOp::Gt => ">",
        BinOp::GtEq => ">=",
        BinOp::Lt => "<",
        BinOp::LtEq => "<=",
        BinOp::Mod => "%",
        BinOp::Mul => "*",
        BinOp::NotEq => "!=",
        BinOp::Or => "or",
        BinOp::Sub => "-",
    }
}

/// Source-token rendering of the binary part of a compound operator
/// (so `+=` reports as `+`, matching `bin_op_label`).
pub fn compound_op_label(op: CompoundOp) -> &'static str {
    match op {
        CompoundOp::Add => "+",
        CompoundOp::Div => "/",
        CompoundOp::Mul => "*",
        CompoundOp::Sub => "-",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn function_type_label_puts_the_params_before_the_arrow() {
        assert_eq!(
            function_type_label(&params(&["Int"]), Some("Bool"), None),
            "(Int -> Bool)"
        );
        assert_eq!(
            function_type_label(&params(&["Int", "String"]), Some("Bool"), None),
            "(Int, String -> Bool)"
        );
        assert_eq!(function_type_label(&[], Some("Int"), None), "(-> Int)");
    }

    #[test]
    fn function_type_label_puts_the_error_type_after_a_bang() {
        assert_eq!(
            function_type_label(&params(&["String"]), Some("Int"), Some("ParseError")),
            "(String -> Int ! ParseError)"
        );
        assert_eq!(
            function_type_label(&params(&["String"]), None, Some("WriteError")),
            "(String -> ! WriteError)"
        );
        assert_eq!(
            function_type_label(&[], None, Some("WriteError")),
            "(-> ! WriteError)"
        );
    }
}
