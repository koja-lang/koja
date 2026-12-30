//! The Koja abstract syntax tree.
//!
//! A single source file parses into a [`File`], which contains a list of
//! top-level [`Item`]s (functions, structs, enums, imports, constants, impls).
//! Functions hold a body of [`Statement`]s, which in turn contain [`Expr`]
//! nodes. [`Pattern`]s appear in `match` arms, `for` loops, and destructuring
//! assignments.

use std::path::{Path, PathBuf};

use crate::coercion::{Coercion, LiteralCoercion};
use crate::identifier::{LocalId, Resolution, ResolvedType};
use crate::span::Span;

// Semantic enums

/// Visibility marker on top-level declarations. `Public` is the
/// default and `Private` comes from the `priv` keyword. Every
/// top-level decl kind (function, struct, enum, constant, type alias,
/// protocol) accepts `priv`, which makes it **package-private**.
/// Package-private means usable from any file in the same package,
/// rejected from other packages. The one exception is a `priv def`
/// declared inside a `struct` / `enum` / `impl` body, which is
/// **type-private**. Type-private means callable from any other method
/// on that same target type, rejected everywhere else.
///
/// Typecheck enforces both via its internal `VisibilityScope` projection.
///
/// ```koja
/// def public_function         # Visibility::Public (the default)
///   ...
/// end
///
/// priv def internal_helper    # Visibility::Private
///   ...
/// end
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Usable from anywhere the declaration can be named.
    Public,
    /// Usable only from within the declaration's scope (its package,
    /// or its target type for methods).
    Private,
}

// Top level

/// An identifier token with its text and span, so a diagnostic, an
/// editor selection, or a rename can point at the name alone.
/// Declarations and references both use it. The owning node's `span`
/// covers the whole node. Synthesized nodes carry a synthetic span
/// here.
///
/// Equality and hashing compare the text only, so a declaration and a
/// reference to it compare equal. Compare `span` directly when the
/// position matters.
#[derive(Debug, Clone)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Name {}

impl std::hash::Hash for Name {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl Name {
    pub fn new(text: impl Into<String>, span: Span) -> Self {
        Self {
            text: text.into(),
            span,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

/// The texts of a declaration path, for building an `Identifier` or
/// joining with `.`.
pub fn name_texts(names: &[Name]) -> Vec<String> {
    names.iter().map(|name| name.text.clone()).collect()
}

/// The dotted text of a path, such as `Process.ExitSignal`.
pub fn path_text(names: &[Name]) -> String {
    let mut out = String::new();
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            out.push('.');
        }
        out.push_str(&name.text);
    }
    out
}

/// The value attached to an annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnotationValue {
    /// A string value: `@doc "text"` or a triple-quoted multiline payload.
    String(String),
    /// An explicit false: `@doc false`, which suppresses documentation.
    False,
}

/// A metadata annotation such as `@doc` or `@extern`.
///
/// The struct is the verbatim source-shape (raw `name` + optional
/// `value`). Semantic classification flows through [`Annotation::kind`],
/// which folds the recognized vocabulary into the structured
/// [`AnnotationKind`] enum. Tools that only care about source shape
/// (formatter, doc extractor) keep reading `name`/`value` directly.
/// Anything that wants exhaustive case analysis reaches for
/// [`Annotation::kind`].
#[derive(Debug, Clone)]
pub struct Annotation {
    pub name: String,
    pub value: Option<AnnotationValue>,
    pub span: Span,
}

/// Payload variants for a well-formed `@doc` annotation. Mirrors the
/// two source shapes that have semantic meaning today. Bare `@doc`
/// (no value) is **not** a `DocAttr`. It falls through to
/// [`AnnotationKind::Unknown`] because no consumer treats it as
/// documentation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocAttr {
    /// `@doc "text"`: the docstring payload tools render in
    /// `koja-doc` / LSP hovers.
    Text(String),
    /// `@doc false`: explicit "do not document this declaration"
    /// marker. Used by `koja-doc` to elide the decl from generated
    /// output.
    Suppressed,
}

