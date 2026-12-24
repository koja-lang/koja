//! The `! E` error channel: `try` / `fail` / `rescue` desugaring
//! plus `Result.Ok` auto-wrapping for `!`-spelled functions.
//!
//! `-> T ! E` already lifted to `Result<T, E>`, so everything here
//! is resolve-time lowering onto existing shapes: `try expr` and
//! `expr rescue e -> handler` become `match` expressions over the
//! resolved subject, and `fail expr` becomes
//! `return Result.Err(expr)` with the payload widened into the
//! declared error type. Every synthesized node resolves exactly
//! once. In particular a desugared `return` is never re-walked,
//! since re-checking it against the Ok-wrapped expected type would
//! misfire.
//!
//! A closure that states no return type has no `Result` to read. Its
//! channel comes from its destination or from its body, and
//! [`ChannelKind`] names the source.

use koja_ast::ast::{
    Diagnostic, EnumConstructionData, Expr, ExprKind, Literal, MatchArm, Name, Pattern, Statement,
};
use koja_ast::identifier::{GlobalRegistryId, Identifier, Resolution, ResolvedType};
use koja_ast::labels::function_type_label;
use koja_ast::span::Span;
use koja_ast::visit_mut::{VisitorMut, walk_body_mut, walk_expr_mut, walk_statement_mut};

use super::builders::{binding_pattern, ident};
use super::coercion::check_compatible_stamping;
use super::ctx::Resolver;
use super::expr::{resolve_expr, resolve_expr_with_expected};
use super::match_expr::resolve_match_arms;
use super::return_type::body_can_fall_off;
use super::types::{canonical_union, is_primitive, peel_alias, types_equivalent};
use crate::registry::{DisplayStyle, FunctionSignature, GlobalRegistry, display_type};

/// Binder names for the synthesized `match` arms. Leading
/// underscores keep them out of the way of user locals. Pattern
/// bindings shadow, so a collision is harmless anyway.
const RESCUE_OK_BINDER: &str = "__rescue_ok";
const TRY_ERR_BINDER: &str = "__try_err";
const TRY_OK_BINDER: &str = "__try_ok";

/// The source of the types in an [`ErrorChannel`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ChannelKind {
    /// The return type of a function, or of a closure that states
    /// one.
    Declared,
    /// The place that a closure with no return type goes. The body
    /// reads like the body of a `!` function.
    Destination,
    /// The body of a closure with no return type and no destination.
    /// The first `try` or `fail` gives `error`. The other types stay
    /// unresolved until [`close_open_channel`] builds the `Result`.
    Open,
    /// A closure that goes where a type with no `!` is expected. The
    /// closure reports that once, so `try` and `fail` stay quiet.
    Refused,
}

/// The enclosing function-shape's error channel, present when the
/// declared return type is `Result<T, E>` under either spelling, and
/// in a closure with no return type that uses `try` or `fail`.
/// `ok_wraps` is true where success values wrap in `Result.Ok`
/// automatically.
#[derive(Clone)]
pub(super) struct ErrorChannel {
    /// The error type `E`.
    pub error: ResolvedType,
    pub kind: ChannelKind,
    /// The success type `T`.
    pub ok: ResolvedType,
    /// True when the function was declared with `! E`, and in a
    /// closure that takes its channel from its destination. `return`
    /// values and the trailing expression check as `T` and wrap.
    pub ok_wraps: bool,
    /// The full `Result<T, E>` as declared, preserved verbatim for
    /// stamping synthesized constructions.
    pub result: ResolvedType,
    /// Each `try` or `fail` of an open channel whose error type does
    /// not fit `error`. The close of the channel reports them.
    pub unfit: Vec<UnfitError>,
}

/// A `try` or a `fail` whose error type `ty` does not fit the first
/// error type of an open channel.
#[derive(Clone)]
pub(super) struct UnfitError {
    message: String,
    span: Span,
    ty: ResolvedType,
}

impl ErrorChannel {
    /// The channel of a closure with no destination, before its body
    /// gives the types.
    pub(super) fn open() -> Self {
        Self::without_types(ChannelKind::Open)
    }

