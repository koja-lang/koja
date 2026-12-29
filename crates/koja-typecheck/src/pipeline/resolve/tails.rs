//! The tails of a function that wraps its success value in
//! `Result.Ok`.
//!
//! A tail is the last expression of the body, or the value of a
//! `return`. When that expression is an `if` / `else`, a `cond`, a
//! `match`, a `receive`, a ternary, or an expression in parentheses,
//! the last expression of each arm is a tail in its place, at any
//! depth. A `rescue` is a `match` by now, so its handler is an arm.
//! An `if` with no `else` and a loop have no arms in this sense.
//!
//! Each tail gives the `Result` of the function at the point where
//! the value leaves. A `try` whose subject already has that type
//! gives its subject, which leaves a plain call for the tail-call
//! pass of the IR. An arm that leaves stays as it is. Every other
//! value wraps in `Result.Ok`.
//!
//! [`wrap_tails`] serves a success value. [`wrap_unit_tails`] serves
//! a function with no success value, which succeeds where control
//! falls off the end of a body.

use koja_ast::ast::{Expr, ExprKind, Statement};
use koja_ast::coercion::Coercion;
use koja_ast::identifier::ResolvedType;
use koja_ast::span::Span;

use super::control_flow::{body_tail_type, is_never};
use super::error_channel::{ok_unit_construction, ok_wrap_expr, try_subject, unit_literal};
use super::return_type::statement_span;
use super::types::{is_primitive, types_equivalent};
use crate::registry::GlobalRegistry;

/// Replace a `try` with its subject when the subject has the type
/// `result` and the value of the `try` does not convert. Returns
/// `false`, with `expr` as it was, in every other case.
pub(super) fn forward_try(
    expr: &mut Expr,
    result: &ResolvedType,
    registry: &GlobalRegistry,
) -> bool {
    let forwards = expr.coercion.is_none()
        && try_subject(expr)
            .is_some_and(|subject| types_equivalent(&subject.resolution, result, registry));
    if !forwards {
        return false;
    }
    let taken = std::mem::replace(expr, unit_literal(expr.span));
    let ExprKind::Match { subject, .. } = taken.kind else {
        unreachable!("the subject of a `try` comes from a `match`");
    };
    *expr = *subject;
    true
}

/// Make each tail of `expr` give `result`. `expr` is a success value
/// that passed its check against the success type.
pub(super) fn wrap_tails(expr: &mut Expr, result: &ResolvedType, registry: &GlobalRegistry) {
    Tails { registry, result }.wrap_value(expr, None);
}

/// Make the end of `body` give `result`, for a function with no
/// success value whose `body` can fall off its end. `span` places the
/// `Result.Ok(())` of an empty body.
pub(super) fn wrap_unit_tails(
    body: &mut Vec<Statement>,
    result: &ResolvedType,
    span: Span,
    registry: &GlobalRegistry,
) {
    Tails { registry, result }.close_unit_body(body, span);
}

/// The walk over the tails of one function. `result` is the `Result`
/// that each tail gives.
struct Tails<'a> {
    registry: &'a GlobalRegistry,
    result: &'a ResolvedType,
}