/// Structured classification of an [`Annotation`], borrowed from the
/// underlying `name` and `value` fields so call sites pay no
/// allocation cost for inspecting an annotation's kind.
///
/// Every variant matches a single source-shape recognized somewhere
/// in the compiler. Malformed shapes (e.g. `@extern false`,
/// `@link 42`, bare `@intrinsic "foo"`) and unrecognized names
/// (anything not in the known vocabulary) fall through to
/// [`Self::Unknown`], which preserves the raw `name` and `value`
/// borrow so downstream tooling can still inspect them.
///
/// Adding a new annotation to the language: add a variant here, add
/// a match arm in [`Annotation::kind`], add a unit test for the
/// shape and the malformed fall-through cases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnotationKind<'a> {
    /// `@deprecated "message"`. The message is required. Bare
    /// `@deprecated` lands in [`Self::Unknown`] and typecheck
    /// rejects it.
    Deprecated { message: &'a str },
    /// `@doc "text"` or `@doc false`. Bare `@doc` is excluded. It
    /// has no consumer in the codebase and lands in
    /// [`Self::Unknown`].
    Doc(DocAttr),
    /// `@experimental` or `@experimental "message"`. The message is
    /// optional. `@experimental false` lands in [`Self::Unknown`] and
    /// typecheck rejects it.
    Experimental { message: Option<&'a str> },
    /// `@extern "C"` (today's only valid ABI). Future ABIs would
    /// surface here under different `abi` strings, and the typecheck
    /// layer is responsible for restricting which ABIs are
    /// admissible.
    Extern { abi: &'a str },
    /// `@intrinsic`: compiler-emitted body, no source body, no FFI
    /// symbol. Carries no payload.
    Intrinsic,
    /// `@link "lib"` or `@link "lib:sym"`. `lib` is the bare library
    /// name (`-l<lib>` at link time), and `name` is an optional C symbol
    /// override taken from the `lib:sym` shape.
    Link {
        lib: Option<&'a str>,
        name: Option<&'a str>,
    },
    /// Anything else: unrecognized name, malformed value shape, or
    /// any annotation the compiler hasn't been taught about. Carries
    /// the raw `name` + `value` borrow so unrecognized-annotation
    /// diagnostics (a future slice) can render the original source.
    Unknown {
        name: &'a str,
        value: Option<&'a AnnotationValue>,
    },
}

impl Annotation {
    /// Classify this annotation against the compiler's known
    /// vocabulary. Pure function of `self.name` and `self.value`
    /// that runs in O(1) over a small fixed match. See
    /// [`AnnotationKind`] for the variant set and the "malformed
    /// shapes fall through to `Unknown`" contract.
    pub fn kind(&self) -> AnnotationKind<'_> {
        match self.name.as_str() {
            "deprecated" => match &self.value {
                Some(AnnotationValue::String(message)) => AnnotationKind::Deprecated { message },
                _ => AnnotationKind::Unknown {
                    name: &self.name,
                    value: self.value.as_ref(),
                },
            },
            "doc" => match &self.value {
                Some(AnnotationValue::String(text)) => {
                    AnnotationKind::Doc(DocAttr::Text(text.clone()))
                }
                Some(AnnotationValue::False) => AnnotationKind::Doc(DocAttr::Suppressed),
                None => AnnotationKind::Unknown {
                    name: &self.name,
                    value: self.value.as_ref(),
                },
            },
            "experimental" => match &self.value {
                None => AnnotationKind::Experimental { message: None },
                Some(AnnotationValue::String(message)) => AnnotationKind::Experimental {
                    message: Some(message),
                },
                Some(AnnotationValue::False) => AnnotationKind::Unknown {
                    name: &self.name,
                    value: self.value.as_ref(),
                },
            },
            "extern" => match &self.value {
                Some(AnnotationValue::String(abi)) => AnnotationKind::Extern { abi },
                _ => AnnotationKind::Unknown {
                    name: &self.name,
                    value: self.value.as_ref(),
                },
            },
            "intrinsic" if self.value.is_none() => AnnotationKind::Intrinsic,
            "link" => match &self.value {
                Some(AnnotationValue::String(payload)) => match payload.split_once(':') {
                    Some((lib, name)) => AnnotationKind::Link {
                        lib: Some(lib),
                        name: Some(name),
                    },
                    None => AnnotationKind::Link {
                        lib: Some(payload.as_str()),
                        name: None,
                    },
                },
                _ => AnnotationKind::Unknown {
                    name: &self.name,
                    value: self.value.as_ref(),
                },
            },
            _ => AnnotationKind::Unknown {
                name: &self.name,
                value: self.value.as_ref(),
            },
        }
    }
}

/// Returns `true` when `annotations` contains an `@extern "C"` marker
/// (FFI-linked function with no source body). Thin wrapper over
/// [`Annotation::kind`], kept as a free function so callers can bind
/// against this signature without going through `Annotation::kind`.
pub fn is_extern_c(annotations: &[Annotation]) -> bool {
    annotations
        .iter()
        .any(|a| matches!(a.kind(), AnnotationKind::Extern { abi: "C" }))
}

/// Returns `true` when `annotations` contains an `@intrinsic` marker
/// (compiler-emitted body, no source body, no FFI symbol). Thin
/// wrapper over [`Annotation::kind`], kept as a free function so
/// callers can bind against this signature without going through
/// `Annotation::kind`.
pub fn is_intrinsic(annotations: &[Annotation]) -> bool {
    annotations
        .iter()
        .any(|a| matches!(a.kind(), AnnotationKind::Intrinsic))
}

/// A source comment preserved for formatting and documentation tooling.
#[derive(Debug, Clone)]
pub struct Comment {
    pub text: String,
    pub span: Span,
}

/// A compiler diagnostic emitted during parsing, type checking, or
/// codegen. The owning file is `span.file`, resolved through the
/// compilation's source file table.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    /// A second location that explains the diagnostic, such as the
    /// earlier definition behind `already defined`. Boxed to keep
    /// `Diagnostic` small.
    pub related: Option<Box<Related>>,
    /// A repair the compiler is sure of. Attached only when applying
    /// it leaves the program the author meant, so an editor can offer
    /// it as a one-keystroke fix. Anything less certain stays in
    /// `hint` as prose.
    pub fix: Option<Box<Fix>>,
}

/// A source location with a short label, such as `previous function
/// definition` or `declared here`.
#[derive(Debug, Clone)]
pub struct Related {
    pub message: String,
    pub span: Span,
}

/// A machine-applicable repair for a [`Diagnostic`]. Every edit
/// targets the diagnostic's own file.
#[derive(Debug, Clone)]
pub struct Fix {
    pub edits: Vec<Edit>,
    /// Short imperative label an editor shows, such as `Replace
    /// \`unless\` with \`if not\``.
    pub title: String,
}

/// One text replacement. An empty `replacement` deletes the span and
/// an empty span inserts at its start.
#[derive(Debug, Clone)]
pub struct Edit {
    pub replacement: String,
    pub span: Span,
}

impl Diagnostic {
    /// Build an `Error`-severity diagnostic with no hint.
    pub fn error(message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Error,
            message: message.into(),
            hint: None,
            span,
            related: None,
            fix: None,
        }
    }

    /// Build an `Error`-severity diagnostic carrying a hint.
    pub fn error_with_hint(
        message: impl Into<String>,
        hint: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            severity: Severity::Error,
            message: message.into(),
            hint: Some(hint.into()),
            span,
            related: None,
            fix: None,
        }
    }

    /// Build a `Warning`-severity diagnostic with no hint.
    pub fn warning(message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Warning,
            message: message.into(),
            hint: None,
            span,
            related: None,
            fix: None,
        }
    }

    /// Build a `Warning`-severity diagnostic carrying a hint.
    pub fn warning_with_hint(
        message: impl Into<String>,
        hint: impl Into<String>,
        span: Span,
    ) -> Self {
        Self {
            severity: Severity::Warning,
            message: message.into(),
            hint: Some(hint.into()),
            span,
            related: None,
            fix: None,
        }
    }

    /// Attach a second location. See [`Related`].
    pub fn with_related(mut self, message: impl Into<String>, span: Span) -> Self {
        self.related = Some(Box::new(Related {
            message: message.into(),
            span,
        }));
        self
    }

    /// Attach a repair. See [`Fix`].
    pub fn with_fix(mut self, title: impl Into<String>, edits: Vec<Edit>) -> Self {
        self.fix = Some(Box::new(Fix {
            edits,
            title: title.into(),
        }));
        self
    }
}

impl Fix {
    /// `source` with every edit applied. Edits are applied from the
    /// end of the file backward so earlier offsets stay valid.
    pub fn apply(&self, source: &str) -> String {
        let mut edits: Vec<&Edit> = self.edits.iter().collect();
        edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.start.offset));
        let mut text = source.to_string();
        for edit in edits {
            let start = edit.span.start.offset as usize;
            let end = edit.span.end.offset as usize;
            text.replace_range(start..end, &edit.replacement);
        }
        text
    }
}

impl Edit {
    /// Replace the text under `span` with `replacement`.
    pub fn replace(span: Span, replacement: impl Into<String>) -> Self {
        Self {
            replacement: replacement.into(),
            span,
        }
    }

    /// Delete the text under `span`.
    pub fn delete(span: Span) -> Self {
        Self::replace(span, "")
    }
}

/// A top-level declaration within a file.
// `Constant` dominates the discriminant size because it embeds an `Expr`
// for its RHS. Boxing it would ripple through every crate that matches
// `Item::Constant(_)` without a corresponding simplicity win -- these
// are transient AST nodes, not hot-path runtime values.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone)]
pub enum Item {
    Alias(AliasDecl),
    Builtin(BuiltinDecl),
    Constant(Constant),
    Enum(EnumDecl),
    Extend(ExtendBlock),
    Function(Function),
    Impl(ImplBlock),
    Protocol(ProtocolDecl),
    Struct(StructDecl),
    Test(TestDecl),
    TypeAlias(TypeAlias),
}