    /// The channel of a closure whose destination has no `!`.
    pub(super) fn refused() -> Self {
        Self::without_types(ChannelKind::Refused)
    }

    fn without_types(kind: ChannelKind) -> Self {
        Self {
            error: ResolvedType::Unresolved,
            kind,
            ok: ResolvedType::Unresolved,
            ok_wraps: false,
            result: ResolvedType::Unresolved,
            unfit: Vec::new(),
        }
    }
}

/// Project a lifted signature onto its error channel. `None` when
/// the declared return type is not a `Result`.
pub(super) fn channel_for_signature(
    signature: &FunctionSignature,
    registry: &GlobalRegistry,
) -> Option<ErrorChannel> {
    channel_for_return(
        &signature.return_type,
        signature.declared_fallible,
        ChannelKind::Declared,
        registry,
    )
}

/// Error channel for a closure that states its return type. A stated
/// type has no `!` spelling, so `try` and `fail` resolve against a
/// `Result` return type but success values never auto-wrap.
pub(super) fn channel_for_closure(
    return_type: &ResolvedType,
    registry: &GlobalRegistry,
) -> Option<ErrorChannel> {
    channel_for_return(return_type, false, ChannelKind::Declared, registry)
}

/// Error channel for a closure that states no return type and goes
/// where `return_type` is expected. `None` when that type is not a
/// `Result`.
pub(super) fn channel_for_destination(
    return_type: &ResolvedType,
    registry: &GlobalRegistry,
) -> Option<ErrorChannel> {
    channel_for_return(return_type, true, ChannelKind::Destination, registry)
}

fn channel_for_return(
    return_type: &ResolvedType,
    ok_wraps: bool,
    kind: ChannelKind,
    registry: &GlobalRegistry,
) -> Option<ErrorChannel> {
    let (ok, error) = result_type_args(return_type, registry)?;
    Some(ErrorChannel {
        error,
        kind,
        ok,
        ok_wraps,
        result: return_type.clone(),
        unfit: Vec::new(),
    })
}

/// Resolve `try expr`, rewriting the node in place to
///
/// ```text
/// match expr
///   Ok(__try_ok) -> __try_ok
///   Err(__try_err) -> fail __try_err
/// end
/// ```
///
/// The synthesized `fail` arm reuses the statement-position `fail`
/// desugar, so error widening and its diagnostics live in one
/// place. The whole expression types as the subject's Ok type.
pub(super) fn resolve_try(
    expr: &mut Expr,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let subject = take_resolved_try_subject(expr, resolver, diagnostics);
    desugar_try(expr, subject, resolver, diagnostics)
}

/// Resolve `try X` at a return site of a `!`-spelled function. When
/// `X` already produces the function's declared `Result<T, E>`, the
/// unwrap-then-rewrap is the identity, so the node becomes `X` itself
/// and the caller must not Ok-wrap it. Returns `true` in that case.
/// Otherwise the ordinary [`resolve_try`] desugar applies and the
/// caller checks and wraps the site as usual.
///
/// Forwarding matters because a forwarded `try self.f(...)` lowers to
/// a plain call-then-return, which the IR tail-call pass loopifies.
/// Wrapped in the `match` desugar it is not a tail call, and every
/// accumulator recursion in a `! E` function grows the stack per step.
pub(super) fn resolve_return_try(
    expr: &mut Expr,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    let subject = take_resolved_try_subject(expr, resolver, diagnostics);
    let forwards = resolver.error_channel.as_ref().is_some_and(|channel| {
        channel.ok_wraps
            && types_equivalent(&subject.resolution, &channel.result, resolver.registry)
    });
    if forwards {
        *expr = *subject;
        return true;
    }
    expr.resolution = desugar_try(expr, subject, resolver, diagnostics);
    false
}

