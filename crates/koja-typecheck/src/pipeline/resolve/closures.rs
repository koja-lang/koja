//! Closure expression resolution.
//!
//! Resolves both block (`fn x -> body end`) and short (`x -> body`)
//! closure forms. Each closure body opens a snapshotted scope inside
//! the enclosing function's [`LocalScope`]: closure params are
//! [`LocalScope::declare`]d (shadowing outer names while the body
//! resolves) and the snapshot reverts the name table on exit. The
//! shared [`LocalId`] counter keeps every binding's id unique across
//! the function so IR-level capture analysis can derive captures
//! purely from `LocalRead` ids minted before vs after the closure
//! entered scope.
//!
//! Captured idents inside the body resolve to [`Resolution::Local`]
//! pointing at the outer scope's [`LocalId`] (no special "capture"
//! marker), and the type table makes that id's
//! [`ResolvedType`] visible everywhere the body is later walked.
//!
//! Param types come from the explicit annotation when present,
//! otherwise from an `expected: fn (T0, T1) -> R` shape supplied by
//! the surrounding context (the call/method-call resolvers thread
//! this from the corresponding parameter's signature). Missing both
//! sources is an error. The closure resolves with [`Failed`]
//! params and the body still walks for diagnostic completeness.
//!
//! A closure that states no return type takes it from its body, and
//! the value of the body widens into the return type of the
//! destination. A destination that returns unit discards the value. A
//! body that uses `try`, `fail`, or `assert` also gets
//! an error channel, and [`ChannelRule`] says where the channel comes
//! from.
//!
//! [`LocalScope`]: crate::pipeline::local_scope::LocalScope
//! [`LocalScope::declare`]: crate::pipeline::local_scope::LocalScope::declare
//! [`LocalId`]: koja_ast::identifier::LocalId
//! [`ResolvedType`]: koja_ast::identifier::ResolvedType
//! [`Resolution::Local`]: koja_ast::identifier::Resolution::Local
//! [`Failed`]: koja_ast::identifier::ResolvedType::Failed

use koja_ast::ast::{ClosureParam, Diagnostic, Expr, ExprKind, Statement, TypeExpr};
use koja_ast::identifier::{AnonymousKind, ResolvedType};
use koja_ast::span::Span;
use koja_ast::visit::{Visitor, walk_body, walk_expr};

use super::coercion::check_compatible_stamping;
use super::ctx::Resolver;
use super::error_channel::{
    ErrorChannel, channel_for_closure, channel_for_destination, close_open_channel,
    is_hand_written_ok, resolve_open_ok, resolve_return_try, return_site_expected,
    unfit_errors_diagnostic, unit_literal,
};
use super::expr::resolve_expr_with_expected;
use super::return_type::{check_inferred_returns, check_return_expr, check_return_type};
use super::types::{is_primitive, peel_alias};
use super::walker::{resolve_body_with_expected, resolve_returning_body};
use crate::pipeline::lift_signatures::{TypeParamScope, resolve_type_expr};
use crate::registry::{DisplayStyle, GlobalRegistry, display_type};

/// Resolve a block closure (`fn (x: Int) -> Int ... end` or
/// `fn x -> body end`). Stamps `local_id` on each named param,
/// resolves the body under a snapshot, and returns the
/// [`AnonymousKind::Function`] type.
pub(super) fn resolve_closure(
    params: &mut [ClosureParam],
    return_type: &mut Option<TypeExpr>,
    body: &mut Vec<Statement>,
    expected: Option<&ResolvedType>,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let expected_params = expected_function_params(expected);
    let expected_return = expected_function_return(expected);
    let annotated_return = resolve_return_annotation(return_type, resolver, diagnostics);
    let resolved_params = bind_closure_params(params, expected_params, span, resolver, diagnostics);
    let snapshot = resolver.scope.snapshot();
    declare_closure_params(params, &resolved_params, resolver);

    let ret = match annotated_return {
        Some(stated) => resolve_stated_body(body, stated, span, resolver, diagnostics),
        None => {
            let rule = channel_rule(
                first_channel_use(body),
                &resolved_params,
                expected_return,
                resolver.registry,
                diagnostics,
            );
            match rule {
                ChannelRule::None => {
                    resolve_plain_body(body, expected_return, resolver, diagnostics)
                }
                ChannelRule::Destination(channel) => {
                    resolve_destination_body(body, channel, span, resolver, diagnostics)
                }
                ChannelRule::Open => {
                    resolve_open_body(body, &resolved_params, span, resolver, diagnostics)
                }
                ChannelRule::Refused(destination) => {
                    let frame = ClosureFrame::refused(resolver, &destination);
                    resolve_body_with_expected(body, Some(&destination), resolver, diagnostics);
                    frame.exit(resolver);
                    destination
                }
            }
        }
    };
    resolver.scope.restore(snapshot);
    ResolvedType::Anonymous(AnonymousKind::Function {
        params: resolved_params,
        ret: Box::new(ret),
    })
}