/// A test declaration, `test "description" ... end`, at the top level
/// or inside a struct body. The body has no parameters, a unit
/// success type, and the error channel `Test.Failure`. Typecheck
/// desugars it to a synthesized [`Function`] when the `Test` package
/// is linked and drops it otherwise, so a build never sees one.
#[derive(Debug, Clone)]
pub struct TestDecl {
    pub body: Vec<Statement>,
    /// The plain string after `test`. Two tests may share one.
    pub description: String,
    pub span: Span,
}

/// The root AST node representing a single Koja source file.
///
/// `package` is the post-parse identity that flows downstream through
/// typecheck and codegen. It's set by `koja_parser::parse_file` from
/// the originating `SourceFile.package`. Callers that go through the
/// bare-string `koja_parser::parse` entry point (REPL, formatter,
/// proptests) leave it `String::new()` -- those paths never reach the
/// package-scoped passes that read it.
///
/// `body` is `Some(_)` only when the source was parsed in
/// `ParseMode::Script` -- it carries top-level statements (e.g. the
/// REPL's accumulated input). The pipeline keeps `body`
/// populated through typecheck and seal, and downstream lowering
/// (`koja-ir::lower_script`) consumes it directly. Project-mode
/// (`ParseMode::File`) sources leave `body` as `None` and put their
/// work in `items`.
#[derive(Debug, Clone)]
pub struct File {
    pub body: Option<Vec<Statement>>,
    pub comments: Vec<Comment>,
    pub items: Vec<Item>,
    pub package: String,
    pub path: Option<PathBuf>,
    pub span: Span,
}

/// The severity level of a compiler diagnostic.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

// Declarations

/// A generic type parameter with optional protocol bounds.
///
/// ```koja
/// def format<T: Debug>(item: T)          # bounded
/// def identity<T>(item: T) -> T          # unbounded
/// def dedup<T: Equality & Hash>(items: List<T>)  # multiple bounds
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct TypeParam {
    pub name: Name,
    pub bounds: Vec<TypeExpr>,
    pub span: Span,
}

/// A constant, `const NAME = expr` or `const NAME: Type = expr`, at
/// the package level or nested under a type.
#[derive(Debug, Clone)]
pub struct Constant {
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    /// The declared path. One segment for a package constant
    /// (`const MAX = 10`), more for a constant nested under a type
    /// (`const Duration.ZERO = ...`, or `const ZERO` inside the
    /// owner's body, which desugar hoists to the qualified form).
    pub path: Vec<Name>,
    pub type_annotation: Option<TypeExpr>,
    pub value: Expr,
    pub span: Span,
}

impl Constant {
    /// The constant's own (leaf) name, the last path segment.
    pub fn name(&self) -> &Name {
        self.path.last().expect("constant path is non-empty")
    }

    /// The owning type path for a nested constant (everything before
    /// the leaf), empty for a package constant.
    pub fn owner_path(&self) -> &[Name] {
        &self.path[..self.path.len() - 1]
    }
}

/// An enum declaration: `enum Color ... end`.
///
/// `path` is the full lexical name: `["Color"]` for a top-level enum,
/// `["Process", "ExitReason"]` for a nested one. The leaf is the
/// enum's own name ([`Self::name`]), and the preceding segments are the
/// owning type path ([`Self::owner_path`]).
#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub path: Vec<Name>,
    pub type_params: Vec<TypeParam>,
    /// Protocols from the conformance header: `enum Color: Display`.
    /// The body's functions satisfy each listed protocol.
    pub conformances: Vec<TypeExpr>,
    pub variants: Vec<EnumVariant>,
    pub functions: Vec<Function>,
    /// Nested declarations, only `Item::Struct`, `Item::Enum`,
    /// `Item::Protocol`, and `Item::Constant`.
    pub nested: Vec<Item>,
    pub span: Span,
    /// `test "..."` blocks declared in the body.
    pub tests: Vec<TestDecl>,
}

impl EnumDecl {
    /// The enum's own (leaf) name, the last path segment.
    pub fn name(&self) -> &Name {
        self.path.last().expect("enum path is non-empty")
    }

    /// The owning type path for a nested enum (everything before the
    /// leaf), empty for a top-level enum.
    pub fn owner_path(&self) -> &[Name] {
        &self.path[..self.path.len() - 1]
    }
}

/// A single variant within an enum declaration.
#[derive(Debug, Clone)]
pub struct EnumVariant {
    pub name: Name,
    pub data: EnumVariantData,
    pub span: Span,
}

/// The data shape of an enum variant.
#[derive(Debug, Clone)]
pub enum EnumVariantData {
    /// A unit variant carrying no data: `None`.
    Unit,
    /// A tuple variant: `Some(Int)`.
    Tuple(Vec<TypeExpr>),
    /// A struct variant with named fields: `Move { x: Int, y: Int }`.
    Struct(Vec<StructField>),
}

/// A function declaration: `def name(params) -> ReturnType ... end`.
/// `body` is `None` for extern declarations (`@extern "C"`) that have no body.
/// `error_type` is `Some` for the fallible spelling `-> T ! E`, which is
/// notation for `-> Result<T, E>` plus Ok-wrapping of success returns.
#[derive(Debug, Clone)]
pub struct Function {
    pub annotations: Vec<Annotation>,
    pub origin: FunctionOrigin,
    pub visibility: Visibility,
    pub name: Name,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub error_type: Option<TypeExpr>,
    pub body: Option<Vec<Statement>>,
    pub span: Span,
}

/// Whether a function came from source, default-parameter
/// normalization, or a desugared `test` block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionOrigin {
    DefaultAdapter { canonical_arity: usize },
    Explicit,
    Test,
}

/// The function name a `test` block desugars to,
/// `__<file path>_<line>`. The path is the one the file was loaded
/// with, less its extension. `__` replaces each path separator, and
/// `_` replaces each other character that an identifier cannot hold.
/// The leading `__` marks the name as one the compiler made, and it
/// keeps the name an identifier when the path is absent or starts
/// with a digit. The directories keep top-level tests in
/// two files of one package from colliding on a line number, also
/// when the files share a stem, as `request/parser_test.koja` and
/// `response/parser_test.koja` do. Typecheck and test discovery both
/// call this so the harness names match.
pub fn synthesized_test_name(path: Option<&Path>, line: u32) -> String {
    let path = path.map(|path| path.with_extension("")).unwrap_or_default();
    let mut key = String::new();
    for c in path.to_string_lossy().chars() {
        match c {
            c if std::path::is_separator(c) => key.push_str("__"),
            c if c.is_ascii_alphanumeric() => key.push(c),
            _ => key.push('_'),
        }
    }
    format!("__{key}_{line}")
}

/// An `impl Protocol for Type` block. Inherent methods live in
/// [`ExtendBlock`], and bare `impl Type` is a parse error.
/// Compiler-derived impls (auto-derived `Debug` / `Equality`) carry
/// [`Span::synthetic`] spans.
///
/// `target_bounds` holds conditional-conformance bounds written
/// inline on the target's type-param args (`impl Equality for
/// List<T: Equality>`). `target` itself stays a plain [`TypeExpr`]
/// (`List<T>`); the bounds ride alongside as [`TypeParam`]s.
#[derive(Debug, Clone)]
pub struct ImplBlock {
    pub target: TypeExpr,
    pub target_bounds: Vec<TypeParam>,
    pub trait_expr: TypeExpr,
    pub members: Vec<ImplMember>,
    pub span: Span,
    /// `test "..."` blocks declared in the body. They become methods
    /// on `target`.
    pub tests: Vec<TestDecl>,
}

