//! Collect sub-pass. Register a canonical [`Identifier`] for every
//! globally-named decl. This is pure registration, and signature
//! resolution lives in [`super::lift_signatures`].
//!
//! Path encoding follows the [`Identifier`] convention. Top-level
//! functions register at `path = ["name"]`. Static methods on
//! `Point` (declared inline in the struct body or in an `impl`
//! block) register at `path = ["Point", "name"]`. Both forms
//! produce the same registry entry so call resolution cannot tell
//! them apart.
//!
//! The walk is split into two passes driven by
//! [`super::super::program::check_program`]: pass 1
//! ([`collect_file_decls`]) registers `Item::Function`, `Item::Struct`,
//! `Item::Enum`, `Item::Protocol`, `Item::Constant`, and
//! `Item::TypeAlias` (including each `decl.functions[i]`). Pass 2
//! ([`collect_file_impls`]) registers `Item::Impl`. Each pass runs
//! across every file in every package before the next starts.
//! That makes `impl Foo` order-independent relative to its target,
//! regardless of which file (or which package) declared `Foo`.
//!
//! `alias Pkg.Type` is accepted as a no-op at collect.
//! [`super::aliases::validate_aliases`] runs immediately after to
//! enforce path-len / target-exists / no-shadow rules.

use koja_ast::ast::{
    Annotation, AnnotationKind, BuiltinDecl, Constant, Diagnostic, DocAttr, EnumDecl, ExtendBlock,
    File, Function, ImplBlock, ImplMember, Item, Name, Param, ProtocolDecl, ProtocolMethod,
    StructDecl, TypeAlias, TypeExpr, Visibility, is_intrinsic, name_texts, path_text,
};
use koja_ast::identifier::{GlobalRegistryId, Identifier};
use koja_ast::labels::type_expr_span;
use koja_ast::span::Span;

use crate::pipeline::visibility::check_reference_visibility;
use crate::program::CheckedPackage;
use crate::registry::{
    ClaimOutcome, ExperimentalTag, GlobalKind, GlobalRegistry, InsertOutcome, VisibilityScope,
};

/// Pass 1 of collect. Register every named decl (functions,
/// structs, enums, protocols, constants, type aliases) so that
/// downstream impl blocks have a fully-populated registry to look
/// up against. Skips impl blocks. Pass 2 handles those once every
/// file's types are in the registry.
pub(crate) fn collect_file_decls(
    file: &File,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for item in &file.items {
        match item {
            Item::Builtin(decl) => {
                register_type_decl(decl, package, registry, diagnostics);
            }
            Item::Enum(decl) => {
                register_type_decl(decl, package, registry, diagnostics);
            }
            Item::Function(function) => {
                let identifier = Identifier::single(package, function.name.text.clone());
                register_function_with_identifier(
                    function,
                    identifier,
                    SelfContext::RejectSelf,
                    None,
                    registry,
                    diagnostics,
                );
            }
            Item::Protocol(decl) => {
                register_protocol(decl, package, registry, diagnostics);
            }
            Item::Struct(decl) => {
                register_type_decl(decl, package, registry, diagnostics);
            }
            Item::Impl(_) => {}
            Item::Extend(_) => {}
            Item::Test(_) => {
                unreachable!("desugar turns test blocks into functions or drops them")
            }
            Item::Constant(constant) => {
                register_constant(constant, package, registry, diagnostics);
            }
            // `alias Pkg.Type [as Local]` does not introduce a new
            // global identifier. It binds a file-private local name
            // to an existing one. Validation runs in
            // [`super::aliases::validate_aliases`]. Collect just
            // skips it here.
            Item::Alias(_) => {}
            // `type X = ...` is a package-wide global like a struct or
            // constant. It lives in the registry as a TypeAlias entry
            // so cross-file (same package) and cross-package (`Pkg.X`)
            // lookups go through the same machinery. The RHS
            // `ResolvedType` is stamped later by lift's
            // `lift_type_aliases` pass, after structs/enums/protocols
            // are registered so the RHS can reference them.
            Item::TypeAlias(alias) => {
                register_type_alias(alias, package, registry, diagnostics);
            }
        }
    }
}

/// Validate every nested declaration (`struct A.B … end`,
/// `const A.MAX = …`) once pass 1 has registered all types. A nested
/// item's owner path must
/// name a struct / enum / protocol in the **same package**, and a
/// type nested under an enum must not shadow one of that enum's
/// variants (variants are not registry entries, so the
/// duplicate-identifier check cannot catch this. Every other
/// same-namespace collision falls out of the registry for free).
pub(crate) fn validate_nested_types(
    packages: &[CheckedPackage],
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for pkg in packages {
        let nested = pkg
            .files
            .iter()
            .flat_map(|file| &file.items)
            .filter_map(nested_decl);
        for (what, owner_path, leaf) in nested {
            validate_nested_owner(
                &pkg.package,
                what,
                owner_path,
                leaf,
                packages,
                registry,
                diagnostics,
            );
        }
    }
}