/// Resolve a short closure (`x -> body` or `(a, b) -> body`).
/// Single-expression body, otherwise mirrors [`resolve_closure`].
pub(super) fn resolve_short_closure(
    params: &mut [ClosureParam],
    body: &mut Expr,
    expected: Option<&ResolvedType>,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let expected_params = expected_function_params(expected);
    let expected_return = expected_function_return(expected);
    let resolved_params = bind_closure_params(params, expected_params, span, resolver, diagnostics);
    let snapshot = resolver.scope.snapshot();
    declare_closure_params(params, &resolved_params, resolver);

    let rule = channel_rule(
        first_channel_use_in(body),
        &resolved_params,
        expected_return,
        resolver.registry,
        diagnostics,
    );
    let ret = match rule {
        ChannelRule::None => {
            let frame = ClosureFrame::enter(resolver, expected_return.cloned(), None);
            resolve_expr_with_expected(body, expected_return, resolver, diagnostics);
            frame.exit(resolver);
            let body_ty = body.resolution.clone();
            widened_return(body, expected_return, resolver.registry).unwrap_or_else(|| {
                closure_return_type(Some(body_ty), expected_return, resolver.registry)
            })
        }
        ChannelRule::Destination(channel) => {
            let result = channel.result.clone();
            let frame = ClosureFrame::enter(resolver, Some(channel.ok.clone()), Some(channel));
            resolve_returning_expr(body, resolver, diagnostics);
            frame.exit(resolver);
            result
        }
        ChannelRule::Open => resolve_open_expr(body, &resolved_params, span, resolver, diagnostics),
        ChannelRule::Refused(destination) => {
            let frame = ClosureFrame::refused(resolver, &destination);
            resolve_expr_with_expected(body, Some(&destination), resolver, diagnostics);
            frame.exit(resolver);
            destination
        }
    };
    resolver.scope.restore(snapshot);
    ResolvedType::Anonymous(AnonymousKind::Function {
        params: resolved_params,
        ret: Box::new(ret),
    })
}

/// Resolve the body of a block closure that states its return type.
/// The stated type makes the same promise as the return type of a
/// named function, so the body gets the same check.
fn resolve_stated_body(
    body: &mut Vec<Statement>,
    stated: ResolvedType,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let channel = channel_for_closure(&stated, resolver.registry);
    let frame = ClosureFrame::enter(resolver, Some(stated.clone()), channel);
    // The stated type is the hint for the last expression, as the
    // return type of a function is. Without it, a last expression of
    // `Result.Ok(v * 3)` in a closure that states `-> Result<Int, Int>`
    // cannot get `E`.
    resolve_body_with_expected(body, Some(&stated), resolver, diagnostics);
    check_return_type(body, None, span, resolver, diagnostics);
    frame.exit(resolver);
    stated
}