/// Pull the subject out of a `Try` node and resolve it, leaving a
/// placeholder kind behind for the desugar to overwrite.
fn take_resolved_try_subject(
    expr: &mut Expr,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Box<Expr> {
    let taken = std::mem::replace(
        &mut expr.kind,
        ExprKind::Literal {
            value: Literal::Unit,
        },
    );
    let ExprKind::Try { expr: mut subject } = taken else {
        unreachable!("try resolution dispatched on a non-Try expression");
    };
    resolve_expr(&mut subject, resolver, diagnostics);
    subject
}

/// Rewrite `expr` (a `Try` node whose subject is already resolved)
/// into the unwrap `match`, diagnosing a missing channel or a
/// non-`Result` subject.
fn desugar_try(
    expr: &mut Expr,
    subject: Box<Expr>,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let span = expr.span;
    let subject_result = result_type_args(&subject.resolution, resolver.registry);
    if subject.resolution.is_resolved() {
        if resolver.error_channel.is_none() {
            diagnostics.push(Diagnostic::error_with_hint(
                "`try` needs an error channel on the enclosing function",
                "declare the return type as `-> T ! E` so the propagated error \
                 has somewhere to go",
                span,
            ));
        } else if subject_result.is_none() {
            diagnostics.push(non_result_subject_diagnostic(
                "try",
                &subject,
                resolver.registry,
            ));
        }
    }
    if resolver.error_channel.is_none() || subject_result.is_none() {
        expr.kind = ExprKind::Try { expr: subject };
        return ResolvedType::Failed;
    }
    let binder_span = span.as_synthetic();
    let fail_tail = Expr::new(
        ExprKind::Fail {
            value: Box::new(ident(TRY_ERR_BINDER, span)),
        },
        span,
    );
    let mut arms = vec![
        unwrap_arm(TRY_OK_BINDER, span),
        variant_arm(
            "Err",
            binding_pattern(TRY_ERR_BINDER, binder_span),
            fail_tail,
            span,
        ),
    ];
    let ty = resolve_match_arms(
        "try",
        &subject,
        &mut arms,
        None,
        span,
        resolver,
        diagnostics,
    );
    expr.kind = ExprKind::Match { subject, arms };
    ty
}

/// Resolve `subject rescue binder -> handler`, rewriting the node
/// in place to
///
/// ```text
/// match subject
///   Ok(__rescue_ok) -> __rescue_ok
///   Err(binder) -> handler
/// end
/// ```
///
/// The handler resolves with the subject's Ok type expected, so it
/// must produce that type or diverge (`fail`, `return`, a panic).
pub(super) fn resolve_rescue(
    expr: &mut Expr,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let span = expr.span;
    let taken = std::mem::replace(
        &mut expr.kind,
        ExprKind::Literal {
            value: Literal::Unit,
        },
    );
    let ExprKind::Rescue {
        mut subject,
        binder,
        binder_span,
        handler,
    } = taken
    else {
        unreachable!("resolve_rescue dispatched on a non-Rescue expression");
    };
    resolve_expr(&mut subject, resolver, diagnostics);
    let Some((ok_ty, _)) = result_type_args(&subject.resolution, resolver.registry) else {
        if subject.resolution.is_resolved() {
            diagnostics.push(non_result_subject_diagnostic(
                "rescue",
                &subject,
                resolver.registry,
            ));
        }
        expr.kind = ExprKind::Rescue {
            subject,
            binder,
            binder_span,
            handler,
        };
        return ResolvedType::Failed;
    };
    let error_pattern = match &binder {
        Some(name) => binding_pattern(name, binder_span),
        None => Pattern::Wildcard { span: binder_span },
    };
    let mut arms = vec![
        unwrap_arm(RESCUE_OK_BINDER, span),
        variant_arm("Err", error_pattern, *handler, span),
    ];
    let ty = resolve_match_arms(
        "rescue",
        &subject,
        &mut arms,
        Some(&ok_ty),
        span,
        resolver,
        diagnostics,
    );
    expr.kind = ExprKind::Match { subject, arms };
    ty
}

/// True when `stmt` is a statement-position `fail`, the shape
/// [`resolve_fail_statement`] rewrites. Expression-position `fail`
/// falls through to the dispatch rejection in [`super::expr`].
pub(super) fn is_fail_statement(stmt: &Statement) -> bool {
    matches!(
        stmt,
        Statement::Expr(Expr {
            kind: ExprKind::Fail { .. },
            ..
        })
    )
}

/// Resolve a statement-position `fail expr`, rewriting the whole
/// statement to `return Result.Err(expr)` with the payload widened
/// into the enclosing error type. The synthesized `return` is
/// fully resolved here and never re-walked, so it bypasses the
/// Ok-wrapping `return` path by construction.
pub(super) fn resolve_fail_statement(
    stmt: &mut Statement,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Statement::Expr(expr) = stmt else {
        unreachable!("resolve_fail_statement dispatched on a non-fail statement");
    };
    let span = expr.span;
    let ExprKind::Fail { value } = &mut expr.kind else {
        unreachable!("resolve_fail_statement dispatched on a non-fail statement");
    };
    let Some(channel) = resolver.error_channel.clone() else {
        resolve_expr(value, resolver, diagnostics);
        diagnostics.push(Diagnostic::error_with_hint(
            "`fail` needs an error channel on the enclosing function",
            "declare the return type as `-> T ! E` so the error has somewhere to go",
            span,
        ));
        return;
    };
    if matches!(channel.kind, ChannelKind::Open | ChannelKind::Refused) {
        resolve_fail_without_result(value, &channel, resolver, diagnostics);
        // The channel has no `Result` to build yet. Until it closes,
        // the `fail` is the value of a `return`, so every check on
        // the body reads it as an exit.
        expr.resolution = resolver.registry.primitive("Never");
        let pending = std::mem::replace(expr, unit_literal(span));
        *stmt = Statement::Return {
            value: Some(pending),
            span,
        };
        return;
    }
    resolve_expr_with_expected(value, Some(&channel.error), resolver, diagnostics);
    let actual = value.resolution.clone();
    if actual.is_resolved()
        && !is_primitive(&actual, resolver.registry, "Never")
        && check_compatible_stamping(value, &actual, &channel.error, resolver.registry).is_some()
    {
        diagnostics.push(error_mismatch_diagnostic(
            value,
            &actual,
            &channel,
            resolver.registry,
        ));
    }
    let payload = std::mem::replace(
        value.as_mut(),
        Expr::new(
            ExprKind::Literal {
                value: Literal::Unit,
            },
            span,
        ),
    );
    *stmt = Statement::Return {
        value: Some(result_construction("Err", payload, &channel.result, span)),
        span,
    };
}

/// Resolve the payload of a `fail` in a closure channel that has no
/// `Result` type. In an open channel the first payload gives the
/// error type, and each later one must fit it. One that does not fit
/// goes on the channel, and the close of the channel reports it. A
/// refused channel checks nothing.
fn resolve_fail_without_result(
    value: &mut Expr,
    channel: &ErrorChannel,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let known = channel.error.is_resolved();
    let expected = known.then_some(&channel.error);
    resolve_expr_with_expected(value, expected, resolver, diagnostics);
    let actual = value.resolution.clone();
    if channel.kind == ChannelKind::Refused
        || !actual.is_resolved()
        || is_primitive(&actual, resolver.registry, "Never")
    {
        return;
    }
    if !known {
        if let Some(open) = resolver.error_channel.as_mut() {
            open.error = actual;
        }
        return;
    }
    if check_compatible_stamping(value, &actual, &channel.error, resolver.registry).is_some() {
        let message = error_mismatch_message(value, &actual, channel, resolver.registry);
        if let Some(open) = resolver.error_channel.as_mut() {
            open.unfit.push(UnfitError {
                message,
                span: value.span,
                ty: actual,
            });
        }
    }
}

/// The error for a `fail` payload of the type `actual` that does not
/// fit the error type that a function or a destination gives
/// `channel`. `value` is the payload.
fn error_mismatch_diagnostic(
    value: &Expr,
    actual: &ResolvedType,
    channel: &ErrorChannel,
    registry: &GlobalRegistry,
) -> Diagnostic {
    let hint = match channel.kind {
        ChannelKind::Declared => {
            "widen the declared error union to include this type, or rescue it \
             into a declared one"
        }
        _ => {
            "a closure takes its error type from the place it goes. Widen the error \
             type there to include this type, or rescue it into that type"
        }
    };
    let message = error_mismatch_message(value, actual, channel, registry);
    Diagnostic::error_with_hint(message, hint, value.span)
}

/// The message for a `fail` payload of the type `actual` that does
/// not fit the error type of `channel`. A `try` sends its error
/// through a `fail` that the compiler writes, and the closure
/// messages name the `try`.
fn error_mismatch_message(
    value: &Expr,
    actual: &ResolvedType,
    channel: &ErrorChannel,
    registry: &GlobalRegistry,
) -> String {
    let sent = display_type(actual, registry, DisplayStyle::Source);
    let declared = display_type(&channel.error, registry, DisplayStyle::Source);
    if channel.kind == ChannelKind::Declared {
        return format!(
            "`fail` sends `{sent}`, but the enclosing function declares error type `{declared}`"
        );
    }
    let from_try = matches!(&value.kind, ExprKind::Ident { name, .. } if name == TRY_ERR_BINDER);
    let action = if from_try {
        "`try` propagates"
    } else {
        "`fail` sends"
    };
    format!("{action} `{sent}`, but the closure fails with `{declared}`")
}

/// The one error for the `try` and `fail` sites of the open `channel`
/// whose error types do not fit the first one. It goes at the first
/// such site, and its hint shows the function type that names every
/// error type. `params` are the parameter types of the closure, and
/// `result` is the type that [`close_open_channel`] gave it.
pub(super) fn unfit_errors_diagnostic(
    channel: &ErrorChannel,
    params: &[ResolvedType],
    result: &ResolvedType,
    registry: &GlobalRegistry,
) -> Option<Diagnostic> {
    let first = channel.unfit.first()?;
    let show = |ty: &ResolvedType| display_type(ty, registry, DisplayStyle::Source);
    let params: Vec<String> = params.iter().map(show).collect();
    let mut errors = vec![channel.error.clone()];
    errors.extend(channel.unfit.iter().map(|unfit| unfit.ty.clone()));
    let errors = show(&canonical_union(errors, registry));
    // A body that ends in a `Result`, or that gives no value, leaves
    // the success type to the author.
    let ok = result_type_args(result, registry)
        .map(|(ok, _)| ok)
        .filter(|ok| !is_primitive(ok, registry, "Never"));
    let (ok, note) = match &ok {
        Some(ty) if is_primitive(ty, registry, "Unit") => (None, ""),
        Some(ty) => (Some(show(ty)), ""),
        None => (Some("T".to_string()), ", where `T` is the success type"),
    };
    let annotation = function_type_label(&params, ok.as_deref(), Some(&errors));
    Some(Diagnostic::error_with_hint(
        first.message.clone(),
        format!(
            "a closure takes its error type from its first `try` or `fail`. To fail with \
             more than one type, annotate the binding, as in `name: {annotation} = fn ...`{note}"
        ),
        first.span,
    ))
}

pub(super) fn unit_literal(span: Span) -> Expr {
    Expr::new(
        ExprKind::Literal {
            value: Literal::Unit,
        },
        span,
    )
}

/// Detect a hand-written `Result.Ok(...)` / `Result.Err(...)` in a
/// return position of a `!`-spelled function whose success type is
/// not itself a `Result`. Resolving such a value against the
/// unwrapped success type dead-ends in `E`-inference noise, so the
/// caller retargets resolution at the full `Result` type and lets
/// the mismatch check surface the auto-wrap rule instead.
pub(super) fn hand_wrapped_result(
    expr: &Expr,
    channel: &ErrorChannel,
    registry: &GlobalRegistry,
) -> bool {
    if !channel.ok_wraps || result_type_args(&channel.ok, registry).is_some() {
        return false;
    }
    matches!(
        &expr.kind,
        ExprKind::EnumConstruction { type_path, .. }
            if type_path.len() == 1 && type_path[0] == "Result"
    )
}

/// The expected type for a return-position expression in a
/// `!`-spelled function is the unwrapped success type, except a
/// [`hand_wrapped_result`] retargets at the full `Result` so its
/// teacher diagnostic can fire.
pub(super) fn return_site_expected(
    expr: &Expr,
    default: Option<&ResolvedType>,
    resolver: &Resolver<'_>,
) -> Option<ResolvedType> {
    if let Some(channel) = &resolver.error_channel
        && hand_wrapped_result(expr, channel, resolver.registry)
    {
        return Some(channel.result.clone());
    }
    default.cloned()
}

/// After a `return` site in a `!`-spelled function checks its value
/// against the unwrapped success type, wrap it in `Result.Ok`. A
/// bare `return` becomes `return Result.Ok(())`.
pub(super) fn ok_wrap_return(value: &mut Option<Expr>, span: Span, resolver: &Resolver<'_>) {
    let Some(channel) = &resolver.error_channel else {
        return;
    };
    if !channel.ok_wraps {
        return;
    }
    match value {
        // A value already typed as the full `Result` is the
        // [`hand_wrapped_result`] error path. Its diagnostic is in
        // flight, so do not stack a second wrapper on top.
        Some(inner) if types_equivalent(&inner.resolution, &channel.result, resolver.registry) => {}
        Some(inner) => ok_wrap_expr(inner, &channel.result),
        None => {
            *value = Some(ok_unit_construction(
                &channel.result,
                span,
                resolver.registry,
            ));
        }
    }
}

/// Replace `*expr` in place with `Result.Ok(<original>)`, stamped
/// with the full declared `Result` type. Mirrors the in-place
/// rewrite shape of [`super::strings::resolve_string`]'s
/// `.format()` wrapping.
pub(super) fn ok_wrap_expr(expr: &mut Expr, result: &ResolvedType) {
    let span = expr.span;
    let original = std::mem::replace(
        expr,
        Expr::new(
            ExprKind::Literal {
                value: Literal::Unit,
            },
            span,
        ),
    );
    *expr = result_construction("Ok", original, result, span);
}

/// A fully stamped `Result.Ok(())` for the fall-off-the-end return
/// value of a `-> () ! E` function.
pub(super) fn ok_unit_construction(
    result: &ResolvedType,
    span: Span,
    registry: &GlobalRegistry,
) -> Expr {
    let mut unit = Expr::new(
        ExprKind::Literal {
            value: Literal::Unit,
        },
        span,
    );
    unit.resolution = registry.primitive("Unit");
    result_construction("Ok", unit, result, span)
}

/// The hint for a `Result` where a closure with an error channel
/// gives its success value.
pub(super) const CLOSURE_WRAP_HINT: &str = "a closure that uses `try` or `fail` wraps its success \
     value in `Result.Ok`, so end in the plain value, or add `try` to forward a `Result`";

/// Close the open channel of a closure after its body resolves. `ok`
/// is the success type that the body gives, and `error` is the type
/// that its first `try` or `fail` gave. `quiet` is true when the body
/// reported no error.
///
/// Builds `Result<ok, error>`, turns each `fail` of the body into
/// `return Result.Err(...)`, and wraps each `return` value and the
/// last expression in `Result.Ok`. Returns the `Result`, or
/// [`ResolvedType::Failed`] when the body does not give both types.
pub(super) fn close_open_channel(
    body: &mut Vec<Statement>,
    ok: Option<ResolvedType>,
    error: ResolvedType,
    quiet: bool,
    span: Span,
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let ok = match ok {
        Some(ty) if ty.is_resolved() => ty,
        Some(_) => return ResolvedType::Failed,
        None if body_can_fall_off(body, registry) => registry.primitive("Unit"),
        None => registry.primitive("Never"),
    };
    let error = match error {
        ty if ty.is_resolved() => ty,
        // Each `fail` of the body sends a value that never returns.
        _ if quiet => registry.primitive("Never"),
        _ => return ResolvedType::Failed,
    };
    if result_type_args(&ok, registry).is_some() {
        let span = match body.last() {
            Some(Statement::Expr(tail)) => tail.span,
            _ => span,
        };
        let found = format!("`{}`", display_type(&ok, registry, DisplayStyle::Source));
        diagnostics.push(plain_value_diagnostic(&found, span));
        return ResolvedType::Failed;
    }
    let result = result_type(ok, error, registry);
    let mut exits = OpenChannelExits {
        registry,
        result: &result,
    };
    walk_body_mut(&mut exits, body);
    match body.last_mut() {
        Some(Statement::Return { .. }) => {}
        Some(Statement::Expr(tail)) => {
            if !is_primitive(&tail.resolution, registry, "Never") {
                ok_wrap_expr(tail, &result);
            }
        }
        _ => body.push(Statement::Expr(ok_unit_construction(
            &result, span, registry,
        ))),
    }
    result
}

/// Rewrites each `return` of a closure body for
/// [`close_open_channel`]. A nested closure has its own exits.
struct OpenChannelExits<'a> {
    registry: &'a GlobalRegistry,
    result: &'a ResolvedType,
}

