//! Control-flow expression resolution: `if` / `else`, `cond ... end`,
//! the `?:` ternary, and `while`.
//!
//! `if`, `cond`, and ternary are value-producing when every reaching
//! arm tail type joins. The join is strict equality with `Never` as
//! the lattice bottom (`T ∪ Never = T`). Divergent arms (bodies that
//! end in `return`) contribute `Never` and so do not constrain the
//! join. With no expected type the arms hint each other through
//! [`super::speculation::resolve_arms`].
//!
//! The one coercion runs before the join. When the expected type is
//! a union, [`widen_arm_tails`] widens arms that yield different
//! members into it, so the join sees arms that agree. Numeric arms
//! never widen.
//!
//! `while` stays Unit-typed. Loops are statement-shaped.
//!
//! Statement-position `for` rewrites during the body walk before its
//! generated assignments, `loop`, and `match` nodes resolve.
//!
//! [`body_tail_expr`], [`body_tail_type`], [`join_arm_tails`],
//! [`require_bool_condition`], [`resolve_arm_tails`], and
//! [`widen_arm_tails`] are also consumed by `super::match_expr` and
//! `super::process`.

use koja_ast::ast::{CondArm, Diagnostic, Expr, Statement};
use koja_ast::identifier::ResolvedType;
use koja_ast::span::Span;

use super::coercion::{Compatible, check_compatible, check_compatible_stamping};
use super::ctx::Resolver;
use super::expr::{resolve_expr, resolve_expr_with_expected};
use super::speculation::{ArmSet, ArmTail, Restorable, resolve_arms};
use super::types::{is_primitive, peel_alias, types_equivalent};
use super::walker::resolve_body_with_expected;
use crate::registry::{DisplayStyle, GlobalRegistry, display_type};

pub(super) fn resolve_if(
    condition: &mut Expr,
    then_body: &mut Vec<Statement>,
    else_body: Option<&mut Vec<Statement>>,
    expected: Option<&ResolvedType>,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    resolve_expr(condition, resolver, diagnostics);
    require_bool_condition("if", condition, resolver.registry, diagnostics);
    let Some(else_body) = else_body else {
        // No-`else` `if` is statement-shaped. There is no else-arm
        // to join, so the surface expression is `Unit`.
        resolve_body_with_expected(then_body, expected, resolver, diagnostics);
        return resolver.registry.primitive("Unit");
    };
    let tails = resolve_arm_tails(
        &mut IfArms {
            else_body,
            then_body,
        },
        expected,
        resolver,
        diagnostics,
    );
    join_two_arms("if/else", &tails, span, resolver.registry, diagnostics)
}

/// The two bodies of an `if` / `else`.
struct IfArms<'a> {
    else_body: &'a mut Vec<Statement>,
    then_body: &'a mut Vec<Statement>,
}

impl Restorable for IfArms<'_> {
    type Saved = (Vec<Statement>, Vec<Statement>);

    fn save(&self) -> Self::Saved {
        (self.then_body.clone(), self.else_body.clone())
    }

    fn restore(&mut self, (then_body, else_body): Self::Saved) {
        *self.then_body = then_body;
        *self.else_body = else_body;
    }
}

impl ArmSet for IfArms<'_> {
    fn resolve(
        &mut self,
        hint: Option<&ResolvedType>,
        resolver: &mut Resolver<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<ArmTail> {
        resolve_body_with_expected(self.then_body, hint, resolver, diagnostics);
        resolve_body_with_expected(self.else_body, hint, resolver, diagnostics);
        vec![
            (
                "then".to_string(),
                body_tail_type(self.then_body, resolver.registry),
            ),
            (
                "else".to_string(),
                body_tail_type(self.else_body, resolver.registry),
            ),
        ]
    }

    fn tail_exprs(&mut self) -> Vec<Option<&mut Expr>> {
        vec![
            body_tail_expr(self.then_body),
            body_tail_expr(self.else_body),
        ]
    }
}