/// An `extend Type` block: attaches inherent methods (and type
/// aliases) to `target`. Methods are ambient, and duplicate method
/// names across `extend` blocks targeting the same type are a hard
/// compile error.
#[derive(Debug, Clone)]
pub struct ExtendBlock {
    pub target: TypeExpr,
    pub members: Vec<ImplMember>,
    pub span: Span,
    /// `test "..."` blocks declared in the body. They become methods
    /// on `target`.
    pub tests: Vec<TestDecl>,
}

/// A member within an `impl` or `extend` block.
#[derive(Debug, Clone)]
pub enum ImplMember {
    Function(Function),
    TypeAlias(TypeAlias),
}

/// A protocol declaration: `protocol Display ... end`.
///
/// `path` is `["Display"]` for a top-level protocol and
/// `["Date", "Format"]` for one nested under a type, whether it was
/// declared in the owner's body or as `protocol Date.Format` at the
/// top level. The leaf is the protocol's own name.
#[derive(Debug, Clone)]
pub struct ProtocolDecl {
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub path: Vec<Name>,
    pub type_params: Vec<TypeParam>,
    pub methods: Vec<ProtocolMethod>,
    pub span: Span,
}

impl ProtocolDecl {
    /// The protocol's own (leaf) name, the last path segment.
    pub fn name(&self) -> &Name {
        self.path.last().expect("protocol path is non-empty")
    }

    /// The owning type path for a nested protocol (everything before
    /// the leaf), empty for a top-level protocol.
    pub fn owner_path(&self) -> &[Name] {
        &self.path[..self.path.len() - 1]
    }
}

/// A method within a protocol declaration.
/// If `body` is `None`, the method is required (implementors must provide it).
/// If `body` is `Some`, it serves as the default implementation.
#[derive(Debug, Clone)]
pub struct ProtocolMethod {
    pub annotations: Vec<Annotation>,
    pub origin: FunctionOrigin,
    pub name: Name,
    pub type_params: Vec<TypeParam>,
    pub params: Vec<Param>,
    pub return_type: Option<TypeExpr>,
    pub error_type: Option<TypeExpr>,
    pub body: Option<Vec<Statement>>,
    pub span: Span,
}

/// A function parameter: either a `self` receiver or a named parameter.
///
/// Both variants carry a `local_id: Option<LocalId>` slot the parser
/// leaves as `None`. Typecheck's `resolve_function` stamps it in
/// when the param enters the per-function `LocalScope`. IR lower reads
/// the stamped id (translating to `IRLocalId`) so body references and
/// param-promotion `LocalDecl`/`LocalWrite`s share the same handle
/// without crate-boundary leakage.
#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Param {
    /// A regular named parameter with an optional default value.
    Regular {
        name: Name,
        type_expr: TypeExpr,
        default: Option<Expr>,
        local_id: Option<LocalId>,
        span: Span,
    },
    /// The `self` receiver.
    Self_ {
        local_id: Option<LocalId>,
        span: Span,
    },
}

/// A struct declaration: `struct Point ... end`.
///
/// `path` is the full lexical name: `["Point"]` for a top-level
/// struct, `["Process", "ExitSignal"]` for a nested one. The leaf is
/// the struct's own name ([`Self::name`]), and the preceding segments
/// are the owning type path ([`Self::owner_path`]).
#[derive(Debug, Clone)]
pub struct StructDecl {
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub path: Vec<Name>,
    pub type_params: Vec<TypeParam>,
    /// Protocols from the conformance header: `struct Foo: Display, Hash`.
    /// The body's functions satisfy each listed protocol.
    pub conformances: Vec<TypeExpr>,
    pub fields: Vec<StructField>,
    pub functions: Vec<Function>,
    /// Nested declarations, only `Item::Struct`, `Item::Enum`,
    /// `Item::Protocol`, and `Item::Constant`.
    pub nested: Vec<Item>,
    pub span: Span,
    /// `test "..."` blocks declared in the body. The struct is their
    /// suite.
    pub tests: Vec<TestDecl>,
}

impl StructDecl {
    /// The struct's own (leaf) name, the last path segment.
    pub fn name(&self) -> &Name {
        self.path.last().expect("struct path is non-empty")
    }

    /// The owning type path for a nested struct (everything before the
    /// leaf), empty for a top-level struct.
    pub fn owner_path(&self) -> &[Name] {
        &self.path[..self.path.len() - 1]
    }
}

/// A builtin type declaration, `builtin String ... end`.
///
/// Declares a compiler-owned type. The body admits functions and
/// `test` blocks, so fields and nested types are syntactically
/// unwritable.
#[derive(Debug, Clone)]
pub struct BuiltinDecl {
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub path: Vec<Name>,
    pub type_params: Vec<TypeParam>,
    pub functions: Vec<Function>,
    /// Nested declarations, only `Item::Constant`. A builtin body
    /// cannot own types or protocols.
    pub nested: Vec<Item>,
    pub span: Span,
    /// `test "..."` blocks declared in the body.
    pub tests: Vec<TestDecl>,
}

impl BuiltinDecl {
    /// The builtin's own (leaf) name, the last path segment.
    pub fn name(&self) -> &Name {
        self.path.last().expect("builtin path is non-empty")
    }
}

/// A single field within a struct declaration.
#[derive(Debug, Clone)]
pub struct StructField {
    pub name: Name,
    pub type_expr: TypeExpr,
    pub default: Option<Expr>,
    pub span: Span,
}

/// A file-private alias for a package-qualified type: `alias json.Decoder`
/// or `alias json.Decoder as JSONDecoder`.
#[derive(Debug, Clone)]
pub struct AliasDecl {
    pub path: Vec<Name>,
    pub local_name: Name,
    pub span: Span,
}

/// A type alias within an `impl` block: `type Name = TypeExpr`.
#[derive(Debug, Clone)]
pub struct TypeAlias {
    pub annotations: Vec<Annotation>,
    pub visibility: Visibility,
    pub name: Name,
    pub type_expr: TypeExpr,
    pub span: Span,
}

// Type expressions