impl VisitorMut for OpenChannelExits<'_> {
    fn visit_statement_mut(&mut self, statement: &mut Statement) {
        walk_statement_mut(self, statement);
        let Statement::Return { value, span } = statement else {
            return;
        };
        match value {
            Some(pending) if matches!(pending.kind, ExprKind::Fail { .. }) => {
                let taken = std::mem::replace(pending, unit_literal(*span));
                let ExprKind::Fail { value: payload } = taken.kind else {
                    unreachable!("the arm matched a pending `fail`");
                };
                *pending = result_construction("Err", *payload, self.result, *span);
            }
            Some(returned) => ok_wrap_expr(returned, self.result),
            None => *value = Some(ok_unit_construction(self.result, *span, self.registry)),
        }
    }

    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if matches!(
            expr.kind,
            ExprKind::Closure { .. } | ExprKind::ShortClosure { .. }
        ) {
            return;
        }
        walk_expr_mut(self, expr);
    }
}

/// Resolve a hand-written `Result.Ok(value)` at a return site of an
/// open channel, and report it. An open channel has no `Result` type
/// for the construction to read, so the construction cannot resolve
/// on its own. Returns `false`, with `expr` as it was, in every other
/// case.
pub(super) fn resolve_open_ok(
    expr: &mut Expr,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    let open = resolver
        .error_channel
        .as_ref()
        .is_some_and(|channel| channel.kind == ChannelKind::Open);
    if !open || !is_hand_written_ok(expr) {
        return false;
    }
    let ExprKind::EnumConstruction {
        data: EnumConstructionData::Tuple(payload),
        ..
    } = &mut expr.kind
    else {
        return false;
    };
    let [value] = payload.as_mut_slice() else {
        return false;
    };
    resolve_expr(value, resolver, diagnostics);
    let ok = value.resolution.clone();
    let error = resolver
        .error_channel
        .as_ref()
        .map_or(ResolvedType::Unresolved, |channel| channel.error.clone());
    if ok.is_resolved() {
        let found = if error.is_resolved() {
            let result = result_type(ok, error, resolver.registry);
            format!(
                "`{}`",
                display_type(&result, resolver.registry, DisplayStyle::Source)
            )
        } else {
            "a `Result`".to_string()
        };
        diagnostics.push(plain_value_diagnostic(&found, expr.span));
    }
    expr.resolution = ResolvedType::Failed;
    true
}