/// Resolve the body of a block closure with no error channel. The
/// body gives the return type. A last expression that widens into the
/// return type of the destination takes that type.
fn resolve_plain_body(
    body: &mut Vec<Statement>,
    expected_return: Option<&ResolvedType>,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let frame = ClosureFrame::enter(resolver, expected_return.cloned(), None);
    resolve_body_with_expected(body, expected_return, resolver, diagnostics);
    let mut body_ty = body_end_type(body, resolver.registry);
    // A resolved destination checks each `return` at its own site.
    // With none, the body gives the type and each `return` gets its
    // check here.
    if !expected_return.is_some_and(ResolvedType::is_resolved) {
        body_ty = check_inferred_returns(body, body_ty, resolver, diagnostics);
    }
    frame.exit(resolver);
    let widened = match body.last_mut() {
        Some(Statement::Expr(tail)) => widened_return(tail, expected_return, resolver.registry),
        _ => None,
    };
    widened.unwrap_or_else(|| closure_return_type(body_ty, expected_return, resolver.registry))
}

/// Resolve the body of a block closure that takes its error channel
/// from its destination. The body reads like the body of a `!`
/// function, and the closure returns the `Result` of the destination.
fn resolve_destination_body(
    body: &mut Vec<Statement>,
    channel: ErrorChannel,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let result = channel.result.clone();
    let frame = ClosureFrame::enter(resolver, Some(channel.ok.clone()), Some(channel));
    resolve_returning_body(body, None, span, resolver, diagnostics);
    frame.exit(resolver);
    result
}

/// The short closure form of [`resolve_destination_body`]. A body
/// that is a `try` forwards the `Result` of its subject when the
/// types match.
fn resolve_returning_expr(
    body: &mut Expr,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if matches!(body.kind, ExprKind::Try { .. }) {
        if resolve_return_try(body, resolver, diagnostics) {
            return;
        }
    } else {
        let expected = return_site_expected(body, resolver.current_return_type.as_ref(), resolver);
        resolve_expr_with_expected(body, expected.as_ref(), resolver, diagnostics);
    }
    check_return_expr(body, resolver, diagnostics);
}

/// Resolve the body of a block closure with an open error channel.
/// The body gives the success type and the error type, and the
/// closure returns the `Result` of the two.
fn resolve_open_body(
    body: &mut Vec<Statement>,
    params: &[ResolvedType],
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let errors_before = diagnostics.len();
    let frame = ClosureFrame::enter(resolver, None, Some(ErrorChannel::open()));
    // A last expression of `Result.Ok(...)` has no `Result` type to
    // read here, so it gets its own error after the other statements.
    let wrapped_tail = match body.last() {
        Some(Statement::Expr(tail)) if is_hand_written_ok(tail) => body.pop(),
        _ => None,
    };
    resolve_body_with_expected(body, None, resolver, diagnostics);
    if let Some(Statement::Expr(mut tail)) = wrapped_tail {
        if !resolve_open_ok(&mut tail, resolver, diagnostics) {
            resolve_expr_with_expected(&mut tail, None, resolver, diagnostics);
        }
        body.push(Statement::Expr(tail));
    }
    close_open_body(
        body,
        frame,
        params,
        errors_before,
        span,
        resolver,
        diagnostics,
    )
}

/// The short closure form of [`resolve_open_body`].
fn resolve_open_expr(
    body: &mut Expr,
    params: &[ResolvedType],
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let errors_before = diagnostics.len();
    let frame = ClosureFrame::enter(resolver, None, Some(ErrorChannel::open()));
    if !resolve_open_ok(body, resolver, diagnostics) {
        resolve_expr_with_expected(body, None, resolver, diagnostics);
    }
    // The close works on statements. A body of one expression stays
    // one expression, because the close wraps a last expression in
    // place.
    let placeholder = unit_literal(body.span);
    let mut statements = vec![Statement::Expr(std::mem::replace(body, placeholder))];
    let ret = close_open_body(
        &mut statements,
        frame,
        params,
        errors_before,
        span,
        resolver,
        diagnostics,
    );
    if let Some(Statement::Expr(closed)) = statements.pop() {
        *body = closed;
    }
    ret
}

