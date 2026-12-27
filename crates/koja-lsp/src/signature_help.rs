//! Signature help provider for the Koja LSP.
//!
//! When the cursor is inside a function or method call's argument list,
//! displays the parameter names and types with the active parameter
//! highlighted. Supports both free functions and method calls. A call
//! of a closure displays its function type, which has no names.

use tower_lsp_server::jsonrpc::Result;
use tower_lsp_server::ls_types::*;

use koja_ast::ast::{Expr, ExprKind, File};
use koja_ast::identifier::{AnonymousKind, Resolution, ResolvedType};
use koja_query::expr_at::{find_enclosing_call, signature_for_target};
use koja_typecheck::{DisplayStyle, GlobalRegistry, display_type, peel_alias};

use crate::backend::Backend;

impl Backend {
    /// Handles `textDocument/signatureHelp` requests by finding the
    /// function call surrounding the cursor and returning its signature.
    pub(crate) async fn handle_signature_help(
        &self,
        params: SignatureHelpParams,
    ) -> Result<Option<SignatureHelp>> {
        let uri = params.text_document_position_params.text_document.uri;
        let pos = params.text_document_position_params.position;

        self.with_analysis(&uri, |doc| {
            let Some(file) = doc.active_file() else {
                return Ok(None);
            };
            let (line, col) = doc.line_column(pos);
            Ok(signature_help(file, doc.analysis.registry, line, col))
        })
        .await
    }
}

/// The help for the call in `file` around the 1-indexed cursor.
fn signature_help(
    file: &File,
    registry: &GlobalRegistry,
    line: u32,
    col: u32,
) -> Option<SignatureHelp> {
    let call_site = find_enclosing_call(file, line, col)?;
    let active_param = call_site.active_param as u32;
    let mut signature = match &call_site.expr.kind {
        ExprKind::Call { callee, .. } => callee_signature(callee, registry),
        ExprKind::MethodCall { method, target, .. } => {
            named_signature(method.as_str(), *target, registry)
        }
        _ => None,
    }?;
    signature.active_parameter = Some(active_param);
    Some(SignatureHelp {
        signatures: vec![signature],
        active_signature: Some(0),
        active_parameter: Some(active_param),
    })
}

/// A callee that resolves to a function shows its declaration. Any
/// other callee is a closure value.
fn callee_signature(callee: &Expr, registry: &GlobalRegistry) -> Option<SignatureInformation> {
    match &callee.kind {
        ExprKind::Ident {
            name,
            resolution: target @ Resolution::Global(_),
        } => named_signature(name, *target, registry),
        _ => closure_signature(&callee.resolution, registry),
    }
}

/// `def name(a: Int) -> Int` for the function `target`.
fn named_signature(
    name: &str,
    target: Resolution,
    registry: &GlobalRegistry,
) -> Option<SignatureInformation> {
    let signature = signature_for_target(target, registry)?;
    let params: Vec<String> = signature
        .params
        .iter()
        .filter(|param| param.name != "self")
        .map(|param| {
            let ty = display_type(&param.ty, registry, DisplayStyle::Short);
            format!("{}: {ty}", param.name)
        })
        .collect();
    let label = format!(
        "def {name}({}) -> {}",
        params.join(", "),
        display_type(&signature.return_type, registry, DisplayStyle::Short)
    );
    let params = params.into_iter().map(ParameterLabel::Simple).collect();
    Some(signature_information(label, params))
}

/// `(Int, Int -> Int)` for a closure of type `ty`. Two parameters can
/// have the same text, so each label is a range and not a string.
fn closure_signature(ty: &ResolvedType, registry: &GlobalRegistry) -> Option<SignatureInformation> {
    let function_type = peel_alias(ty, registry);
    let ResolvedType::Anonymous(AnonymousKind::Function { params, .. }) = &function_type else {
        return None;
    };
    let label = display_type(&function_type, registry, DisplayStyle::Short);
    let mut start = "(".len() as u32;
    let mut ranges = Vec::with_capacity(params.len());
    for param in params {
        let text = display_type(param, registry, DisplayStyle::Short);
        let end = start + text.encode_utf16().count() as u32;
        ranges.push(ParameterLabel::LabelOffsets([start, end]));
        start = end + ", ".len() as u32;
    }
    Some(signature_information(label, ranges))
}