/// The `(what, owner_path, leaf)` of a nested declaration. `what`
/// names its kind in diagnostics. `None` for top-level items and
/// for item kinds that cannot nest.
fn nested_decl(item: &Item) -> Option<(&'static str, &[Name], &Name)> {
    let (what, owner_path, leaf) = match item {
        Item::Constant(decl) => ("constant", decl.owner_path(), decl.name()),
        Item::Enum(decl) => ("type", decl.owner_path(), decl.name()),
        Item::Protocol(decl) => ("protocol", decl.owner_path(), decl.name()),
        Item::Struct(decl) => ("type", decl.owner_path(), decl.name()),
        _ => return None,
    };
    (!owner_path.is_empty()).then_some((what, owner_path, leaf))
}

/// Check one nested declaration against its owner. `what` is the
/// kind label from [`nested_decl`].
fn validate_nested_owner(
    package: &str,
    what: &str,
    owner_path: &[Name],
    leaf: &Name,
    packages: &[CheckedPackage],
    registry: &GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let owner_name = name_texts(owner_path).join(".");
    let owner_identifier = Identifier::new(package, name_texts(owner_path));
    let Some((_, entry)) = registry.lookup(&owner_identifier) else {
        diagnostics.push(Diagnostic::error(
            format!(
                "nested {what} `{leaf}` must be declared under a type in the same \
                 package (`{owner_name}` is not a known type in `{package}`)"
            ),
            leaf.span,
        ));
        return;
    };
    match entry.kind {
        GlobalKind::Builtin(_) | GlobalKind::Protocol(_) | GlobalKind::Struct(_) => {}
        GlobalKind::Enum(_) => {
            if enum_has_variant(packages, package, owner_path, leaf) {
                diagnostics.push(Diagnostic::error(
                    format!("nested {what} `{leaf}` collides with a variant of `{owner_name}`"),
                    leaf.span,
                ));
            }
        }
        _ => diagnostics.push(Diagnostic::error(
            format!(
                "nested {what} `{leaf}` cannot be declared under `{owner_name}` (a {})",
                entry.kind.label(),
            ),
            leaf.span,
        )),
    }
}

/// Whether the enum declared at `(package, owner_path)` has a variant
/// named `name`. Scans the AST because variant data is not stamped into
/// the registry until `lift_signatures`.
fn enum_has_variant(
    packages: &[CheckedPackage],
    package: &str,
    owner_path: &[Name],
    name: &Name,
) -> bool {
    packages
        .iter()
        .filter(|pkg| pkg.package == package)
        .flat_map(|pkg| &pkg.files)
        .flat_map(|file| &file.items)
        .filter_map(|item| match item {
            Item::Enum(decl) if decl.path == owner_path => Some(decl),
            _ => None,
        })
        .any(|decl| {
            decl.variants
                .iter()
                .any(|variant| variant.name.text == name.text)
        })
}

/// Pass 2 of collect. Register every `impl` and `extend` block. Runs after
/// [`collect_file_decls`] on all packages so cross-file/cross-package
/// targets resolve.
pub(crate) fn collect_file_impls(
    file: &File,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for item in &file.items {
        let block = match item {
            Item::Extend(extend_block) => BlockKind::Extend(extend_block),
            Item::Impl(impl_block) => BlockKind::Impl(impl_block),
            _ => continue,
        };
        register_method_block(block, package, registry, diagnostics);
    }
}

/// A method block under registration. `impl P for T` and `extend T`
/// share one registration path and differ only in which target
/// kinds they admit and how their diagnostics read.
#[derive(Clone, Copy)]
enum BlockKind<'a> {
    Extend(&'a ExtendBlock),
    Impl(&'a ImplBlock),
}

impl<'a> BlockKind<'a> {
    /// Whether methods may attach to a target of `kind`. Protocol
    /// targets are admitted under `extend` for static methods only.
    /// Lift diagnoses `self` receivers on them.
    fn admits(self, kind: &GlobalKind) -> bool {
        match kind {
            GlobalKind::Builtin(_) | GlobalKind::Enum(_) | GlobalKind::Struct(_) => true,
            GlobalKind::Protocol(_) => matches!(self, BlockKind::Extend(_)),
            _ => false,
        }
    }

    fn members(self) -> &'a [ImplMember] {
        match self {
            BlockKind::Extend(block) => &block.members,
            BlockKind::Impl(block) => &block.members,
        }
    }

    /// The diagnostic for a target that names no nominal type.
    fn non_nominal_target_message(self) -> &'static str {
        match self {
            BlockKind::Extend(_) => {
                "typecheck does not yet support generic or function `extend` targets"
            }
            BlockKind::Impl(_) => "typecheck does not yet support generic impl targets",
        }
    }

    fn noun(self) -> &'static str {
        match self {
            BlockKind::Extend(_) => "extend",
            BlockKind::Impl(_) => "impl",
        }
    }

    /// The diagnostic for a nominal target whose kind this block
    /// does not admit.
    fn rejected_target_message(self, target: &str, label: &str) -> String {
        match self {
            BlockKind::Extend(_) => format!(
                "`extend` only supports structs, enums, builtins, and protocols \
                 (`{target}` is a {label})"
            ),
            BlockKind::Impl(_) => format!(
                "typecheck only supports `impl` on structs, enums, and builtins \
                 (`{target}` is a {label})"
            ),
        }
    }

    fn target(self) -> &'a TypeExpr {
        match self {
            BlockKind::Extend(block) => &block.target,
            BlockKind::Impl(block) => &block.target,
        }
    }
}