/// True when `expr` is `Result.Ok(...)` as written.
pub(super) fn is_hand_written_ok(expr: &Expr) -> bool {
    matches!(
        &expr.kind,
        ExprKind::EnumConstruction { type_path, variant, .. }
            if type_path.len() == 1 && type_path[0] == "Result" && *variant == "Ok"
    )
}

/// The error for a `Result` where a closure with an open channel
/// gives its success value. `found` is the text for that `Result`.
fn plain_value_diagnostic(found: &str, span: Span) -> Diagnostic {
    Diagnostic::error_with_hint(
        format!("a closure that uses `try` or `fail` ends in the plain value, found {found}"),
        CLOSURE_WRAP_HINT,
        span,
    )
}

/// The type `Result<ok, error>`.
fn result_type(ok: ResolvedType, error: ResolvedType, registry: &GlobalRegistry) -> ResolvedType {
    let (result_id, _) = registry
        .lookup(&Identifier::single("Global", "Result"))
        .expect("`Global.Result` is in the registry");
    ResolvedType::Named {
        resolution: Resolution::Global(result_id),
        type_args: vec![ok, error],
    }
}

/// Build a `Result.<variant>(payload)` construction stamped with
/// the declared `Result` type. IR lowering reads the variant name
/// and the stamped resolution, so no further resolve pass is
/// needed (or safe) on the synthesized node.
fn result_construction(variant: &str, payload: Expr, result: &ResolvedType, span: Span) -> Expr {
    let name_span = span.as_synthetic();
    let mut construction = Expr::new(
        ExprKind::EnumConstruction {
            type_path: vec![Name::new("Result", name_span)],
            variant: Name::new(variant, name_span),
            data: EnumConstructionData::Tuple(vec![payload]),
        },
        span,
    );
    construction.resolution = result.clone();
    construction
}

