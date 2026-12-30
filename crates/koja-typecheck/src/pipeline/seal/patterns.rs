//! Pattern-shape seal checks. Supported patterns are leaves
//! (wildcards, literals, bindings, which must carry a stamped
//! `LocalId`) plus the structural shapes resolve admits
//! (`EnumUnit` / `EnumTuple` / `EnumStruct` / `Or` / `Struct`), and
//! the `UnionMember` wrapper that resolve puts around one of them.
//! Every other shape is a feature-gap diagnostic in resolve and
//! never reaches seal on the success path.

use koja_ast::ast::{BinarySegment, ExprKind, Name, Pattern};
use koja_ast::identifier::Resolution;
use koja_ast::labels::{pattern_kind_label, pattern_span};
use koja_ast::span::Span;

use super::{SealMode, seal_panic, seal_resolved_type, seal_type_expr, seal_type_path};

pub(super) fn seal_pattern(pattern: &Pattern, mode: SealMode) {
    match pattern {
        Pattern::Binding {
            local_id,
            name,
            span,
        } => {
            if local_id.is_none() {
                seal_panic(
                    &format!(
                        "match binding `{name}` carries no LocalId; resolver should have \
                         stamped it on the success path",
                    ),
                    *span,
                );
            }
        }
        Pattern::EnumStruct {
            fields,
            type_path,
            type_resolution,
            variant,
            span,
        } => {
            seal_enum_path(type_path, *type_resolution, variant, *span);
            for field in fields {
                seal_pattern(&field.pattern, mode);
            }
        }
        Pattern::EnumTuple {
            elements,
            type_path,
            type_resolution,
            variant,
            span,
        } => {
            seal_enum_path(type_path, *type_resolution, variant, *span);
            for element in elements {
                seal_pattern(element, mode);
            }
        }
        Pattern::EnumUnit {
            type_path,
            type_resolution,
            variant,
            span,
        } => seal_enum_path(type_path, *type_resolution, variant, *span),
        Pattern::Literal { .. } | Pattern::Wildcard { .. } => {}
        Pattern::Or { patterns, span } => {
            if patterns.is_empty() {
                seal_panic("or-pattern carries no alternatives", *span);
            }
            for alternative in patterns {
                seal_pattern(alternative, mode);
            }
        }
        Pattern::Struct {
            fields,
            type_path,
            type_resolution,
            span,
        } => {
            if type_path.is_empty() {
                seal_panic("struct pattern carries an empty type path", *span);
            }
            seal_type_path(type_path, *type_resolution, *span);
            for field in fields {
                seal_pattern(&field.pattern, mode);
            }
        }
        Pattern::Binary { segments, .. } => {
            for segment in segments {
                seal_binary_segment(segment);
            }
        }
        Pattern::Tuple { elements, .. } => {
            for element in elements {
                seal_pattern(element, mode);
            }
        }
        Pattern::TypedBinding {
            local_id,
            name,
            resolved_type,
            type_expr,
            span,
            ..
        } => {
            seal_type_expr(type_expr);
            if local_id.is_none() {
                seal_panic(
                    &format!(
                        "typed-binding pattern `{name}` carries no LocalId; resolver should \
                         have stamped it on the success path",
                    ),
                    *span,
                );
            }
            let Some(resolved_type) = resolved_type else {
                seal_panic(
                    &format!(
                        "typed-binding pattern `{name}` carries no resolved_type; resolver \
                         should have stamped it on the success path",
                    ),
                    *span,
                );
            };
            seal_resolved_type(resolved_type, mode, *span);
        }
        Pattern::UnionMember {
            member_type,
            pattern,
            span,
        } => {
            seal_resolved_type(member_type, mode, *span);
            seal_pattern(pattern, mode);
        }
        other => seal_panic(
            &format!(
                "typecheck seal does not yet recognize pattern kind `{}`",
                pattern_kind_label(other),
            ),
            pattern_span(other),
        ),
    }
}

/// Binary-pattern segments come in three shapes after resolve:
/// literals (int / negated int / string), the discard wildcard
/// `_`, and identifier bindings, the last of which must carry a
/// `Resolution::Local` on the value expression (the resolver
/// stamps the local id in place of the parser's default
/// `Resolution::Unresolved`). Everything else is unreachable here
/// because the resolver diagnoses unsupported shapes.
fn seal_binary_segment(segment: &BinarySegment) {
    if let ExprKind::Ident { name, resolution } = &segment.value.kind
        && name != "_"
        && !matches!(resolution, Resolution::Local(_))
    {
        seal_panic(
            &format!(
                "binary pattern binding `{name}` carries no LocalId; resolver should \
                 have stamped it on the success path",
            ),
            segment.span,
        );
    }
}

fn seal_enum_path(type_path: &[Name], type_resolution: Resolution, variant: &Name, span: Span) {
    if type_path.is_empty() {
        seal_panic(
            &format!("enum pattern `{variant}` carries an empty type path"),
            span,
        );
    }
    if variant.text.is_empty() {
        seal_panic("enum pattern carries an empty variant name", span);
    }
    seal_type_path(type_path, type_resolution, span);
}