/// Whether the registration site (top-level vs inside a `struct` /
/// `impl` body) accepts a `self` receiver. Lift_signatures carries a
/// richer struct-aware variant. Collect only needs to know "is `self`
/// allowed here?" so a flat enum suffices.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SelfContext {
    AllowSelf,
    RejectSelf,
}

/// Register a function under `identifier`. Shared by all three callers
/// (top-level fns, inline static or instance methods, impl-block
/// static or instance methods) so the duplicate-detection /
/// collision-message / `self`-context paths stay in one place.
///
/// `owner_type` is the registry id of the enclosing `struct` / `enum`
/// for method registrations (any `priv def` declared inside the decl
/// or `impl` body scopes to that type), or `None` for top-level
/// functions (which scope to their package). Together with the
/// function's surface `Visibility` it picks one of the three
/// [`VisibilityScope`] variants. See [`function_visibility_scope`].
fn register_function_with_identifier(
    function: &Function,
    identifier: Identifier,
    self_context: SelfContext,
    owner_type: Option<GlobalRegistryId>,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnose_doc_on_private(
        &function.name,
        "function",
        function.visibility,
        &function.annotations,
        diagnostics,
    );
    if reject_self_param(function, &identifier, self_context, diagnostics) {
        return;
    }
    let tags = stability_tags(&function.annotations, diagnostics);
    let visibility = function_visibility_scope(function.visibility, owner_type);
    let outcome = registry.insert_function(identifier, function, visibility);
    let inserted = fresh_id(outcome, function.name.span);
    record_insert(inserted, tags, registry, diagnostics);
}

/// The id of a fresh registry entry, or the `already defined` error
/// for the duplicate declaration whose name sits at `name_span`. The
/// related location is the earlier declaration's name, so both ends
/// of the collision land on a name token.
fn fresh_id(outcome: InsertOutcome<'_>, name_span: Span) -> Result<GlobalRegistryId, Diagnostic> {
    match outcome {
        InsertOutcome::Fresh(id) => Ok(id),
        InsertOutcome::Collision { existing } => Err(Diagnostic::error(
            format!("`{}` is already defined", existing.identifier),
            name_span,
        )
        .with_related(
            format!("previous {} definition", existing.kind.label()),
            existing.name_span,
        )),
    }
}

/// Map the surface `(Visibility, owner_type)` pair to the
/// typecheck-internal [`VisibilityScope`]. Public functions get the
/// `Public` variant regardless of owner. `priv def` declared inside a
/// type body becomes [`VisibilityScope::TypePrivate`]. A top-level
/// `priv def` becomes [`VisibilityScope::PackagePrivate`]. The owner
/// id is the type the method belongs to, so even an inherent or
/// protocol-impl method on `Foo` carries `Foo`'s id, and cross-impl
/// calls within the same type all share one scope.
fn function_visibility_scope(
    visibility: Visibility,
    owner_type: Option<GlobalRegistryId>,
) -> VisibilityScope {
    match (visibility, owner_type) {
        (Visibility::Public, _) => VisibilityScope::Public,
        (Visibility::Private, Some(owner)) => VisibilityScope::TypePrivate(owner),
        (Visibility::Private, None) => VisibilityScope::PackagePrivate,
    }
}

/// Map the surface `Visibility` of a non-function decl (struct, enum,
/// constant, type alias, protocol) to its [`VisibilityScope`]. These
/// are always top-level, so `priv` means package-private.
fn package_visibility_scope(visibility: Visibility) -> VisibilityScope {
    function_visibility_scope(visibility, None)
}