impl Tails<'_> {
    /// Make the end of `body` give the `Result`. The last expression
    /// takes it when it has arms or forwards a `try`, and in every
    /// other case `Result.Ok(())` goes after the last statement.
    fn close_unit_body(&self, body: &mut Vec<Statement>, span: Span) {
        if let Some(Statement::Expr(tail)) = body.last_mut()
            && self.wrap_unit(tail)
        {
            return;
        }
        let span = body.last().map_or(span, statement_span);
        body.push(Statement::Expr(ok_unit_construction(
            self.result,
            span,
            self.registry,
        )));
    }

    /// True when a statement of `body` leaves it, so the body gives
    /// no value.
    fn leaves(&self, body: &[Statement]) -> bool {
        is_never(&body_tail_type(body, self.registry), self.registry)
    }

    /// Make `expr`, the last expression of a body with no success
    /// value, give the `Result`. Returns `false`, with `expr` as it
    /// was, when `expr` has no arms to take the `Result`.
    fn wrap_unit(&self, expr: &mut Expr) -> bool {
        if forward_try(expr, self.result, self.registry) {
            return true;
        }
        let span = expr.span;
        let is_unit = is_primitive(&expr.resolution, self.registry, "Unit");
        match &mut expr.kind {
            ExprKind::Group { expr: inner } => {
                if !self.wrap_unit(inner) {
                    return false;
                }
            }
            // The arms of a ternary have no statements, so each arm
            // wraps as a value. That needs arms of the unit type.
            ExprKind::Ternary { .. } if is_unit => self.wrap_value(expr, None),
            _ => {
                let Some(bodies) = arm_bodies(expr) else {
                    return false;
                };
                for body in bodies {
                    self.wrap_unit_body(body, span);
                }
            }
        }
        expr.resolution = self.result.clone();
        true
    }

    /// Make the arm `body` of a function with no success value give
    /// the `Result`, unless the arm leaves.
    fn wrap_unit_body(&self, body: &mut Vec<Statement>, span: Span) {
        if !self.leaves(body) {
            self.close_unit_body(body, span);
        }
    }

    /// Make each tail of the success value `expr` give the `Result`.
    /// `widening` is the conversion of an expression with arms that
    /// holds `expr`, which each tail value takes before it wraps.
    fn wrap_value(&self, expr: &mut Expr, widening: Option<Coercion>) {
        if widening.is_none() && forward_try(expr, self.result, self.registry) {
            return;
        }
        let span = expr.span;
        // The conversion of the whole expression moves to its tails.
        // A tail that already widens into a union takes the wider
        // union of the expression that holds it.
        let widening = widening.or(expr.coercion.take());
        // An expression that never returns is one value, so its arms
        // stay as they are.
        let returns = !is_never(&expr.resolution, self.registry);
        if returns && let Some(bodies) = arm_bodies(expr) {
            for body in bodies {
                self.wrap_value_body(body, widening.clone(), span);
            }
        } else if returns && let Some(arms) = arm_values(expr) {
            for arm in arms {
                if !is_never(&arm.resolution, self.registry) {
                    self.wrap_value(arm, widening.clone());
                }
            }
        } else {
            expr.coercion = widening;
            ok_wrap_expr(expr, self.result);
            return;
        }
        expr.resolution = self.result.clone();
    }

    /// Make the arm `body` of a success value give the `Result`,
    /// unless the arm leaves. A body with no last expression gives
    /// unit, so it takes `Result.Ok(())`.
    fn wrap_value_body(&self, body: &mut Vec<Statement>, widening: Option<Coercion>, span: Span) {
        if self.leaves(body) {
            return;
        }
        match body.last_mut() {
            Some(Statement::Expr(tail)) => self.wrap_value(tail, widening),
            _ => self.close_unit_body(body, span),
        }
    }
}

/// The bodies of the arms of `expr`, when its arms are bodies. The
/// `match` of a `try` that does not forward is one value, so it has
/// no arms here.
fn arm_bodies(expr: &mut Expr) -> Option<Vec<&mut Vec<Statement>>> {
    if try_subject(expr).is_some() {
        return None;
    }
    match &mut expr.kind {
        ExprKind::Cond {
            arms,
            else_body: Some(else_body),
        } => Some(
            arms.iter_mut()
                .map(|arm| &mut arm.body)
                .chain([else_body])
                .collect(),
        ),
        ExprKind::If {
            then_body,
            else_body: Some(else_body),
            ..
        } => Some(vec![then_body, else_body]),
        ExprKind::Match { arms, .. } => Some(arms.iter_mut().map(|arm| &mut arm.body).collect()),
        ExprKind::Receive {
            arms,
            after_timeout,
            after_body,
        } => Some(
            arms.iter_mut()
                .map(|arm| &mut arm.body)
                .chain(after_timeout.is_some().then_some(after_body))
                .collect(),
        ),
        _ => None,
    }
}

/// The arms of `expr`, when its arms are expressions.
fn arm_values(expr: &mut Expr) -> Option<Vec<&mut Expr>> {
    match &mut expr.kind {
        ExprKind::Group { expr: inner } => Some(vec![inner]),
        ExprKind::Ternary {
            then_expr,
            else_expr,
            ..
        } => Some(vec![then_expr, else_expr]),
        _ => None,
    }
}