/// Split `ty` into `(ok, error)` when it peels to
/// `Global.Result<T, E>`.
fn result_type_args(
    ty: &ResolvedType,
    registry: &GlobalRegistry,
) -> Option<(ResolvedType, ResolvedType)> {
    let ResolvedType::Named {
        resolution: Resolution::Global(id),
        type_args,
    } = peel_alias(ty, registry)
    else {
        return None;
    };
    if !is_global_named(id, "Result", registry) || type_args.len() != 2 {
        return None;
    }
    let mut args = type_args.into_iter();
    Some((args.next().unwrap(), args.next().unwrap()))
}

fn is_global_named(id: GlobalRegistryId, name: &str, registry: &GlobalRegistry) -> bool {
    let target = Identifier::single("Global", name);
    registry
        .lookup(&target)
        .is_some_and(|(target_id, _)| target_id == id)
}

/// The non-`Result` subject rejection for `try` / `rescue`, with an
/// `Option`-specific hint pointing at `or_err`.
fn non_result_subject_diagnostic(
    keyword: &str,
    subject: &Expr,
    registry: &GlobalRegistry,
) -> Diagnostic {
    let message = format!(
        "`{keyword}` needs a `Result` subject, got `{}`",
        display_type(&subject.resolution, registry, DisplayStyle::Source),
    );
    let hint = if is_global_generic(&subject.resolution, "Option", registry) {
        "name the error first with `.or_err(error)`, which turns an `Option` into a `Result`"
    } else {
        "only a fallible expression (one producing a `Result`) can go here"
    };
    Diagnostic::error_with_hint(message, hint, subject.span)
}