/// `@doc` on a private declaration is a compile error. Private items
/// never surface in generated docs, so the docstring is dead metadata.
fn diagnose_doc_on_private(
    name: &Name,
    kind_label: &str,
    visibility: Visibility,
    annotations: &[Annotation],
    diagnostics: &mut Vec<Diagnostic>,
) {
    if visibility == Visibility::Public {
        return;
    }
    for annotation in annotations {
        if matches!(annotation.kind(), AnnotationKind::Doc(_)) {
            diagnostics.push(Diagnostic::error_with_hint(
                format!("`@doc` is not valid on private {kind_label} `{name}`"),
                "private declarations never appear in generated docs. Document it with a `#` \
                 comment instead."
                    .to_string(),
                annotation.span,
            ));
        }
    }
}

/// Annotations skipped by the per-decl "unsupported annotation" gap
/// helpers because a dedicated check owns them. `@doc` is checked by
/// [`diagnose_doc_on_private`], `@deprecated` by
/// [`deprecation_message`], and `@experimental` by
/// [`experimental_tag`], matched by name so malformed shapes are not
/// double-diagnosed.
fn has_dedicated_validation(annotation: &Annotation) -> bool {
    annotation.name == "deprecated"
        || annotation.name == "experimental"
        || matches!(annotation.kind(), AnnotationKind::Doc(_))
}

/// Diagnose every annotation on a decl that no pass consumes yet.
/// `accept` names the annotations a dedicated check owns, `what`
/// is the decl noun for the message ("enum items", "protocol
/// methods"), and `subject` is the decl's display name.
fn diagnose_unsupported_annotations(
    annotations: &[Annotation],
    accept: impl Fn(&Annotation) -> bool,
    what: &str,
    subject: &str,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for annotation in annotations.iter().filter(|annotation| !accept(annotation)) {
        diagnostics.push(Diagnostic::error(
            format!(
                "typecheck does not yet support annotations on {what} (`@{}` on `{subject}`)",
                annotation.name,
            ),
            annotation.span,
        ));
    }
}

