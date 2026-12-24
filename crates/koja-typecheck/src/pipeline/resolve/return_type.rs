//! Return-position checking of the trailing expression against the
//! declared return type, and of every explicit `return` statement.
//!
//! Once resolve has walked the body of a function or a block closure,
//! every `Statement::Expr` carries a resolved type. The compiler's
//! contract is that the body's final expression is the return value.
//! [`check_return_type`] enforces the typecheck side. When the declared
//! return type is non-Unit, the trailing statement must be a `return`
//! or a [`Statement::Expr`] whose resolution is compatible with the
//! declared return type. [`check_explicit_return`] applies the same
//! compatibility rules at each `return` site. A closure with no
//! declared return type gets them from [`check_inferred_returns`].

use koja_ast::ast::{Diagnostic, Edit, Expr, ExprKind, Statement};
use koja_ast::identifier::ResolvedType;
use koja_ast::span::{Position, Span};
use koja_ast::visit_mut::{VisitorMut, walk_body_mut, walk_expr_mut, walk_statement_mut};

use crate::registry::{DisplayStyle, GlobalRegistry, display_type};

use super::coercion::{Mismatch, check_compatible_stamping};
use super::ctx::Resolver;
use super::error_channel::{
    CLOSURE_WRAP_HINT, ChannelKind, ErrorChannel, ok_unit_construction, ok_wrap_expr,
};
use super::types::{is_primitive, types_equivalent};

/// Diagnose any mismatch between the declared return type of a
/// function or a block closure and the type produced by the trailing
/// expression of its `body`. In a `!`-spelled function the trailing
/// expression checks against the unwrapped success type instead, and
/// wraps in `Result.Ok` once it passes.
///
/// The declared type and the error channel come from `resolver`, the
/// same source [`check_explicit_return`] reads, so the two checks
/// cannot disagree. `owner` is the function name for the messages,
/// and `None` for a closure. `span` places the message for an empty
/// body.
///
/// Skips the check when:
/// - No declared type is in scope.
/// - The declared (or unwrapped success) type is `Unit`. The body's
///   last value is discarded, so arbitrary trailing types are fine.
///   A `-> () ! E` function additionally gets `Result.Ok(())`
///   appended when the body can fall off the end.
/// - The declared return is `<unresolved>`. The annotation already
///   triggered its own diagnostic upstream, and piling on with a return
///   mismatch only adds noise.
/// - The trailing statement is a `return`, which
///   [`check_explicit_return`] checks at its own site.
pub(super) fn check_return_type(
    body: &mut Vec<Statement>,
    owner: Option<&str>,
    span: Span,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(expected) = resolver.current_return_type.as_ref() else {
        return;
    };
    let registry = resolver.registry;
    let channel = resolver.error_channel.as_ref().filter(|c| c.ok_wraps);
    // In a `!`-spelled function the declared type is the full
    // `Result`, and `expected` is its success type.
    let declared = channel.map_or(expected, |c| &c.result);
    if !declared.is_resolved() {
        return;
    }
    if is_primitive(expected, registry, "Unit") {
        if let Some(channel) = channel
            && body_can_fall_off(body, registry)
        {
            let span = body.last().map_or(span, statement_span);
            body.push(Statement::Expr(ok_unit_construction(
                &channel.result,
                span,
                registry,
            )));
        }
        return;
    }
    let Some(last) = body.last_mut() else {
        diagnostics.push(Diagnostic::error(
            format!(
                "return type mismatch{}. Expected `{}`, found empty body",
                owner_site(owner),
                display_type(expected, registry, DisplayStyle::Source),
            ),
            span,
        ));
        return;
    };
    // A trailing `return` (including a desugared `fail`) already
    // checked at its own site, and the body cannot fall off the end
    // past it.
    if matches!(last, Statement::Return { .. }) {
        return;
    }
    let last_span = statement_span(last);
    let Statement::Expr(trailing) = last else {
        diagnostics.push(Diagnostic::error(
            format!(
                "return type mismatch{}. Expected `{}`, found a non-expression \
                 trailing statement",
                owner_site(owner),
                display_type(expected, registry, DisplayStyle::Source),
            ),
            last_span,
        ));
        return;
    };
    check_trailing_value(trailing, expected, channel, owner, registry, diagnostics);
}

/// Check the body of a short closure that takes its error channel
/// from its destination, and wrap it in `Result.Ok`. This is
/// [`check_return_type`] for a body of one expression, so a unit
/// success type takes a unit value.
pub(super) fn check_return_expr(
    body: &mut Expr,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(expected) = resolver.current_return_type.as_ref() else {
        return;
    };
    let channel = resolver.error_channel.as_ref().filter(|c| c.ok_wraps);
    check_trailing_value(
        body,
        expected,
        channel,
        None,
        resolver.registry,
        diagnostics,
    );
}