/// A type annotation in source code (e.g., `Int`, `List<String>`).
#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    /// A simple named type: `Int`, `String`, `MyStruct`.
    ///
    /// `resolution` is [`Resolution::Unresolved`] after parse. Typecheck
    /// stamps the head of `path` with the registry entry or type
    /// parameter it names, and consumers read the stamp instead of
    /// looking the path up again.
    Named {
        path: Vec<Name>,
        resolution: Resolution,
        span: Span,
    },
    /// A generic type with type arguments: `List<Int>`, `Map<String, Int>`.
    ///
    /// `resolution` stamps the head of `path` as on [`Self::Named`].
    /// Each argument carries its own stamp.
    Generic {
        path: Vec<Name>,
        args: Vec<TypeExpr>,
        resolution: Resolution,
        span: Span,
    },
    /// The unit type: `()`.
    Unit { span: Span },
    /// A function type such as `(Int32, String -> Bool)`. A `! E` after
    /// the return type sets `error_type`, and the type then returns
    /// `Result<T, E>`.
    Function {
        params: Vec<TypeExpr>,
        return_type: Box<TypeExpr>,
        error_type: Option<Box<TypeExpr>>,
        span: Span,
    },
    /// The `Self` type: resolves to the implementing type inside `impl` and
    /// `protocol` blocks.
    Self_ { span: Span },
    /// An anonymous tuple type such as `(Int, String)`, always two or
    /// more elements. `()` is [`Self::Unit`] and `(T)` is grouping.
    Tuple { elements: Vec<TypeExpr>, span: Span },
    /// A union type: `A | B | C`.
    Union { types: Vec<TypeExpr>, span: Span },
}

impl TypeExpr {
    /// Build a [`Self::Named`] with an unresolved stamp.
    pub fn named(path: Vec<Name>, span: Span) -> Self {
        TypeExpr::Named {
            path,
            resolution: Resolution::Unresolved,
            span,
        }
    }

    /// Build a [`Self::Generic`] with an unresolved stamp.
    pub fn generic(path: Vec<Name>, args: Vec<TypeExpr>, span: Span) -> Self {
        TypeExpr::Generic {
            path,
            args,
            resolution: Resolution::Unresolved,
            span,
        }
    }
}

// Statements

/// Compound assignment operators: `+=`, `-=`, `*=`, `/=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompoundOp {
    Add,
    Div,
    Mul,
    Sub,
}

/// A dotted lvalue path used in assignments: `x`, `point.x`, `self.name`.
///
/// `local_id` is `None` after parse and stamped by typecheck-resolve
/// for both single-segment locals (`x`) and multi-segment field
/// writes (`point.x`). The head segment is always a local, and IR
/// lower keys its `LocalRead` / `LocalWrite` instructions on that
/// [`LocalId`].
///
/// `head_resolved_type` is `None` after parse. Typecheck-resolve
/// stamps it with the head local's [`ResolvedType`] on a target that
/// reads its head before it writes. That is a field path
/// (`segments.len() >= 2`) and the target of a compound assignment
/// (`x += 1`). A plain `x = value` reads nothing and keeps `None`.
///
/// IR lower uses the type in two ways. For a field path it walks
/// [`Self::segments`]`[1..]` against the registry from this type to
/// derive each intermediate field's struct-id, field-index, and
/// substituted field type. For a closure body it tells the capture
/// analysis that the head is a read of an outer local.
#[derive(Debug, Clone)]
pub struct LValue {
    pub head_resolved_type: Option<ResolvedType>,
    pub local_id: Option<LocalId>,
    pub segments: Vec<Name>,
    pub span: Span,
}

impl LValue {
    /// True for the bare `_` target. `_ = value` discards the value
    /// and binds nothing, so the target never carries a `LocalId`.
    pub fn is_discard(&self) -> bool {
        matches!(self.segments.as_slice(), [name] if name.text == "_")
    }
}

/// A statement within a function or block body.
#[derive(Debug, Clone)]
pub enum Statement {
    /// A bare expression evaluated for its side effects.
    Expr(Expr),
    /// A variable or field assignment: `x = expr`, `x: Type = expr`,
    /// `point.x = expr`.
    Assignment {
        target: LValue,
        type_annotation: Option<TypeExpr>,
        value: Expr,
        span: Span,
    },
    /// A compound assignment: `x += 1`.
    CompoundAssign {
        target: LValue,
        op: CompoundOp,
        value: Expr,
        span: Span,
    },
    /// An explicit return: `return expr`.
    Return { value: Option<Expr>, span: Span },
    /// A loop break: `break`.
    Break { span: Span },
    /// An irrefutable tuple destructuring assignment such as
    /// `(a, b) = expr`. The pattern is restricted to bindings,
    /// wildcards, and nested tuples. Refutable shapes are rejected
    /// during parse and resolve. Each binding follows assignment
    /// rules. An existing local is rebound, a new name is declared.
    Destructure {
        pattern: Pattern,
        value: Expr,
        span: Span,
    },
}

// Expressions

/// A positional or named argument in a function/method call.
#[derive(Debug, Clone)]
pub struct Arg {
    pub name: Option<String>,
    pub value: Expr,
    pub span: Span,
}

/// Binary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    And,
    Concat,
    Div,
    Eq,
    Gt,
    GtEq,
    Lt,
    LtEq,
    Mod,
    Mul,
    NotEq,
    Or,
    Sub,
}

/// A parameter in a closure expression.
#[derive(Debug, Clone)]
pub enum ClosureParam {
    /// A named parameter with optional type: `x`, `x: Int`.
    /// `local_id` is `None` after parse. Resolve stamps it so IR lower
    /// can reach the same id without re-walking.
    Name {
        local_id: Option<LocalId>,
        name: Name,
        span: Span,
        type_expr: Option<TypeExpr>,
    },
    /// A wildcard parameter with optional type: `_`, `_: Int`.
    /// `local_id` is `None` after parse. Typecheck stamps a nameless
    /// slot id so IR lower can emit the param the same way it emits a
    /// `Name` param, and the body just never reads it.
    Wildcard {
        local_id: Option<LocalId>,
        span: Span,
        type_expr: Option<TypeExpr>,
    },
}

impl ClosureParam {
    /// The type the parameter states, if it states one.
    pub fn type_expr(&self) -> Option<&TypeExpr> {
        match self {
            ClosureParam::Name { type_expr, .. } | ClosureParam::Wildcard { type_expr, .. } => {
                type_expr.as_ref()
            }
        }
    }
}

/// The data payload when constructing an enum variant value.
#[derive(Debug, Clone)]
pub enum EnumConstructionData {
    /// No data: `Color.Red`.
    Unit,
    /// Positional data: `Option.Some(42)`.
    Tuple(Vec<Expr>),
    /// Named fields: `Shape.Rect { width: 10, height: 20 }`.
    Struct(Vec<FieldInit>),
}