/// Close the open channel of a closure whose `body` has resolved,
/// and leave the closure. `params` are the parameter types of the
/// closure, and `errors_before` is the count of diagnostics before
/// the body resolved.
fn close_open_body(
    body: &mut Vec<Statement>,
    frame: ClosureFrame,
    params: &[ResolvedType],
    errors_before: usize,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let registry = resolver.registry;
    let tail = body_end_type(body, registry);
    let ok = check_inferred_returns(body, tail, resolver, diagnostics);
    let channel = frame.exit(resolver).unwrap_or_else(ErrorChannel::open);
    let quiet = diagnostics.len() == errors_before;
    let error = channel.error.clone();
    let result = close_open_channel(body, ok, error, quiet, span, registry, diagnostics);
    diagnostics.extend(unfit_errors_diagnostic(&channel, params, &result, registry));
    result
}

/// How a closure that states no return type gets its error channel.
enum ChannelRule {
    /// The body uses no `try` or `fail`, so the closure has no
    /// channel. A `Result` in the body is data.
    None,
    /// The destination returns a `Result`, which gives the channel.
    Destination(ErrorChannel),
    /// No destination gives a return type, so the body gives the
    /// channel.
    Open,
    /// The destination returns this type, which is not a `Result`.
    /// The closure takes it, so the call gets no second error.
    Refused(ResolvedType),
}

/// Pick the [`ChannelRule`] for a closure. `site` is the first `try`
/// or `fail` of its body. A return type that is not resolved, such as
/// the `U` of `map` before the call infers it, is no destination.
fn channel_rule(
    site: Option<ChannelUse>,
    params: &[ResolvedType],
    expected_return: Option<&ResolvedType>,
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) -> ChannelRule {
    let Some(site) = site else {
        return ChannelRule::None;
    };
    let Some(destination) = expected_return.filter(|ty| ty.is_resolved()) else {
        return ChannelRule::Open;
    };
    if let Some(channel) = channel_for_destination(destination, registry) {
        return ChannelRule::Destination(channel);
    }
    let expected = ResolvedType::Anonymous(AnonymousKind::Function {
        params: params.to_vec(),
        ret: Box::new(destination.clone()),
    });
    let repair = match site.keyword {
        "assert" => "Move the `assert` out of the closure",
        _ => "Handle the error in the body with `rescue`",
    };
    diagnostics.push(Diagnostic::error_with_hint(
        format!(
            "`{}` needs an error channel, and this closure goes where `{}` is expected",
            site.keyword,
            display_type(&expected, registry, DisplayStyle::Source),
        ),
        format!("that type has no `!`, so the closure cannot fail. {repair}"),
        site.span,
    ));
    ChannelRule::Refused(destination.clone())
}

/// A `try`, a `fail`, or an `assert` in a closure body.
struct ChannelUse {
    keyword: &'static str,
    span: Span,
}

/// Finds the first [`ChannelUse`] of a closure body. A use in a
/// nested closure belongs to that closure.
#[derive(Default)]
struct ChannelUses {
    first: Option<ChannelUse>,
}

impl<'ast> Visitor<'ast> for ChannelUses {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        if self.first.is_some() {
            return;
        }
        let keyword = match &expr.kind {
            ExprKind::Closure { .. } | ExprKind::ShortClosure { .. } => return,
            ExprKind::Assert { .. } => "assert",
            ExprKind::Fail { .. } => "fail",
            ExprKind::Try { .. } => "try",
            _ => return walk_expr(self, expr),
        };
        self.first = Some(ChannelUse {
            keyword,
            span: expr.span,
        });
    }
}

fn first_channel_use(body: &[Statement]) -> Option<ChannelUse> {
    let mut uses = ChannelUses::default();
    walk_body(&mut uses, body);
    uses.first
}

fn first_channel_use_in(body: &Expr) -> Option<ChannelUse> {
    let mut uses = ChannelUses::default();
    uses.visit_expr(body);
    uses.first
}

/// The resolver state that a closure body replaces, kept for the way
/// out. A `return`, a `break`, a `try`, or a `fail` in the body
/// belongs to the closure and never to the enclosing function.
struct ClosureFrame {
    error_channel: Option<ErrorChannel>,
    in_script_body: bool,
    loop_break_seen: Vec<bool>,
    loop_depth: u32,
    return_type: Option<ResolvedType>,
}