/// Resolve a `cond ? then_expr : else_expr` ternary. Same arm-tail
/// join semantics as `if`/`else` (strict equality with `Never` as
/// bottom), but the arms are expressions rather than statement
/// bodies so the resolver reads `expr.resolution` directly instead
/// of routing through `body_tail_type`. The parser disallows nested
/// ternaries (`a ? b ? c : d : e` is a parse error), so the resolver
/// only ever joins two arms here.
pub(super) fn resolve_ternary(
    condition: &mut Expr,
    then_expr: &mut Expr,
    else_expr: &mut Expr,
    expected: Option<&ResolvedType>,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    resolve_expr(condition, resolver, diagnostics);
    require_bool_condition("ternary", condition, resolver.registry, diagnostics);
    let tails = resolve_arm_tails(
        &mut TernaryArms {
            else_expr,
            then_expr,
        },
        expected,
        resolver,
        diagnostics,
    );
    join_two_arms("ternary", &tails, span, resolver.registry, diagnostics)
}

/// The two value expressions of a `?:` ternary.
struct TernaryArms<'a> {
    else_expr: &'a mut Expr,
    then_expr: &'a mut Expr,
}

impl Restorable for TernaryArms<'_> {
    type Saved = (Expr, Expr);

    fn save(&self) -> Self::Saved {
        (self.then_expr.clone(), self.else_expr.clone())
    }

    fn restore(&mut self, (then_expr, else_expr): Self::Saved) {
        *self.then_expr = then_expr;
        *self.else_expr = else_expr;
    }
}

impl ArmSet for TernaryArms<'_> {
    fn resolve(
        &mut self,
        hint: Option<&ResolvedType>,
        resolver: &mut Resolver<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<ArmTail> {
        resolve_expr_with_expected(self.then_expr, hint, resolver, diagnostics);
        resolve_expr_with_expected(self.else_expr, hint, resolver, diagnostics);
        vec![
            ("then".to_string(), self.then_expr.resolution.clone()),
            ("else".to_string(), self.else_expr.resolution.clone()),
        ]
    }

    fn tail_exprs(&mut self) -> Vec<Option<&mut Expr>> {
        vec![Some(&mut *self.then_expr), Some(&mut *self.else_expr)]
    }
}

/// Resolve a `cond ... end` chain. Every arm's condition is a `Bool`,
/// every arm's body resolves, and the result type is the strict-
/// equality join of every arm tail type plus the else-body tail
/// (treating `Never` as bottom). Missing
/// `else_body` defaults to a Unit sink so a `cond` without an else
/// joins to `Unit` regardless of the arm tails, but the parser
/// requires `else`, so this branch is defensive.
pub(super) fn resolve_cond(
    arms: &mut [CondArm],
    else_body: Option<&mut Vec<Statement>>,
    expected: Option<&ResolvedType>,
    span: Span,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    for arm in arms.iter_mut() {
        resolve_expr(&mut arm.condition, resolver, diagnostics);
        require_bool_condition("cond", &arm.condition, resolver.registry, diagnostics);
    }
    let tails = match else_body {
        Some(else_body) => resolve_arm_tails(
            &mut CondArms { arms, else_body },
            expected,
            resolver,
            diagnostics,
        ),
        None => {
            let mut tails = resolve_cond_arm_bodies(arms, expected, resolver, diagnostics);
            tails.push(("else".to_string(), resolver.registry.primitive("Unit")));
            tails
        }
    };
    join_arm_tails("cond", &tails, span, resolver.registry, diagnostics)
}

/// Resolve every `cond` arm body against `hint` and label the tails.
fn resolve_cond_arm_bodies(
    arms: &mut [CondArm],
    hint: Option<&ResolvedType>,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<ArmTail> {
    arms.iter_mut()
        .enumerate()
        .map(|(index, arm)| {
            resolve_body_with_expected(&mut arm.body, hint, resolver, diagnostics);
            (
                format!("arm #{}", index + 1),
                body_tail_type(&arm.body, resolver.registry),
            )
        })
        .collect()
}

/// The arm bodies and else body of a `cond`. Conditions are
/// resolved before this is built.
struct CondArms<'a> {
    arms: &'a mut [CondArm],
    else_body: &'a mut Vec<Statement>,
}