/// An expression node in the AST.
///
/// Every expression carries a `span` for source location and a
/// [`ResolvedType`] in `resolution` that the typecheck pass populates
/// with a registry-pointing shape. Seal asserts
/// `resolution.is_resolved()` on every non-excluded node.
///
/// The two coercion slots (`literal_coercion`, `coercion`) carry
/// per-expression coercion annotations stamped by typecheck. See
/// [`crate::coercion`] for the design rationale.
#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    /// Per-expression coercion annotation. Stamped by typecheck at
    /// literal-fit sites (e.g. `5: UInt8`) and read by IR lowering to
    /// mint the matching narrow `Const` opcode. `None` for every
    /// other position. See [`crate::coercion`] for the full design
    /// rationale (annotation vs value-conversion families).
    pub literal_coercion: Option<LiteralCoercion>,
    /// Per-expression value-conversion coercion. Stamped by
    /// typecheck when the expression's value needs runtime work to
    /// flow into its consumer (member->union widening today, future
    /// fn-as-closure, generic phi widening, etc.). Each
    /// [`Coercion`] variant pairs 1:1 with an `IRInstruction::*`
    /// variant the lowerer emits at this exact site. Lives
    /// alongside `literal_coercion` as a parallel coercion family.
    /// See [`crate::coercion`]'s module doc for the full
    /// rationale.
    pub coercion: Option<Coercion>,
    /// Type annotation. Default is [`ResolvedType::Unresolved`],
    /// which also marks a node resolve has not walked yet. Resolve
    /// leaves every node it walks with a type or with
    /// [`ResolvedType::Failed`], and seal asserts
    /// `resolution.is_resolved()` on every non-excluded node.
    pub resolution: ResolvedType,
    pub span: Span,
}

impl Expr {
    /// Convenience constructor that wraps a kind + span with every
    /// annotation slot defaulted (no coercion,
    /// `resolution: Unresolved`).
    pub fn new(kind: ExprKind, span: Span) -> Self {
        Self {
            kind,
            literal_coercion: None,
            coercion: None,
            resolution: ResolvedType::Unresolved,
            span,
        }
    }
}

/// The source text an `assert` failure reports. The parser fills it
/// by slicing the file at the condition's span, because it is the one
/// stage that holds both the AST and the text. Line and column come
/// from the condition's span at typecheck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssertSource {
    /// The condition's source text, `popped == 3`.
    pub expression: String,
    /// The display path of the file, `test/stack_test.koja`.
    pub file: String,
    /// The full line that holds the condition, indentation kept.
    pub source_line: String,
}

/// The specific kind of an expression node.
#[derive(Debug, Clone)]
pub enum ExprKind {
    /// A binary operation: `a + b`, `x * y`.
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    /// A binary/bitstring literal: `<<0xFF, 0x00, length::16>>`.
    BinaryLiteral { segments: Vec<BinarySegment> },
    /// A function call: `f(args)`.
    ///
    /// `type_args` is empty after parse and stamped by typecheck:
    /// for a generic callee `def id<T>(x: T)`, the inferred concrete
    /// type for each declared param lands here in declaration order
    /// so IR lower can spawn the right monomorphization. Non-generic
    /// callees keep it empty.
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
        type_args: Vec<ResolvedType>,
    },
    /// A block closure: `fn (x: Int) -> ... end`.
    Closure {
        params: Vec<ClosureParam>,
        body: Vec<Statement>,
    },
    /// A multi-branch conditional: `cond ... end`.
    Cond {
        arms: Vec<CondArm>,
        else_body: Option<Vec<Statement>>,
    },
    /// An enum variant construction: `Color.Red`, `Option.Some(42)`.
    EnumConstruction {
        type_path: Vec<Name>,
        variant: Name,
        data: EnumConstructionData,
    },
    /// An error return: `fail expr`. Diverges like `return`, sending
    /// the value down the enclosing function's error channel. Only
    /// valid in statement and arm-tail positions. Typecheck desugars
    /// it to `return Result.Err(value)`.
    Fail { value: Box<Expr> },
    /// A field access: `point.x`.
    FieldAccess { receiver: Box<Expr>, field: Name },
    /// A for loop: `for x in items ... end`.
    For {
        pattern: Pattern,
        iterable: Box<Expr>,
        body: Vec<Statement>,
    },
    /// A parenthesized grouping: `(expr)`.
    Group { expr: Box<Expr> },
    /// A test assertion: `assert cond` or `assert cond, message`.
    /// Statement position only, like `fail`. Typecheck desugars it to
    /// an `if not cond ... fail Test.Failure.Assertion(...) end` that
    /// carries the parser-captured source text. The error channel of
    /// the enclosing function must be `Test.Failure`.
    Assert {
        condition: Box<Expr>,
        message: Option<Box<Expr>>,
        source: AssertSource,
    },
    /// A variable reference: `x`, `my_var`.
    Ident {
        name: String,
        resolution: Resolution,
    },
    /// An if/else expression: `if cond ... end`.
    If {
        condition: Box<Expr>,
        then_body: Vec<Statement>,
        else_body: Option<Vec<Statement>>,
    },
    /// A list literal: `[1, 2, 3]`.
    List { elements: Vec<Expr> },
    /// A map literal: `["key": value, ...]` or `[:]` for an empty map.
    Map { entries: Vec<(Expr, Expr)> },
    /// A literal value: `42`, `true`, `"hello"`.
    Literal { value: Literal },
    /// An infinite loop: `loop ... end`.
    Loop { body: Vec<Statement> },
    /// A pattern match expression: `match subject ... end`.
    Match {
        subject: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    /// An explicit named function reference: `&name/2` or `&Type.function/3`.
    ///
    /// `target` is unresolved after parse. Typecheck stamps the selected
    /// declaration when named function reference resolution is implemented.
    NamedFunctionReference {
        path: Vec<Name>,
        arity: usize,
        target: Resolution,
    },
    /// A method or qualified call: `obj.method(args)`, `math.add(1, 2)`.
    /// `type_args` follows the same shape as [`ExprKind::Call`].
    MethodCall {
        receiver: Box<Expr>,
        method: Name,
        args: Vec<Arg>,
        /// Exact function selected by typecheck.
        target: Resolution,
        type_args: Vec<ResolvedType>,
    },
    /// A receive block with match arms and optional timeout:
    /// `receive ... after timeout -> ... end`.
    Receive {
        arms: Vec<MatchArm>,
        after_timeout: Option<Box<Expr>>,
        after_body: Vec<Statement>,
    },
    /// An error handler on one expression, as in
    /// `expr rescue e -> handler end`. `binder` is `None` for `_`.
    /// The handler is a list of statements. It must produce the
    /// subject's `Ok` type or diverge. Typecheck desugars the whole
    /// node to a `match` on the subject.
    Rescue {
        subject: Box<Expr>,
        binder: Option<String>,
        binder_span: Span,
        handler: Vec<Statement>,
    },
    /// A self reference: `self`. `local_id` is `None` after parse and
    /// stamped by typecheck-resolve to the enclosing instance method's
    /// `self` slot. IR lower keys its `LocalRead` on the same id, so
    /// `self.field` and `self` references thread through the same
    /// local-slot vocabulary as body-declared locals.
    Self_ { local_id: Option<LocalId> },
    /// An inline closure: `x -> x * 2`.
    ShortClosure {
        params: Vec<ClosureParam>,
        body: Box<Expr>,
    },
    /// A spawn expression: `spawn expr`.
    Spawn { expr: Box<Expr> },
    /// A string literal, possibly with interpolation: `"hello #{name}"`.
    String {
        parts: Vec<StringPart>,
        multiline: bool,
    },
    /// A struct construction: `Point { x: 1, y: 2 }`.
    StructConstruction {
        type_path: Vec<Name>,
        fields: Vec<FieldInit>,
    },
    /// A ternary expression: `cond ? then_expr : else_expr`.
    Ternary {
        condition: Box<Expr>,
        then_expr: Box<Expr>,
        else_expr: Box<Expr>,
    },
    /// An error propagation: `try expr`. Yields the subject's `Ok`
    /// value or early-returns the `Err` widened into the enclosing
    /// function's error type. Typecheck desugars it to a `match`.
    Try { expr: Box<Expr> },
    /// An anonymous tuple literal such as `(1, "a")`, always two or
    /// more elements. `()` is the unit literal and `(e)` is
    /// [`Self::Group`].
    Tuple { elements: Vec<Expr> },
    /// A unary operation: `-x`, `not flag`.
    Unary { op: UnaryOp, operand: Box<Expr> },
    /// A while loop: `while cond ... end`.
    While {
        condition: Box<Expr>,
        body: Vec<Statement>,
    },
}

