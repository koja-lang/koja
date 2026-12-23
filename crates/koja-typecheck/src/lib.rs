//! Sealed-AST typechecker for the [`COMPILER-NORTHSTAR.md`] pipeline.
//!
//! [`COMPILER-NORTHSTAR.md`]: ../../design/COMPILER-NORTHSTAR.md
//!
//! Single public entry point: [`check_program`], or
//! [`check_program_with`] when the caller has [`CheckOptions`] from
//! a project manifest. It runs every sub-pass internally and returns
//! a sealed [`CheckedProgram`] on success or a [`CheckFailure`] on
//! failure. Diagnostics flow through the shared
//! `koja_ast::ast::Diagnostic` vocabulary. Seal violations panic
//! (compiler bugs, not user errors).
//!
//! Project-mode files keep their function items on `File.items`.
//! Script-mode files keep their top-level statements on `File.body`.
//! Both shapes share the same sub-passes. There is no synthetic
//! `def main` wrapper.
//!
//! # Module layout
//!
//! - [`error`]: user-actionable failure type ([`CheckFailure`]).
//! - [`pipeline`]: ordered synthesis, binding, checking, and sealing.
//! - [`program`]: public entry point and program-level types.
//! - [`registry`]: [`GlobalRegistry`] of decls + diagnostic-friendly
//!   [`format_registry`] rendering.

mod error;
mod pipeline;
mod program;
mod registry;

pub use error::CheckFailure;
pub use koja_ast::coercion::{LiteralCoercion, NumericLiteralWidth};
pub use pipeline::{Substitution, peel_alias, recursive_alias, substitute};
pub use program::{
    CheckOptions, CheckedPackage, CheckedProgram, check_program, check_program_with,
};
pub use registry::{
    BoundOverlay, BuiltinDefinition, BuiltinShape, Candidate, CandidateDetail, CandidateKind,
    Conformance, ConformanceScope, ConstantDefinition, Dispatch, DisplayStyle, EnumDefinition,
    ExperimentalTag, FunctionDefinition, FunctionOrigin, FunctionSignature, GlobalKind,
    GlobalRegistry, KEYWORDS, ProtocolDefinition, RegistryEntry, ResolvedEnumVariant,
    ResolvedParam, ResolvedProtocolBound, ResolvedProtocolMethod, ResolvedStructField,
    ResolvedVariantData, StructDefinition, TypeAliasDefinition, VisibilityScope, display_type,
    format_registry,
};