/// Check the value that a body ends in against `expected`, and wrap
/// it in `Result.Ok` when `channel` wraps.
fn check_trailing_value(
    trailing: &mut Expr,
    expected: &ResolvedType,
    channel: Option<&ErrorChannel>,
    owner: Option<&str>,
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let actual = trailing.resolution.clone();
    if !actual.is_resolved() {
        // Trailing expression already triggered its own diagnostic.
        // Skip to avoid pile-on noise.
        return;
    }
    // `Never` is the lattice bottom. A body that diverges (e.g. its
    // trailing expression is `if cond then return 1 else return 2 end`,
    // or a bare `panic()` call) satisfies any non-`Never` declared
    // return type without ever actually returning a value.
    if is_primitive(&actual, registry, "Never") {
        return;
    }
    if let Some(mismatch) = check_compatible_stamping(trailing, &actual, expected, registry) {
        let message = mismatch_message(mismatch, expected, &actual, owner, registry);
        let hint = auto_wrap_hint(channel, &actual, registry);
        diagnostics.push(mismatch_diagnostic(message, hint, trailing.span));
        return;
    }
    if let Some(channel) = channel {
        ok_wrap_expr(trailing, &channel.result);
    }
}

/// True when execution can reach the end of `body` and fall off:
/// the body is empty or its last statement neither returns nor
/// diverges.
pub(super) fn body_can_fall_off(body: &[Statement], registry: &GlobalRegistry) -> bool {
    match body.last() {
        None => true,
        Some(Statement::Return { .. }) => false,
        Some(Statement::Expr(expr)) => !is_primitive(&expr.resolution, registry, "Never"),
        Some(_) => true,
    }
}

/// A `!`-spelled function whose return site produces the full
/// `Result` type is almost always a hand-written `Result.Ok(...)`.
/// Surface the auto-wrap rule instead of a bare type mismatch. A
/// closure that takes its channel from its destination wraps the
/// same way and gets its own text.
fn auto_wrap_hint(
    channel: Option<&ErrorChannel>,
    actual: &ResolvedType,
    registry: &GlobalRegistry,
) -> Option<String> {
    let channel = channel.filter(|c| c.ok_wraps)?;
    if !types_equivalent(actual, &channel.result, registry) {
        return None;
    }
    if channel.kind == ChannelKind::Destination {
        return Some(CLOSURE_WRAP_HINT.to_string());
    }
    Some(
        "this function wraps success values in `Result.Ok` automatically, so return \
         the plain value (or use `fail` for the error path)"
            .to_string(),
    )
}

/// Typecheck an explicit `return` statement against the innermost
/// declared return type, applying [`check_return_type`]'s rules
/// (coercion stamping, `Never` carve-out, unresolved skips) at the
/// `return` site. Additionally rejects a bare `return` in a valued
/// function and a valued `return` in a Unit-returning body, with
/// script-tailored wording for the latter. Skipped when no resolved
/// declared type is in scope (see [`check_inferred_returns`]).
pub(super) fn check_explicit_return(
    value: Option<&mut Expr>,
    span: Span,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let Some(declared) = resolver.current_return_type.as_ref() else {
        return;
    };
    if !declared.is_resolved() {
        return;
    }
    check_return_value(value, span, declared, false, resolver, diagnostics);
}

/// Check one `return` against `declared`. `inferred` adds the hint
/// for a closure that takes its return type from its body.
fn check_return_value(
    value: Option<&mut Expr>,
    span: Span,
    declared: &ResolvedType,
    inferred: bool,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let registry = resolver.registry;
    let declares_unit = is_primitive(declared, registry, "Unit");
    let Some(value) = value else {
        if !declares_unit {
            diagnostics.push(Diagnostic::error(
                format!(
                    "return is missing a value. This function returns `{}`",
                    display_type(declared, registry, DisplayStyle::Source),
                ),
                span,
            ));
        }
        return;
    };
    let actual = value.resolution.clone();
    if !actual.is_resolved() || is_primitive(&actual, registry, "Never") {
        return;
    }
    if declares_unit {
        diagnostics.push(unit_return_value_diagnostic(
            resolver.in_script_body,
            span,
            value.span,
        ));
        return;
    }
    if let Some(mismatch) = check_compatible_stamping(value, &actual, declared, registry) {
        let message = mismatch_message(mismatch, declared, &actual, None, registry);
        let hint = auto_wrap_hint(resolver.error_channel.as_ref(), &actual, registry)
            .or_else(|| inferred.then(|| INFERRED_RETURN_HINT.to_string()));
        diagnostics.push(mismatch_diagnostic(message, hint, value.span));
    }
}

const INFERRED_RETURN_HINT: &str = "a closure takes its return type from its body. To state the \
     type, annotate the binding, as in `name: (A -> B) = fn ...`, or pass a named function with \
     `&name/arity`";