/// A named field initializer in a struct or enum struct construction.
#[derive(Debug, Clone)]
pub struct FieldInit {
    pub name: Name,
    pub value: Expr,
    pub span: Span,
}

/// A literal value in source code.
#[derive(Debug, Clone)]
pub enum Literal {
    Bool(bool),
    Float(String),
    Int(String),
    String(String),
    Unit,
}

/// A segment of a string literal, either raw text or an interpolation.
#[derive(Debug, Clone)]
pub enum StringPart {
    /// A raw text fragment within a string.
    Literal { value: String, span: Span },
    /// An interpolated expression: `#{expr}`.
    Interpolation {
        expr: Box<Expr>,
        format: Option<String>,
        span: Span,
    },
}

/// Unary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

// Binary literals

/// Whether a binary segment size is measured in bits (default) or bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryUnit {
    Bit,
    Byte,
}

/// Signedness modifier for a binary segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinarySignedness {
    Signed,
    Unsigned,
}

/// Endianness modifier for a binary segment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryEndianness {
    Big,
    Little,
}

/// A single segment within a `<<...>>` binary literal or pattern.
#[derive(Debug, Clone)]
pub struct BinarySegment {
    pub value: Box<Expr>,
    pub size: Option<Box<Expr>>,
    pub unit: BinaryUnit,
    pub signedness: Option<BinarySignedness>,
    pub endianness: Option<BinaryEndianness>,
    pub type_ann: Option<TypeExpr>,
    pub span: Span,
}

// Arms

/// A single branch in a `cond` expression.
#[derive(Debug, Clone)]
pub struct CondArm {
    pub condition: Expr,
    pub body: Vec<Statement>,
    pub span: Span,
}

/// A single branch in a `match` expression with a pattern and optional guard.
#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Expr>,
    pub body: Vec<Statement>,
    pub span: Span,
}

// Patterns

/// A named field within a struct pattern (either `Pattern::Struct` or
/// `Pattern::EnumStruct`). Form is always `name: pattern` -- there is no
/// shorthand. To bind under the field name, write `name: name`. To ignore,
/// write `name: _` or omit the field entirely (partial coverage).
#[derive(Debug, Clone)]
pub struct FieldPattern {
    pub name: Name,
    pub pattern: Pattern,
    pub span: Span,
}

/// A destructuring pattern used in `match` arms, `for` loops, and assignments.
#[derive(Debug, Clone)]
pub enum Pattern {
    /// A wildcard that matches anything: `_`.
    Wildcard { span: Span },
    /// A literal match: `42`, `true`. `literal_coercion` mirrors
    /// the same field on [`Expr`]: stamped by typecheck when the
    /// pattern's value fits a narrower numeric subject type so the
    /// IR can mint a matching narrow `Const` for the equality
    /// comparison.
    Literal {
        literal_coercion: Option<LiteralCoercion>,
        span: Span,
        value: Literal,
    },
    /// A binary/bitstring pattern: `<<header::8, payload::16 big>>`.
    Binary {
        segments: Vec<BinarySegment>,
        span: Span,
    },
    /// A variable binding: `x`, `name`. `local_id` is `None` after
    /// parse and stamped by typecheck resolve, mirroring the
    /// [`Param::Regular`] / [`ExprKind::Self_`] slot.
    Binding {
        local_id: Option<LocalId>,
        name: Name,
        span: Span,
    },
    /// A unit enum variant: `Color.Red`.
    ///
    /// `type_resolution` is [`Resolution::Unresolved`] after parse.
    /// Typecheck stamps it with the enum entry `type_path` names. The
    /// variant is a member of that entry, so it carries no stamp of
    /// its own. The same field on [`Self::EnumTuple`],
    /// [`Self::EnumStruct`], and [`Self::Struct`] works the same way.
    EnumUnit {
        type_path: Vec<Name>,
        type_resolution: Resolution,
        variant: Name,
        span: Span,
    },
    /// A tuple enum variant: `Option.Some(x)`.
    EnumTuple {
        type_path: Vec<Name>,
        type_resolution: Resolution,
        variant: Name,
        elements: Vec<Pattern>,
        span: Span,
    },
    /// A struct enum variant: `Shape.Rect { width, height }`.
    EnumStruct {
        type_path: Vec<Name>,
        type_resolution: Resolution,
        variant: Name,
        fields: Vec<FieldPattern>,
        span: Span,
    },
    /// Shorthand constructors: `Some(x)`, `Ok(x)`, `Err(x)`.
    Constructor {
        name: Name,
        elements: Vec<Pattern>,
        span: Span,
    },
    /// A plain (non-enum) struct destructuring: `Point{x: 5, y: 2}`.
    /// Field syntax is always `name: pattern` (no shorthand binding).
    /// Unlisted fields are implicit wildcards. Empty `Point{}` is legal
    /// and matches any value of that struct type.
    Struct {
        type_path: Vec<Name>,
        type_resolution: Resolution,
        fields: Vec<FieldPattern>,
        span: Span,
    },
    /// A typed binding: `p: Post`. On a union subject it matches the
    /// members that the type names and binds the narrowed value. On
    /// any other subject the type must be the subject type, and the
    /// pattern binds the whole subject. A `receive` arm uses this
    /// node for its envelope type. `local_id` is `None` after parse
    /// and stamped by typecheck-resolve when the binding enters
    /// scope. The IR-side translator reads it to thread the bound
    /// name through the same `LocalRead` vocabulary as body-declared
    /// locals.
    TypedBinding {
        /// True for `_: Post`. A discard puts no name in the scope,
        /// and `name` holds the `_` that the source has.
        discard: bool,
        local_id: Option<LocalId>,
        name: Name,
        /// Resolved type of the bound value, stamped by typecheck-
        /// resolve when the pattern is admitted in a `match` arm or
        /// a `receive` arm. Lower passes consume this directly so
        /// they do not have to re-walk `type_expr` against the
        /// registry.
        resolved_type: Option<ResolvedType>,
        type_expr: TypeExpr,
        span: Span,
    },
    /// A pattern that matches one member of a union subject, then
    /// matches `pattern` against that member. Only the typecheck
    /// makes this node. Resolve wraps a variant or struct pattern in
    /// it when the subject is a union, so `Parse.BadDigit(pos)` on a
    /// `Net | Parse` subject becomes this node around the variant
    /// pattern. `member_type` is the member that the pattern names,
    /// and `span` is the span of the inner pattern.
    UnionMember {
        member_type: ResolvedType,
        pattern: Box<Pattern>,
        span: Span,
    },
    /// A list pattern: `[head, tail]`.
    List { elements: Vec<Pattern>, span: Span },
    /// An anonymous tuple pattern such as `(a, b)`, always two or
    /// more elements to match the literal and type arity rule.
    Tuple { elements: Vec<Pattern>, span: Span },
    /// An OR pattern: `1 | 2 | 3`.
    Or { patterns: Vec<Pattern>, span: Span },
}