impl Restorable for CondArms<'_> {
    type Saved = (Vec<CondArm>, Vec<Statement>);

    fn save(&self) -> Self::Saved {
        (self.arms.to_vec(), self.else_body.clone())
    }

    fn restore(&mut self, (arms, else_body): Self::Saved) {
        self.arms.clone_from_slice(&arms);
        *self.else_body = else_body;
    }
}

impl ArmSet for CondArms<'_> {
    fn resolve(
        &mut self,
        hint: Option<&ResolvedType>,
        resolver: &mut Resolver<'_>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Vec<ArmTail> {
        let mut tails = resolve_cond_arm_bodies(self.arms, hint, resolver, diagnostics);
        resolve_body_with_expected(self.else_body, hint, resolver, diagnostics);
        tails.push((
            "else".to_string(),
            body_tail_type(self.else_body, resolver.registry),
        ));
        tails
    }

    fn tail_exprs(&mut self) -> Vec<Option<&mut Expr>> {
        let mut exprs: Vec<_> = self
            .arms
            .iter_mut()
            .map(|arm| body_tail_expr(&mut arm.body))
            .collect();
        exprs.push(body_tail_expr(self.else_body));
        exprs
    }
}

/// Resolve a `while cond ... end` loop. Condition must be `Bool`.
/// The body resolves under the same scope as anywhere else, with
/// `loop_depth` bumped and a fresh `loop_break_seen` slot pushed
/// so any inner `break` is gated to this loop and does not bleed
/// up to an outer enclosing loop. Result type is always `Unit`:
/// the cond-false fall-through means a `while` exits without
/// `break` even when the body contains one, so the divergent-
/// `Never` shape `resolve_loop` enables does not apply.
pub(super) fn resolve_while(
    condition: &mut Expr,
    body: &mut Vec<Statement>,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    resolve_expr(condition, resolver, diagnostics);
    require_bool_condition("while", condition, resolver.registry, diagnostics);
    resolver.loop_depth += 1;
    resolver.loop_break_seen.push(false);
    resolve_body_with_expected(body, None, resolver, diagnostics);
    resolver.loop_break_seen.pop();
    resolver.loop_depth -= 1;
    resolver.registry.primitive("Unit")
}

/// Resolve a `loop ... end`. Bumps `loop_depth` (so `break` is
/// admitted) and pushes a fresh `loop_break_seen` slot. The result
/// type is `Never` when no `break` targeted this loop (the body
/// only exits via `return` / `panic` / not at all), and `Unit`
/// when at least one targeted break fired (the loop yields control
/// to its surroundings with no value at the break site).
pub(super) fn resolve_loop(
    body: &mut Vec<Statement>,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    resolver.loop_depth += 1;
    resolver.loop_break_seen.push(false);
    resolve_body_with_expected(body, None, resolver, diagnostics);
    let saw_break = resolver
        .loop_break_seen
        .pop()
        .expect("loop_break_seen push/pop balanced");
    resolver.loop_depth -= 1;
    if saw_break {
        resolver.registry.primitive("Unit")
    } else {
        resolver.registry.primitive("Never")
    }
}