/// The validated `@deprecated` message on a decl. Bare `@deprecated`
/// and non-string or empty payloads are rejected. Every deprecation
/// warning must tell callers what to use instead.
fn deprecation_message(
    annotations: &[Annotation],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<String> {
    let mut message = None;
    for annotation in annotations {
        if annotation.name != "deprecated" {
            continue;
        }
        match annotation.kind() {
            // Trimmed so `"""` payloads do not drag their surrounding
            // newlines into every warning.
            AnnotationKind::Deprecated { message: text } if !text.trim().is_empty() => {
                message = Some(text.trim().to_string());
            }
            _ => diagnostics.push(Diagnostic::error_with_hint(
                "`@deprecated` requires a message".to_string(),
                "describe the replacement, e.g. `@deprecated \"\"\"Use ... instead.\"\"\"`"
                    .to_string(),
                annotation.span,
            )),
        }
    }
    message
}

/// The validated `@experimental` tag on a decl. Bare `@experimental`
/// carries no message and a string payload carries a trimmed,
/// non-empty one. Empty and non-string payloads are rejected.
/// `@experimental` with `@doc false` is rejected too, since a hidden
/// declaration cannot carry a documented caveat.
fn experimental_tag(
    annotations: &[Annotation],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<ExperimentalTag> {
    let suppressed = annotations
        .iter()
        .any(|annotation| annotation.kind() == AnnotationKind::Doc(DocAttr::Suppressed));
    let mut tag = None;
    for annotation in annotations {
        if annotation.name != "experimental" {
            continue;
        }
        if suppressed {
            diagnostics.push(Diagnostic::error_with_hint(
                "`@experimental` is not valid with `@doc false`".to_string(),
                "`@doc false` hides a declaration, `@experimental` documents it with a warning. \
                 Keep one."
                    .to_string(),
                annotation.span,
            ));
            continue;
        }
        match annotation.kind() {
            AnnotationKind::Experimental { message: None } => {
                tag = Some(ExperimentalTag { message: None });
            }
            // Trimmed so `"""` payloads do not drag their surrounding
            // newlines into every warning.
            AnnotationKind::Experimental {
                message: Some(text),
            } if !text.trim().is_empty() => {
                tag = Some(ExperimentalTag {
                    message: Some(text.trim().to_string()),
                });
            }
            _ => diagnostics.push(Diagnostic::error_with_hint(
                "`@experimental` takes no value or a message".to_string(),
                "e.g. `@experimental` or `@experimental \"\"\"The export record shape is not \
                 final.\"\"\"`"
                    .to_string(),
                annotation.span,
            )),
        }
    }
    tag
}

/// The stability tags collected from one declaration's annotations,
/// stamped onto its registry entry by [`record_insert`].
struct StabilityTags {
    deprecation: Option<String>,
    experimental: Option<ExperimentalTag>,
}

/// Validate both stability annotations on a decl in one call.
fn stability_tags(annotations: &[Annotation], diagnostics: &mut Vec<Diagnostic>) -> StabilityTags {
    StabilityTags {
        deprecation: deprecation_message(annotations, diagnostics),
        experimental: experimental_tag(annotations, diagnostics),
    }
}

/// Reject a `self` receiver only when registration is happening
/// outside a struct/impl context (top-level functions). Inside a
/// struct or `impl Type` block, `self` is the receiver for an
/// instance method and lift_signatures will lift it to a real
/// parameter typed by the enclosing struct.
fn reject_self_param(
    function: &Function,
    identifier: &Identifier,
    self_context: SelfContext,
    diagnostics: &mut Vec<Diagnostic>,
) -> bool {
    if self_context == SelfContext::AllowSelf {
        return false;
    }
    let Some(self_span) = function.params.iter().find_map(|param| match param {
        Param::Regular { .. } => None,
        Param::Self_ { span, .. } => Some(*span),
    }) else {
        return false;
    };
    diagnostics.push(Diagnostic::error(
        format!(
            "`self` receiver is only valid inside `struct` or `impl` blocks (on `{identifier}`)"
        ),
        self_span,
    ));
    true
}

/// A type declaration with a body of inline methods: `struct`,
/// `enum`, or `builtin`. [`register_type_decl`] drives the shared
/// registration steps and calls back here for the two that differ,
/// the feature-gap checks and the registry insert.
trait TypeDecl {
    fn header(&self) -> TypeDeclHeader<'_>;

    fn diagnose_feature_gaps(&self, diagnostics: &mut Vec<Diagnostic>);

    /// Insert the entry, or return the `already defined` error.
    /// Any other diagnostic the insert raises goes to `diagnostics`.
    fn insert(
        &self,
        identifier: &Identifier,
        registry: &mut GlobalRegistry,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<GlobalRegistryId, Diagnostic>;
}

/// The parts of a [`TypeDecl`] that registration reads.
struct TypeDeclHeader<'a> {
    /// The keyword, for diagnostics.
    label: &'static str,
    path: &'a [Name],
    functions: &'a [Function],
    visibility: Visibility,
    annotations: &'a [Annotation],
}

impl TypeDeclHeader<'_> {
    fn name(&self) -> &Name {
        self.path.last().expect("declaration path is non-empty")
    }
}

/// Register a type decl plus every inline method on it, and surface
/// every feature-gap diagnostic up front. The decl always registers,
/// even on collision or in the presence of feature gaps, so downstream
/// resolve sees a populated registry for diagnostic-friendly error
/// messages.
fn register_type_decl<D: TypeDecl>(
    decl: &D,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let header = decl.header();
    decl.diagnose_feature_gaps(diagnostics);
    diagnose_doc_on_private(
        header.name(),
        header.label,
        header.visibility,
        header.annotations,
        diagnostics,
    );
    let tags = stability_tags(header.annotations, diagnostics);
    let path = name_texts(header.path);
    let identifier = Identifier::new(package, path.clone());
    let inserted = decl.insert(&identifier, registry, diagnostics);
    let type_id = record_type_insert(inserted, &identifier, tags, registry, diagnostics);
    for function in header.functions {
        let method_identifier = Identifier::member(package, &path, function.name.as_str());
        register_function_with_identifier(
            function,
            method_identifier,
            SelfContext::AllowSelf,
            type_id,
            registry,
            diagnostics,
        );
    }
}

/// Finish a type-entry insert. On collision the existing entry's id
/// is returned so the caller can still register inline methods
/// against the type that owns the name. The duplicate decl is
/// diagnosed on its own, and its methods would otherwise dangle.
fn record_type_insert(
    inserted: Result<GlobalRegistryId, Diagnostic>,
    identifier: &Identifier,
    tags: StabilityTags,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<GlobalRegistryId> {
    record_insert(inserted, tags, registry, diagnostics)
        .or_else(|| registry.lookup(identifier).map(|(id, _)| id))
}

/// Finish a decl insert. A fresh entry takes its stability tags and
/// returns its id. A collision is diagnosed and returns `None`.
fn record_insert(
    inserted: Result<GlobalRegistryId, Diagnostic>,
    tags: StabilityTags,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<GlobalRegistryId> {
    match inserted {
        Ok(id) => {
            if let Some(message) = tags.deprecation {
                registry.set_deprecation(id, message);
            }
            if let Some(tag) = tags.experimental {
                registry.set_experimental(id, tag);
            }
            Some(id)
        }
        Err(diagnostic) => {
            diagnostics.push(diagnostic);
            None
        }
    }
}

impl TypeDecl for StructDecl {
    fn header(&self) -> TypeDeclHeader<'_> {
        TypeDeclHeader {
            label: "struct",
            path: &self.path,
            functions: &self.functions,
            visibility: self.visibility,
            annotations: &self.annotations,
        }
    }

    fn diagnose_feature_gaps(&self, diagnostics: &mut Vec<Diagnostic>) {
        diagnose_struct_feature_gaps(self, diagnostics);
        diagnose_intrinsic_on_struct(self, diagnostics);
    }

    fn insert(
        &self,
        identifier: &Identifier,
        registry: &mut GlobalRegistry,
        _diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<GlobalRegistryId, Diagnostic> {
        let visibility = package_visibility_scope(self.visibility);
        let outcome = registry.insert_struct(identifier.clone(), self, visibility);
        fresh_id(outcome, self.name().span)
    }
}

impl TypeDecl for EnumDecl {
    fn header(&self) -> TypeDeclHeader<'_> {
        TypeDeclHeader {
            label: "enum",
            path: &self.path,
            functions: &self.functions,
            visibility: self.visibility,
            annotations: &self.annotations,
        }
    }

    fn diagnose_feature_gaps(&self, diagnostics: &mut Vec<Diagnostic>) {
        diagnose_enum_feature_gaps(self, diagnostics);
    }

    fn insert(
        &self,
        identifier: &Identifier,
        registry: &mut GlobalRegistry,
        _diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<GlobalRegistryId, Diagnostic> {
        let visibility = package_visibility_scope(self.visibility);
        let outcome = registry.insert_enum(identifier.clone(), self, visibility);
        fresh_id(outcome, self.name().span)
    }
}

/// A `builtin` declaration claims the compiler's seeded stub. An
/// unknown name is a compile error, and the decl then inserts as an
/// ordinary type so duplicates get the standard `already defined`
/// diagnostic and the decl's methods never dangle.
impl TypeDecl for BuiltinDecl {
    fn header(&self) -> TypeDeclHeader<'_> {
        TypeDeclHeader {
            label: "builtin",
            path: &self.path,
            functions: &self.functions,
            visibility: self.visibility,
            annotations: &self.annotations,
        }
    }

    fn diagnose_feature_gaps(&self, diagnostics: &mut Vec<Diagnostic>) {
        diagnose_builtin_feature_gaps(self, diagnostics);
    }

    fn insert(
        &self,
        identifier: &Identifier,
        registry: &mut GlobalRegistry,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<GlobalRegistryId, Diagnostic> {
        match registry.claim_builtin_stub(identifier, self) {
            Some(ClaimOutcome::Claimed(id)) => Ok(id),
            Some(ClaimOutcome::ArityMismatch { id, expected_arity }) => {
                diagnostics.push(Diagnostic::error(
                    format!(
                        "builtin `{}` takes exactly {expected_arity} type parameter{}, found {}",
                        self.name(),
                        if expected_arity == 1 { "" } else { "s" },
                        self.type_params.len(),
                    ),
                    self.name().span,
                ));
                Ok(id)
            }
            None => {
                if registry.lookup(identifier).is_none() {
                    diagnostics.push(Diagnostic::error_with_hint(
                        format!("`{identifier}` is not a builtin type"),
                        "`builtin` declares a compiler-provided type like `String` or `List`. \
                         Declare an ordinary type with `struct` or `enum`."
                            .to_string(),
                        self.name().span,
                    ));
                }
                let visibility = package_visibility_scope(self.visibility);
                let outcome =
                    registry.insert_unclaimed_builtin(identifier.clone(), self, visibility);
                fresh_id(outcome, self.name().span)
            }
        }
    }
}

/// `@intrinsic` on a struct was the pre-`builtin` way to declare a
/// compiler-owned type. `@intrinsic def` is untouched.
fn diagnose_intrinsic_on_struct(decl: &StructDecl, diagnostics: &mut Vec<Diagnostic>) {
    if !is_intrinsic(&decl.annotations) {
        return;
    }
    let span = decl
        .annotations
        .iter()
        .find(|annotation| annotation.name == "intrinsic")
        .map(|annotation| annotation.span)
        .unwrap_or(decl.span);
    diagnostics.push(Diagnostic::error_with_hint(
        format!(
            "`@intrinsic` on struct `{}` is replaced by the `builtin` declaration",
            decl.name(),
        ),
        format!("declare it as `builtin {} ... end`", decl.name()),
        span,
    ));
}

/// Shape and annotation checks for `builtin` declarations.
fn diagnose_builtin_feature_gaps(decl: &BuiltinDecl, diagnostics: &mut Vec<Diagnostic>) {
    if decl.visibility != Visibility::Public {
        diagnostics.push(Diagnostic::error_with_hint(
            format!("builtin type `{}` cannot be private", decl.name()),
            "builtin types are always public".to_string(),
            decl.span,
        ));
    }
    diagnose_unsupported_annotations(
        &decl.annotations,
        has_dedicated_validation,
        "builtin items",
        &decl.name().to_string(),
        diagnostics,
    );
}

/// Register every method declared in an `impl P for T` or
/// `extend T ... end` block under the target's qualified identifier,
/// so cross-package blocks land in the same collision-detection slot
/// as same-package ones. There is no orphan rule. Any package may
/// conform any type to any protocol, and the whole-program
/// conformance table catches duplicate `impl P for T` pairs at lift
/// time, where conformance facts are recorded onto the target's
/// struct/enum definition.
fn register_method_block(
    block: BlockKind<'_>,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnose_member_feature_gaps(block, diagnostics);
    let target_span = type_expr_span(block.target());
    let Some(path) = nominal_target_path(block.target()) else {
        diagnostics.push(Diagnostic::error(
            block.non_nominal_target_message().to_string(),
            target_span,
        ));
        return;
    };
    let Some((target_id, target_package, target_path)) = registry.lookup_owner_path(path, package)
    else {
        diagnostics.push(Diagnostic::error(
            format!("typecheck cannot extend unknown type `{}`", path_text(path)),
            target_span,
        ));
        return;
    };
    let entry = registry
        .get(target_id)
        .expect("lookup_owner_path returned a live id");
    check_reference_visibility(entry, package, target_span, diagnostics);
    if !block.admits(&entry.kind) {
        diagnostics.push(Diagnostic::error(
            block.rejected_target_message(&target_path.join("."), entry.kind.label()),
            target_span,
        ));
        return;
    }
    register_block_methods(
        &target_package,
        &target_path,
        target_id,
        block.members(),
        registry,
        diagnostics,
    );
}

/// Shared method-registration loop for `impl` and `extend` bodies.
/// Each `def` registers under `<target_package>.<target_path…>.<method>`,
/// so methods on a nested type land in that type's namespace.
fn register_block_methods(
    target_package: &str,
    target_path: &[String],
    target_id: GlobalRegistryId,
    members: &[ImplMember],
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for member in members {
        let ImplMember::Function(function) = member else {
            continue;
        };
        let method_identifier =
            Identifier::member(target_package, target_path, function.name.as_str());
        register_function_with_identifier(
            function,
            method_identifier,
            SelfContext::AllowSelf,
            Some(target_id),
            registry,
            diagnostics,
        );
    }
}

/// Register a protocol decl. Stamps `type_params` as
/// `["Self", ...user_declared]` so `Self` lives at index 0 and
/// resolves through the same machinery as user-declared params.
/// Reserves the literal `"Self"`: a user-declared param named
/// `Self` would shadow the implicit slot, so the collector
/// diagnoses and registers without it.
fn register_protocol(
    decl: &ProtocolDecl,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnose_protocol_feature_gaps(decl, diagnostics);
    diagnose_doc_on_private(
        decl.name(),
        "protocol",
        decl.visibility,
        &decl.annotations,
        diagnostics,
    );
    let identifier = Identifier::new(package, name_texts(&decl.path));
    let mut type_params = vec!["Self".to_string()];
    for param in &decl.type_params {
        if param.name == "Self" {
            diagnostics.push(Diagnostic::error(
                format!(
                    "type parameter name `Self` is reserved (on protocol `{}`)",
                    name_texts(&decl.path).join("."),
                ),
                param.span,
            ));
            continue;
        }
        type_params.push(param.name.text.clone());
    }
    let visibility = package_visibility_scope(decl.visibility);
    let tags = stability_tags(&decl.annotations, diagnostics);
    let outcome = registry.insert_protocol(identifier, decl, type_params, visibility);
    let inserted = fresh_id(outcome, decl.name().span);
    record_insert(inserted, tags, registry, diagnostics);
}

/// Register a `const NAME = expr` declaration, package-level or
/// nested under a type, in the `Constant(None)` state. `lift_signatures`
/// resolves the optional type annotation + RHS expression and stamps
/// the [`crate::registry::ConstantDefinition`] later. Constants
/// occupy the same identifier namespace as functions / structs /
/// enums / protocols, so collision diagnostics flow through the
/// shared insert path.
fn register_constant(
    constant: &Constant,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnose_unsupported_annotations(
        &constant.annotations,
        has_dedicated_validation,
        "constant items",
        &constant.name().to_string(),
        diagnostics,
    );
    diagnose_doc_on_private(
        constant.name(),
        "constant",
        constant.visibility,
        &constant.annotations,
        diagnostics,
    );
    let identifier = Identifier::new(package, name_texts(&constant.path));
    let visibility = package_visibility_scope(constant.visibility);
    let tags = stability_tags(&constant.annotations, diagnostics);
    let outcome = registry.insert_constant(identifier, constant, visibility);
    let inserted = fresh_id(outcome, constant.name().span);
    record_insert(inserted, tags, registry, diagnostics);
}

/// Register a `type X = ...` alias with the package-qualified
/// identifier `<package>.<name>`. Only flag unsupported annotations
/// here. The RHS `TypeExpr` is resolved later by lift's
/// `lift_type_aliases` pass and the resulting `ResolvedType` is
/// stamped via `set_type_alias_definition`.
fn register_type_alias(
    alias: &TypeAlias,
    package: &str,
    registry: &mut GlobalRegistry,
    diagnostics: &mut Vec<Diagnostic>,
) {
    diagnose_unsupported_annotations(
        &alias.annotations,
        has_dedicated_validation,
        "type aliases",
        &alias.name.to_string(),
        diagnostics,
    );
    diagnose_doc_on_private(
        &alias.name,
        "type alias",
        alias.visibility,
        &alias.annotations,
        diagnostics,
    );
    let identifier = Identifier::single(package, alias.name.text.clone());
    let visibility = package_visibility_scope(alias.visibility);
    let tags = stability_tags(&alias.annotations, diagnostics);
    let outcome = registry.insert_type_alias(identifier, alias, visibility);
    let inserted = fresh_id(outcome, alias.name.span);
    record_insert(inserted, tags, registry, diagnostics);
}

/// The dotted type path of an `impl` / `extend` target (`[Foo]`,
/// `[Outer, Inner]`), or `None` for non-nominal shapes. Type-args
/// do not affect keying.
pub(crate) fn nominal_target_path(target: &TypeExpr) -> Option<&[Name]> {
    match target {
        TypeExpr::Named { path, .. } | TypeExpr::Generic { path, .. } => Some(path.as_slice()),
        _ => None,
    }
}

/// Diagnose every feature gap on a struct decl up front so collect
/// is the single seam covering them. The struct still registers (so
/// downstream `resolve` finds it for diagnostic-friendly error
/// messages). lift_signatures stamps a permissive "best effort"
/// definition in the presence of these gaps so the surrounding
/// program shape stays accurate.
fn diagnose_struct_feature_gaps(decl: &StructDecl, diagnostics: &mut Vec<Diagnostic>) {
    // `@intrinsic` on a struct gets the targeted replacement
    // diagnostic from [`diagnose_intrinsic_on_struct`].
    diagnose_unsupported_annotations(
        &decl.annotations,
        |annotation| {
            has_dedicated_validation(annotation)
                || matches!(annotation.kind(), AnnotationKind::Intrinsic)
        },
        "struct items",
        &decl.name().to_string(),
        diagnostics,
    );
}

/// Diagnose every feature gap on an enum decl up front so collect is
/// the single seam covering them. Mirrors [`diagnose_struct_feature_gaps`]:
/// the decl still registers in the presence of any gap so resolve
/// sees a populated registry.
fn diagnose_enum_feature_gaps(decl: &EnumDecl, diagnostics: &mut Vec<Diagnostic>) {
    diagnose_unsupported_annotations(
        &decl.annotations,
        has_dedicated_validation,
        "enum items",
        &decl.name().to_string(),
        diagnostics,
    );
}

/// Diagnose the only block member shape the typechecker does not support:
/// `type Alias = ...`. `Function` members flow through normal
/// registration in [`register_block_methods`]. This pass surfaces a
/// diagnostic for every other shape so the user sees one error per
/// offending member rather than a single block-level message.
fn diagnose_member_feature_gaps(block: BlockKind<'_>, diagnostics: &mut Vec<Diagnostic>) {
    for member in block.members() {
        if let ImplMember::TypeAlias(alias) = member {
            diagnostics.push(Diagnostic::error(
                format!(
                    "typecheck does not yet support `type` aliases inside `{}` blocks",
                    block.noun(),
                ),
                alias.span,
            ));
        }
    }
}

/// Diagnose the protocol-decl shapes typecheck does not support:
/// annotations no pass consumes, and generic protocol methods.
/// Generic protocol decls and `Self` in non-receiver positions are
/// supported via lift's `["Self", ...user_declared]` type-param
/// stamping.
fn diagnose_protocol_feature_gaps(decl: &ProtocolDecl, diagnostics: &mut Vec<Diagnostic>) {
    diagnose_unsupported_annotations(
        &decl.annotations,
        has_dedicated_validation,
        "protocols",
        &decl.name().to_string(),
        diagnostics,
    );
    for method in &decl.methods {
        diagnose_protocol_method_feature_gaps(decl.name(), method, diagnostics);
    }
}

fn diagnose_protocol_method_feature_gaps(
    protocol_name: &Name,
    method: &ProtocolMethod,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if !method.type_params.is_empty() {
        diagnostics.push(Diagnostic::error(
            format!(
                "typecheck does not yet support generic protocol methods \
                 (`{protocol_name}.{}` has type parameters)",
                method.name,
            ),
            method.span,
        ));
    }
    diagnose_unsupported_annotations(
        &method.annotations,
        |annotation| matches!(annotation.kind(), AnnotationKind::Doc(_)),
        "protocol methods",
        &format!("{protocol_name}.{}", method.name),
        diagnostics,
    );
}