#[cfg(test)]
mod annotation_tests {
    use super::*;

    fn ann(name: &str, value: Option<AnnotationValue>) -> Annotation {
        Annotation {
            name: name.to_string(),
            value,
            span: Span::default(),
        }
    }

    fn str_value(s: &str) -> Option<AnnotationValue> {
        Some(AnnotationValue::String(s.to_string()))
    }

    #[test]
    fn extern_c_classifies_as_extern_with_abi() {
        let a = ann("extern", str_value("C"));
        assert_eq!(a.kind(), AnnotationKind::Extern { abi: "C" });
    }

    #[test]
    fn extern_with_other_abi_carries_through_payload() {
        let a = ann("extern", str_value("rust"));
        assert_eq!(a.kind(), AnnotationKind::Extern { abi: "rust" });
    }

    #[test]
    fn extern_with_false_value_falls_through_to_unknown() {
        let a = ann("extern", Some(AnnotationValue::False));
        assert!(matches!(
            a.kind(),
            AnnotationKind::Unknown {
                name: "extern",
                value: Some(AnnotationValue::False),
            }
        ));
    }

    #[test]
    fn experimental_bare_classifies_without_message() {
        let a = ann("experimental", None);
        assert_eq!(a.kind(), AnnotationKind::Experimental { message: None });
    }

    #[test]
    fn experimental_string_classifies_with_message() {
        let a = ann("experimental", str_value("The shape is not final."));
        assert_eq!(
            a.kind(),
            AnnotationKind::Experimental {
                message: Some("The shape is not final."),
            },
        );
    }

    #[test]
    fn experimental_with_false_value_falls_through_to_unknown() {
        let a = ann("experimental", Some(AnnotationValue::False));
        assert!(matches!(
            a.kind(),
            AnnotationKind::Unknown {
                name: "experimental",
                value: Some(AnnotationValue::False),
            }
        ));
    }

    #[test]
    fn intrinsic_bare_classifies() {
        let a = ann("intrinsic", None);
        assert_eq!(a.kind(), AnnotationKind::Intrinsic);
    }

    #[test]
    fn intrinsic_with_value_falls_through_to_unknown() {
        let a = ann("intrinsic", str_value("foo"));
        assert!(matches!(
            a.kind(),
            AnnotationKind::Unknown {
                name: "intrinsic",
                ..
            }
        ));
    }

    #[test]
    fn link_lib_only_parses_into_lib_field() {
        let a = ann("link", str_value("m"));
        assert_eq!(
            a.kind(),
            AnnotationKind::Link {
                lib: Some("m"),
                name: None,
            },
        );
    }

    #[test]
    fn link_lib_with_symbol_splits_on_first_colon() {
        let a = ann("link", str_value("m:cosf"));
        assert_eq!(
            a.kind(),
            AnnotationKind::Link {
                lib: Some("m"),
                name: Some("cosf"),
            },
        );
    }

    #[test]
    fn link_with_false_value_falls_through_to_unknown() {
        let a = ann("link", Some(AnnotationValue::False));
        assert!(matches!(
            a.kind(),
            AnnotationKind::Unknown { name: "link", .. }
        ));
    }

    #[test]
    fn doc_string_classifies_as_text() {
        let a = ann("doc", str_value("hello"));
        assert_eq!(
            a.kind(),
            AnnotationKind::Doc(DocAttr::Text("hello".to_string())),
        );
    }

    #[test]
    fn doc_false_classifies_as_suppressed() {
        let a = ann("doc", Some(AnnotationValue::False));
        assert_eq!(a.kind(), AnnotationKind::Doc(DocAttr::Suppressed));
    }

    #[test]
    fn bare_doc_falls_through_to_unknown() {
        // Regression test for the deliberate behavior shift away from
        // the legacy `is_doc_annotation`: bare `@doc` is now treated
        // as a malformed annotation rather than a meaningless
        // documentation marker.
        let a = ann("doc", None);
        assert!(matches!(
            a.kind(),
            AnnotationKind::Unknown {
                name: "doc",
                value: None
            }
        ));
    }

    #[test]
    fn unrecognized_name_classifies_as_unknown() {
        let a = ann("custom", str_value("payload"));
        assert!(matches!(
            a.kind(),
            AnnotationKind::Unknown { name: "custom", .. }
        ));
    }

    #[test]
    fn is_extern_c_wrapper_matches_kind() {
        assert!(is_extern_c(&[ann("extern", str_value("C"))]));
        assert!(!is_extern_c(&[ann("extern", str_value("rust"))]));
        assert!(!is_extern_c(&[ann("intrinsic", None)]));
        assert!(!is_extern_c(&[]));
    }

    #[test]
    fn is_intrinsic_wrapper_matches_kind() {
        assert!(is_intrinsic(&[ann("intrinsic", None)]));
        assert!(!is_intrinsic(&[ann("intrinsic", str_value("foo"))]));
        assert!(!is_intrinsic(&[ann("extern", str_value("C"))]));
        assert!(!is_intrinsic(&[]));
    }
}

#[cfg(test)]
mod synthesized_test_name_tests {
    use super::*;

    #[test]
    fn name_holds_the_file_stem_and_the_line() {
        let path = PathBuf::from("stack_test.koja");
        assert_eq!(synthesized_test_name(Some(&path), 12), "__stack_test_12");
    }

    #[test]
    fn files_with_one_stem_in_two_directories_get_different_names() {
        let request = PathBuf::from("test/request/parser_test.koja");
        let response = PathBuf::from("test/response/parser_test.koja");
        assert_eq!(
            synthesized_test_name(Some(&request), 20),
            "__test__request__parser_test_20"
        );
        assert_eq!(
            synthesized_test_name(Some(&response), 20),
            "__test__response__parser_test_20"
        );
    }

    #[test]
    fn a_separator_and_an_underscore_give_different_names() {
        let nested = PathBuf::from("test/a/b_c_test.koja");
        let flat = PathBuf::from("test/a_b/c_test.koja");
        assert_eq!(
            synthesized_test_name(Some(&nested), 3),
            "__test__a__b_c_test_3"
        );
        assert_eq!(
            synthesized_test_name(Some(&flat), 3),
            "__test__a_b__c_test_3"
        );
    }

    #[test]
    fn name_without_a_path_holds_only_the_line() {
        assert_eq!(synthesized_test_name(None, 7), "___7");
    }
}