/// Resolve `arms` against `expected` and return the tails, ready for
/// the join. [`resolve_arms`] walks the arms, and then
/// [`widen_arm_tails`] widens tails that disagree into an expected
/// union.
pub(super) fn resolve_arm_tails(
    arms: &mut impl ArmSet,
    expected: Option<&ResolvedType>,
    resolver: &mut Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Vec<ArmTail> {
    let mut tails = resolve_arms(arms, expected, resolver, diagnostics);
    widen_arm_tails(&mut tails, arms.tail_exprs(), expected, resolver.registry);
    tails
}

/// Widen arm tails that disagree into an expected union. The step
/// acts only when `expected` is a union and every tail that does not
/// diverge is a member of it or a narrower union. Each of those tail
/// expressions gets the widening coercion and its tail type becomes
/// `expected`, so the join that follows sees arms that agree.
///
/// In every other case the tails stay as they are and the join
/// reports the mismatch. Arms that already agree also stay as they
/// are, and the whole expression widens at the site that takes it.
///
/// `exprs` holds the expression behind each tail, in tail order.
pub(super) fn widen_arm_tails(
    tails: &mut [ArmTail],
    exprs: Vec<Option<&mut Expr>>,
    expected: Option<&ResolvedType>,
    registry: &GlobalRegistry,
) {
    debug_assert_eq!(tails.len(), exprs.len());
    let Some(expected) = expected else {
        return;
    };
    if !is_resolved_union(expected, registry) || !tails_disagree(tails, registry) {
        return;
    }
    let all_fit = tails
        .iter()
        .zip(&exprs)
        .all(|((_, ty), expr)| tail_fits_union(ty, expr.as_deref(), expected, registry));
    if !all_fit {
        return;
    }
    for ((_, ty), expr) in tails.iter_mut().zip(exprs) {
        if is_never(ty, registry) {
            continue;
        }
        let Some(expr) = expr else {
            continue;
        };
        check_compatible_stamping(expr, ty, expected, registry);
        *ty = expected.clone();
    }
}

fn is_resolved_union(ty: &ResolvedType, registry: &GlobalRegistry) -> bool {
    ty.is_resolved() && peel_alias(ty, registry).as_union().is_some()
}

/// True when every tail is resolved and two tails that do not
/// diverge have different types.
fn tails_disagree(tails: &[ArmTail], registry: &GlobalRegistry) -> bool {
    if tails.iter().any(|(_, ty)| !ty.is_resolved()) {
        return false;
    }
    let mut reaching = tails
        .iter()
        .map(|(_, ty)| ty)
        .filter(|ty| !is_never(ty, registry));
    let Some(first) = reaching.next() else {
        return false;
    };
    reaching.any(|ty| !types_equivalent(first, ty, registry))
}

/// True when one tail can take the type `union`. A tail that diverges
/// has no value to widen, so it fits. Any other tail needs an
/// expression to carry the coercion.
fn tail_fits_union(
    ty: &ResolvedType,
    expr: Option<&Expr>,
    union: &ResolvedType,
    registry: &GlobalRegistry,
) -> bool {
    if is_never(ty, registry) {
        return true;
    }
    expr.is_some_and(|expr| {
        matches!(
            check_compatible(expr, ty, union, registry),
            Compatible::Strict | Compatible::UnionWiden { .. }
        )
    })
}

/// Join exactly two arm tails (`if`/`else`'s shape). Separated from
/// the n-arm [`join_arm_tails`] so the diagnostic naming the
/// offending arms ("then" / "else") stays terse.
fn join_two_arms(
    keyword: &str,
    tails: &[ArmTail],
    span: Span,
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    let [(then_label, then_ty), (else_label, else_ty)] = tails else {
        unreachable!("join_two_arms called with {} tails", tails.len());
    };
    if !then_ty.is_resolved() || !else_ty.is_resolved() {
        return ResolvedType::Failed;
    }
    let then_never = is_never(then_ty, registry);
    let else_never = is_never(else_ty, registry);
    if then_never && else_never {
        return registry.primitive("Never");
    }
    if then_never {
        return else_ty.clone();
    }
    if else_never {
        return then_ty.clone();
    }
    if types_equivalent(then_ty, else_ty, registry) {
        return then_ty.clone();
    }
    diagnostics.push(Diagnostic::error(
        format!(
            "{keyword} arms have inconsistent types. {then_label}=`{}`, {else_label}=`{}`",
            display_type(then_ty, registry, DisplayStyle::Source),
            display_type(else_ty, registry, DisplayStyle::Source),
        ),
        span,
    ));
    ResolvedType::Failed
}

/// N-arm join used by `cond` and `match`. Returns the unique
/// non-`Never` tail type, `Never` when every tail diverges, or
/// `Unresolved` after a mismatch diagnostic. Unresolved tails
/// short-circuit the join (an upstream resolution error already
/// produced its own diagnostic).
pub(super) fn join_arm_tails(
    keyword: &str,
    tails: &[ArmTail],
    span: Span,
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedType {
    if tails.iter().any(|(_, t)| !t.is_resolved()) {
        return ResolvedType::Failed;
    }
    let mut joined: Option<(&str, &ResolvedType)> = None;
    for (label, ty) in tails {
        if is_never(ty, registry) {
            continue;
        }
        match joined {
            None => joined = Some((label, ty)),
            Some((_, expected)) if types_equivalent(expected, ty, registry) => {}
            Some((expected_label, expected)) => {
                diagnostics.push(Diagnostic::error(
                    format!(
                        "{keyword} arms have inconsistent types. Expected `{}` (from {expected_label}), \
                         got `{}` (from {label})",
                        display_type(expected, registry, DisplayStyle::Source),
                        display_type(ty, registry, DisplayStyle::Source),
                    ),
                    span,
                ));
                return ResolvedType::Failed;
            }
        }
    }
    match joined {
        Some((_, ty)) => ty.clone(),
        None => registry.primitive("Never"),
    }
}

/// Compute a body's tail type. A body that diverges is `Never` (see
/// [`body_diverges`]). In every other case the trailing statement
/// gives the type. A `Statement::Expr` gives its resolved type, and
/// an empty body or any other statement kind gives `Unit`.
pub(super) fn body_tail_type(body: &[Statement], registry: &GlobalRegistry) -> ResolvedType {
    if body_diverges(body, registry) {
        return registry.primitive("Never");
    }
    match body.last() {
        Some(Statement::Expr(expr)) => expr.resolution.clone(),
        Some(_) | None => registry.primitive("Unit"),
    }
}

/// The last expression of a body, or `None` when the body does not
/// end in an expression. The caller skips a body whose
/// [`body_tail_type`] is `Never`.
pub(super) fn body_tail_expr(body: &mut [Statement]) -> Option<&mut Expr> {
    match body.last_mut() {
        Some(Statement::Expr(expr)) => Some(expr),
        Some(_) | None => None,
    }
}

/// True when a statement in the body leaves it, so control never
/// reaches the end of the body. A `return`, a `break`, and an
/// expression of type `Never` each leave. IR lowering closes a body at
/// each of these statements. It also closes a body at an expression
/// that no path leaves, and it reads that from the graph, so it does
/// not depend on this list for that case.
fn body_diverges(body: &[Statement], registry: &GlobalRegistry) -> bool {
    body.iter().any(|statement| match statement {
        Statement::Return { .. } | Statement::Break { .. } => true,
        Statement::Expr(expr) => is_never(&expr.resolution, registry),
        _ => false,
    })
}

pub(super) fn is_never(ty: &ResolvedType, registry: &GlobalRegistry) -> bool {
    is_primitive(ty, registry, "Never")
}

/// Diagnose a non-Bool condition. Skips the check when the
/// condition itself failed to resolve, since its own diagnostic is
/// already in flight.
pub(super) fn require_bool_condition(
    keyword: &str,
    condition: &Expr,
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if !condition.resolution.is_resolved() {
        return;
    }
    if !is_primitive(&condition.resolution, registry, "Bool") {
        diagnostics.push(Diagnostic::error(
            format!(
                "`{keyword}` condition must be `Bool`, got `{}`",
                display_type(&condition.resolution, registry, DisplayStyle::Source),
            ),
            condition.span,
        ));
    }
}