impl ClosureFrame {
    /// Installs the return type and the error channel of the closure.
    fn enter(
        resolver: &mut Resolver<'_>,
        return_type: Option<ResolvedType>,
        channel: Option<ErrorChannel>,
    ) -> Self {
        Self {
            error_channel: std::mem::replace(&mut resolver.error_channel, channel),
            in_script_body: std::mem::replace(&mut resolver.in_script_body, false),
            loop_break_seen: std::mem::take(&mut resolver.loop_break_seen),
            loop_depth: std::mem::replace(&mut resolver.loop_depth, 0),
            return_type: std::mem::replace(&mut resolver.current_return_type, return_type),
        }
    }

    /// Installs a channel that takes each `try` and `fail` with no
    /// check, for a closure that goes where `destination` is the
    /// return type and no `!` is there.
    fn refused(resolver: &mut Resolver<'_>, destination: &ResolvedType) -> Self {
        Self::enter(
            resolver,
            Some(destination.clone()),
            Some(ErrorChannel::refused()),
        )
    }

    /// Restores the state of the enclosing body, and gives back the
    /// error channel of the closure as the body left it.
    fn exit(self, resolver: &mut Resolver<'_>) -> Option<ErrorChannel> {
        resolver.loop_break_seen = self.loop_break_seen;
        resolver.loop_depth = self.loop_depth;
        resolver.in_script_body = self.in_script_body;
        resolver.current_return_type = self.return_type;
        std::mem::replace(&mut resolver.error_channel, self.error_channel)
    }
}

