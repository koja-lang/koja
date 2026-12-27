//! Calls of a closure value. `f(args)` on a local and
//! `value.apply(args)` on any value check their arguments here
//! against the function type of the value.
//!
//! The module also builds the diagnostics for a call that has to use
//! `apply`. A closure in a field, a callee that is not a name, and a
//! name that a local shares with a function each have one.

use koja_ast::ast::{Arg, Diagnostic, Edit, Expr, ExprKind, Name};
use koja_ast::identifier::{AnonymousKind, GlobalRegistryId, ResolvedType};
use koja_ast::span::Span;

use super::super::ctx::Resolver;
use super::super::expr::resolve_expr;
use super::super::types::peel_alias;
use super::{call_shape, resolve_args, validate_call_signature};
use crate::pipeline::unify::{Substitution, substitute};
use crate::registry::{
    Dispatch, DisplayStyle, GlobalKind, GlobalRegistry, RegistryEntry, ResolvedParam, display_type,
};

/// The method name that calls a closure value.
pub(in crate::pipeline::resolve) const APPLY: &str = "apply";

/// The function type of a closure value, with any alias peeled.
pub(super) struct ClosureType {
    pub(super) params: Vec<ResolvedType>,
    return_type: ResolvedType,
}

impl ClosureType {
    /// `None` when `ty` is not a function type.
    pub(super) fn of(ty: &ResolvedType, registry: &GlobalRegistry) -> Option<Self> {
        match peel_alias(ty, registry) {
            ResolvedType::Anonymous(AnonymousKind::Function { params, ret }) => Some(Self {
                params,
                return_type: *ret,
            }),
            _ => None,
        }
    }

    /// A function type has no parameter names, so each one is
    /// `arg<index>` in a diagnostic.
    pub(super) fn expected_params(&self) -> Vec<ResolvedParam> {
        self.params
            .iter()
            .enumerate()
            .map(|(index, ty)| ResolvedParam {
                name: format!("arg{index}"),
                ty: ty.clone(),
            })
            .collect()
    }
}

/// Check `args` against `closure` and return the type of the call.
/// `label` names the callee in a diagnostic.
pub(super) fn resolve_closure_call(
    closure: ClosureType,
    args: &mut [Arg],
    label: &str,
    call_span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let expected = closure.expected_params();
    resolve_args(args, Some(&expected), resolver, diagnostics);
    validate_call_signature(args, &expected, label, call_span, resolver, diagnostics);
    closure.return_type
}

/// Resolve `callee(args)` where `callee` is not a name, as in
/// `add(1)(2)`. This is always an error. A closure there takes
/// `apply`, and the fix adds it.
pub(super) fn resolve_unnamed_callee(
    callee: &mut Expr,
    args: &mut [Arg],
    call_span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    resolve_expr(callee, resolver, diagnostics);
    let Some(closure) = ClosureType::of(&callee.resolution, resolver.registry) else {
        resolve_args(args, None, resolver, diagnostics);
        if !matches!(callee.resolution, ResolvedType::Failed) {
            diagnostics.push(Diagnostic::error(
                format!(
                    "cannot call this value because it is `{}`, not a function",
                    display_type(&callee.resolution, resolver.registry, DisplayStyle::Source),
                ),
                callee.span,
            ));
        }
        return ResolvedType::Failed;
    };
    diagnostics.push(
        Diagnostic::error_with_hint(
            "only a name can be called with `(...)`",
            "call this closure with `.apply(...)`",
            callee.span,
        )
        .with_fix(
            "Call the closure with `.apply`",
            vec![add_apply(callee.span)],
        ),
    );
    resolve_closure_call(closure, args, APPLY, call_span, resolver, diagnostics)
}

/// The closure type of the field `name` on a receiver of type
/// `receiver_type`. `None` when the struct has no such field or the
/// field holds another type.
pub(super) fn closure_field(
    struct_id: GlobalRegistryId,
    name: &str,
    receiver_type: &ResolvedType,
    registry: &GlobalRegistry,
) -> Option<ClosureType> {
    let GlobalKind::Struct(Some(definition)) = &registry.get(struct_id)?.kind else {
        return None;
    };
    let (_, field) = definition.lookup_field(name)?;
    let ResolvedType::Named { type_args, .. } = receiver_type else {
        return None;
    };
    let subst = Substitution::from_args(struct_id, type_args);
    ClosureType::of(&substitute(&field.ty, &subst, registry), registry)
}

/// The error for `receiver.field(args)` when `field` holds a closure
/// and the type has no method of that name.
pub(super) fn closure_field_call_diagnostic(
    receiver: &Expr,
    field: &Name,
    owner: &RegistryEntry,
    arity: usize,
) -> Diagnostic {
    let call = member_call_shape(receiver, &format!("{field}.{APPLY}"), arity);
    Diagnostic::error_with_hint(
        format!(
            "`{field}` is a field of `{}`, not a method",
            owner.identifier
        ),
        format!("call the closure in it with `{call}`"),
        field.span,
    )
    .with_fix(
        "Call the closure with `.apply`",
        vec![add_apply(field.span)],
    )
}

/// The error for `name(args)` when a local closure and `function`
/// both take the call.
pub(super) fn ambiguous_call_diagnostic(
    name: &str,
    args: &[Arg],
    function: &RegistryEntry,
    package: &str,
    span: Span,
) -> Diagnostic {
    let local_call = call_shape(&format!("{name}.{APPLY}"), args.len());
    let function_call = explicit_function_call(name, args, function, package);
    Diagnostic::error_with_hint(
        format!(
            "`{}` can mean the local closure or the function `{}`",
            call_shape(name, args.len()),
            function.identifier,
        ),
        format!("call the local with `{local_call}`, or the function with `{function_call}`"),
        span,
    )
    .with_related("the function is declared here", function.name_span)
}

/// A call of `function` that no local can take. A method goes
/// through its receiver, which is the first argument of the bare
/// call. Any other function goes through its full name.
fn explicit_function_call(
    name: &str,
    args: &[Arg],
    function: &RegistryEntry,
    package: &str,
) -> String {
    if function.expect_function_signature().dispatch == Dispatch::Instance
        && let Some((receiver, rest)) = args.split_first()
    {
        return member_call_shape(&receiver.value, name, rest.len());
    }
    let identifier = &function.identifier;
    let is_own_member = identifier.is_in_package(package) && identifier.path().len() > 1;
    let full_name = if is_own_member {
        identifier.path().join(".")
    } else {
        identifier.qualified_name()
    };
    call_shape(&full_name, args.len())
}

/// `receiver.member(_, _)` for a diagnostic. A receiver that is not a
/// path leaves its text out, as in `.member(_, _)`.
pub(in crate::pipeline::resolve) fn member_call_shape(
    receiver: &Expr,
    member: &str,
    arity: usize,
) -> String {
    let receiver = value_path(receiver).unwrap_or_default();
    call_shape(&format!("{receiver}.{member}"), arity)
}

/// The source text of a name, `self`, or a chain of fields on one.
pub(super) fn value_path(expr: &Expr) -> Option<String> {
    match &expr.kind {
        ExprKind::FieldAccess { receiver, field } => {
            Some(format!("{}.{field}", value_path(receiver)?))
        }
        ExprKind::Ident { name, .. } => Some(name.clone()),
        ExprKind::Self_ { .. } => Some("self".to_string()),
        _ => None,
    }
}

/// The edit that adds `.apply` after `span`.
fn add_apply(span: Span) -> Edit {
    Edit::replace(Span::new(span.end, span.end, span.file), ".apply")
}