/// Check each `return` of a closure with no declared return type, and
/// give back the return type of its body. That is the type of `tail`,
/// or of the first `return` when the body cannot fall off the end.
pub(super) fn check_inferred_returns(
    body: &mut [Statement],
    tail: Option<ResolvedType>,
    resolver: &Resolver<'_>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ResolvedType> {
    let registry = resolver.registry;
    let reference = match &tail {
        Some(ty) if ty.is_resolved() && !is_primitive(ty, registry, "Never") => ty.clone(),
        _ if body_can_fall_off(body, registry) => return tail,
        _ => {
            let unit = registry.primitive("Unit");
            let mut first = None;
            for_each_return(body, &mut |value, _| {
                let ty = value.map_or_else(|| unit.clone(), |value| value.resolution.clone());
                if first.is_none() && ty.is_resolved() && !is_primitive(&ty, registry, "Never") {
                    first = Some(ty);
                }
            });
            match first {
                Some(ty) => ty,
                None => return tail,
            }
        }
    };
    for_each_return(body, &mut |value, span| {
        check_return_value(value, span, &reference, true, resolver, diagnostics);
    });
    Some(reference)
}

/// Call `visit` on each `return` of `body`, except in a nested closure.
fn for_each_return(body: &mut [Statement], visit: &mut dyn FnMut(Option<&mut Expr>, Span)) {
    walk_body_mut(&mut ReturnSites { visit }, body);
}

struct ReturnSites<'a> {
    visit: &'a mut dyn FnMut(Option<&mut Expr>, Span),
}

impl VisitorMut for ReturnSites<'_> {
    fn visit_statement_mut(&mut self, statement: &mut Statement) {
        if let Statement::Return { value, span } = statement {
            (self.visit)(value.as_mut(), *span);
        }
        walk_statement_mut(self, statement);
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

/// The valued-`return` rejection for Unit-returning bodies. Scripts
/// get their own wording since they have no return channel at all
/// (exit codes go through `Kernel.exit`). In a function the fix
/// deletes everything after the `return` keyword, which `statement`
/// starts with, through the value.
fn unit_return_value_diagnostic(in_script_body: bool, statement: Span, value: Span) -> Diagnostic {
    if in_script_body {
        return Diagnostic::error_with_hint(
            "scripts do not return a value",
            "use `Kernel.exit(code)` to set an exit code, or print the value",
            value,
        );
    }
    let keyword_end = Position {
        offset: statement.start.offset + RETURN_KEYWORD_LEN,
        line: statement.start.line,
        column: statement.start.column + RETURN_KEYWORD_LEN,
    };
    let after_keyword = Span::new(keyword_end, value.end, statement.file);
    Diagnostic::error_with_hint(
        "cannot return a value from a function that returns `Unit`",
        "use a bare `return`",
        value,
    )
    .with_fix("Drop the return value", vec![Edit::delete(after_keyword)])
}

/// Byte and column length of the `return` keyword.
const RETURN_KEYWORD_LEN: u32 = "return".len() as u32;

/// Render a return-position [`Mismatch`] into its message. `owner`
/// is the function name for the trailing-expression check, `None`
/// for an explicit `return` (which may sit inside an anonymous
/// closure).
fn mismatch_message(
    mismatch: Mismatch,
    declared: &ResolvedType,
    actual: &ResolvedType,
    owner: Option<&str>,
    registry: &GlobalRegistry,
) -> String {
    match mismatch {
        Mismatch::OutOfRange {
            rendered_value,
            width,
        } => {
            let target = match owner {
                Some(name) => format!("`{name}`'s declared return type"),
                None => "the declared return type".to_string(),
            };
            format!(
                "return value `{rendered_value}` does not fit {target} `{}` (range {})",
                width.label(),
                width.range_label(),
            )
        }
        Mismatch::Incompatible => format!(
            "return type mismatch{}. Expected `{}`, found `{}`",
            owner_site(owner),
            display_type(declared, registry, DisplayStyle::Source),
            display_type(actual, registry, DisplayStyle::Source),
        ),
    }
}

/// The part of a return mismatch message that names the function.
/// Empty for a closure and for an explicit `return`, which have no
/// name to show.
fn owner_site(owner: Option<&str>) -> String {
    owner.map_or_else(String::new, |name| format!(" on `{name}`"))
}

/// Assemble the mismatch diagnostic, attaching the
/// [`auto_wrap_hint`] when present.
fn mismatch_diagnostic(message: String, hint: Option<String>, span: Span) -> Diagnostic {
    match hint {
        Some(hint) => Diagnostic::error_with_hint(message, hint, span),
        None => Diagnostic::error(message, span),
    }
}

fn statement_span(statement: &Statement) -> Span {
    match statement {
        Statement::Assignment { span, .. }
        | Statement::Break { span }
        | Statement::CompoundAssign { span, .. }
        | Statement::Destructure { span, .. }
        | Statement::Return { span, .. } => *span,
        Statement::Expr(expr) => expr.span,
    }
}