/// Compute each closure param's declared type. Annotation wins over
/// context. Both missing diagnoses and substitutes
/// [`ResolvedType::Failed`].
fn bind_closure_params(
    params: &mut [ClosureParam],
    expected_params: Option<&[ResolvedType]>,
    span: Span,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<ResolvedType> {
    if let Some(expected) = expected_params
        && expected.len() != params.len()
    {
        diagnostics.push(Diagnostic::error(
            format!(
                "closure expects {} parameter{}, got {}",
                expected.len(),
                if expected.len() == 1 { "" } else { "s" },
                params.len(),
            ),
            span,
        ));
    }
    params
        .iter_mut()
        .enumerate()
        .map(|(index, param)| {
            let context = expected_params.and_then(|p| p.get(index));
            resolve_closure_param(param, context, resolver, diagnostics)
        })
        .collect()
}

fn resolve_closure_param(
    param: &mut ClosureParam,
    expected: Option<&ResolvedType>,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    match param {
        ClosureParam::Name {
            type_expr: Some(type_expr),
            ..
        }
        | ClosureParam::Wildcard {
            type_expr: Some(type_expr),
            ..
        } => resolve_type_expr(
            type_expr,
            TypeParamScope::default(),
            resolver.resolution_scope(),
            diagnostics,
        ),
        ClosureParam::Name {
            name,
            span,
            type_expr: None,
            ..
        } => match expected {
            Some(expected_ty) => expected_ty.clone(),
            None => {
                diagnostics.push(Diagnostic::error(
                    format!(
                        "closure parameter `{name}` needs a type annotation \
                         (no surrounding context to infer from)",
                    ),
                    *span,
                ));
                ResolvedType::Failed
            }
        },
        ClosureParam::Wildcard {
            type_expr: None, ..
        } => expected.cloned().unwrap_or(ResolvedType::Unresolved),
    }
}

/// Stamp `local_id` on each `Name` param after resolving its type so
/// the body can resolve `Resolution::Local` references to the right
/// ids.
fn declare_closure_params(
    params: &mut [ClosureParam],
    resolved: &[ResolvedType],
    resolver: &mut Resolver<'_>,
) {
    for (param, param_ty) in params.iter_mut().zip(resolved.iter()) {
        match param {
            ClosureParam::Name { local_id, name, .. } => {
                let id = resolver.scope.declare(name.as_str(), param_ty.clone());
                *local_id = Some(id);
            }
            ClosureParam::Wildcard { local_id, .. } => {
                let id = resolver.scope.declare_anonymous(param_ty.clone());
                *local_id = Some(id);
            }
        }
    }
}

/// Pick the return type of a closure that states none. A destination
/// that returns unit wins, so the closure discards its last value as
/// a function does. Then the type the body gives wins (its trailing
/// expression or its first `return`), else the expected return from
/// context, else [`ResolvedType::Unresolved`].
fn closure_return_type(
    body_return: Option<ResolvedType>,
    expected: Option<&ResolvedType>,
    registry: &GlobalRegistry,
) -> ResolvedType {
    if let Some(unit) = expected.filter(|ty| is_primitive(ty, registry, "Unit")) {
        return unit.clone();
    }
    if let Some(ty) = body_return
        && ty.is_resolved()
    {
        return ty;
    }
    expected.cloned().unwrap_or(ResolvedType::Unresolved)
}

/// The return type of the destination, when the value of the closure
/// body widens into it. The value gets the coercion for the widening.
fn widened_return(
    value: &mut Expr,
    expected_return: Option<&ResolvedType>,
    registry: &GlobalRegistry,
) -> Option<ResolvedType> {
    let expected = expected_return.filter(|ty| ty.is_resolved())?;
    let actual = value.resolution.clone();
    if !actual.is_resolved() {
        return None;
    }
    check_compatible_stamping(value, &actual, expected, registry)
        .is_none()
        .then(|| expected.clone())
}

const PLAIN_VALUE_HINT: &str = "a closure that uses neither `try` nor `fail` returns its last \
     expression as written, so wrap the value in `Result.Ok(...)`";

/// The error `message` for `value`, which does not fit `expected`. A
/// closure that returns a plain value where `expected` returns a
/// `Result` gets a hint.
pub(super) fn closure_mismatch_diagnostic(
    message: String,
    value: &Expr,
    expected: &ResolvedType,
    span: Span,
    registry: &GlobalRegistry,
) -> Diagnostic {
    let states_no_return = matches!(
        &value.kind,
        ExprKind::Closure {
            return_type: None,
            ..
        } | ExprKind::ShortClosure { .. }
    );
    let returns_result = |ty: &ResolvedType| {
        expected_function_return(Some(&peel_alias(ty, registry)))
            .is_some_and(|ret| channel_for_destination(ret, registry).is_some())
    };
    if states_no_return && returns_result(expected) && !returns_result(&value.resolution) {
        Diagnostic::error_with_hint(message, PLAIN_VALUE_HINT, span)
    } else {
        Diagnostic::error(message, span)
    }
}

/// Resolve the closure's `-> T` annotation eagerly so it can both
/// seed `current_return_type` for body resolution and fall through
/// as the closure's published return type.
fn resolve_return_annotation(
    annotation: &mut Option<TypeExpr>,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ResolvedType> {
    let type_expr = annotation.as_mut()?;
    Some(resolve_type_expr(
        type_expr,
        TypeParamScope::default(),
        resolver.resolution_scope(),
        diagnostics,
    ))
}

/// The type that the end of `body` gives. A body with no last
/// expression gives unit, as the body of a function does.
fn body_end_type(body: &[Statement], registry: &GlobalRegistry) -> Option<ResolvedType> {
    match body.last() {
        Some(Statement::Expr(expr)) => Some(expr.resolution.clone()),
        Some(Statement::Return { .. }) => None,
        _ => Some(registry.primitive("Unit")),
    }
}

fn expected_function_params(expected: Option<&ResolvedType>) -> Option<&[ResolvedType]> {
    match expected {
        Some(ResolvedType::Anonymous(AnonymousKind::Function { params, .. })) => Some(params),
        _ => None,
    }
}

fn expected_function_return(expected: Option<&ResolvedType>) -> Option<&ResolvedType> {
    match expected {
        Some(ResolvedType::Anonymous(AnonymousKind::Function { ret, .. })) => Some(ret),
        _ => None,
    }
}