fn signature_information(label: String, params: Vec<ParameterLabel>) -> SignatureInformation {
    let parameters = params
        .into_iter()
        .map(|label| ParameterInformation {
            label,
            documentation: None,
        })
        .collect();
    SignatureInformation {
        label,
        documentation: None,
        parameters: Some(parameters),
        active_parameter: None,
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use koja_ast::util::dedent;
    use koja_parser::{ParseMode, SourceFile, parse_program};
    use koja_typecheck::check_program;

    use super::*;

    const PACKAGE: &str = "TestApp";

    /// The help at the `|` in `source`, which is not part of the
    /// program.
    fn help_at_cursor(source: &str) -> Option<SignatureHelp> {
        let marked = dedent(source);
        let before = &marked[..marked.find('|').expect("source marks the cursor with `|`")];
        let line = before.matches('\n').count() as u32 + 1;
        let col = before.chars().rev().take_while(|c| *c != '\n').count() as u32 + 1;

        let mut sources = koja_stdlib::autoimport_sources();
        sources.push(SourceFile {
            package: PACKAGE.to_string(),
            path: PathBuf::from("main.kojs"),
            source: marked.replacen('|', "", 1),
        });
        let checked = check_program(parse_program(sources, ParseMode::Script))
            .unwrap_or_else(|failure| panic!("typecheck failed:\n{failure}"));
        let package = checked
            .packages
            .iter()
            .find(|package| package.package == PACKAGE)
            .expect("the test package is checked");
        signature_help(&package.files[0], &checked.registry, line, col)
    }

    /// The signature label and the text of the active parameter.
    fn label_and_active_param(help: &SignatureHelp) -> (&str, &str) {
        let signature = &help.signatures[0];
        let active = signature.active_parameter.expect("a parameter is active") as usize;
        let params = signature.parameters.as_ref().expect("parameters are set");
        let param = match &params[active].label {
            ParameterLabel::LabelOffsets([start, end]) => {
                &signature.label[*start as usize..*end as usize]
            }
            ParameterLabel::Simple(text) => text,
        };
        (&signature.label, param)
    }

    #[test]
    fn named_function_shows_its_declaration() {
        let help = help_at_cursor(
            "
            def add(a: Int, b: Int) -> Int
              a + b
            end

            add(1, |2)
            ",
        )
        .expect("a call has help");
        assert_eq!(
            label_and_active_param(&help),
            ("def add(a: Int, b: Int) -> Int", "b: Int")
        );
    }

    #[test]
    fn local_closure_shows_its_function_type() {
        let help = help_at_cursor(
            "
            label = fn (count: Int, name: String) -> \"#{count} #{name}\" end
            label.apply(1, |\"open\")
            ",
        )
        .expect("a closure call has help");
        assert_eq!(
            label_and_active_param(&help),
            ("(Int, String -> String)", "String")
        );
    }

    #[test]
    fn apply_marks_the_second_of_two_equal_parameters() {
        let help = help_at_cursor(
            "
            struct Adder
              add: (Int, Int -> Int)
            end

            adder = Adder{add: fn (a, b) -> a + b end}
            adder.add.apply(1, |2)
            ",
        )
        .expect("an `apply` call has help");
        let signature = &help.signatures[0];
        assert_eq!(signature.label, "(Int, Int -> Int)");
        assert_eq!(signature.active_parameter, Some(1));
        assert_eq!(
            signature.parameters.as_ref().unwrap()[1].label,
            ParameterLabel::LabelOffsets([6, 9])
        );
    }
}