fn is_global_generic(ty: &ResolvedType, name: &str, registry: &GlobalRegistry) -> bool {
    let ResolvedType::Named {
        resolution: Resolution::Global(id),
        ..
    } = peel_alias(ty, registry)
    else {
        return false;
    };
    is_global_named(id, name, registry)
}

/// The shared `Ok(binder) -> binder` unwrap arm of both desugars.
/// The binder is hidden, so its pattern and read are synthetic.
fn unwrap_arm(binder: &str, span: Span) -> MatchArm {
    let binder_span = span.as_synthetic();
    variant_arm(
        "Ok",
        binding_pattern(binder, binder_span),
        ident(binder, span),
        span,
    )
}

/// A `<variant>(element) -> tail` match arm. The constructor
/// shorthand pattern resolves the variant against the subject's
/// enum, exactly as a user-written `Ok(x)` arm would. The variant
/// name is compiler-synthesized, so its span is synthetic.
fn variant_arm(variant: &str, element: Pattern, tail: Expr, span: Span) -> MatchArm {
    MatchArm {
        pattern: Pattern::Constructor {
            name: Name::new(variant, span.as_synthetic()),
            elements: vec![element],
            span,
        },
        guard: None,
        body: vec![Statement::Expr(tail)],
        span,
    }
}
