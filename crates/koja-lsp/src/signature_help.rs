//! Signature help provider for the Koja LSP.
//!
//! When the cursor is inside a function or method call's argument list,
//! displays the parameter names and types with the active parameter
//! highlighted. Supports both free functions and method calls.

use tower_lsp_server::jsonrpc::Result;
use tower_lsp_server::ls_types::*;

use koja_ast::ast::ExprKind;
use koja_query::expr_at::{find_enclosing_call, signature_for_target};
use koja_typecheck::{DisplayStyle, display_type};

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
            let registry = doc.analysis.registry;
            let (line, col) = doc.line_column(pos);
            let Some(call_site) = find_enclosing_call(file, line, col) else {
                return Ok(None);
            };

            let (function_name, sig) = match &call_site.expr.kind {
                ExprKind::Call { callee, .. } => {
                    let ExprKind::Ident { name, resolution } = &callee.kind else {
                        return Ok(None);
                    };
                    let sig = signature_for_target(*resolution, registry);
                    (name.clone(), sig)
                }
                ExprKind::MethodCall { method, target, .. } => {
                    let sig = signature_for_target(*target, registry);
                    (method.text.clone(), sig)
                }
                _ => return Ok(None),
            };
            let Some(sig) = sig else {
                return Ok(None);
            };

            let params: Vec<ParameterInformation> = sig
                .params
                .iter()
                .filter(|p| p.name != "self")
                .map(|p| ParameterInformation {
                    label: ParameterLabel::Simple(format!(
                        "{}: {}",
                        p.name,
                        display_type(&p.ty, registry, DisplayStyle::Short)
                    )),
                    documentation: None,
                })
                .collect();

            let params_str: Vec<String> = sig
                .params
                .iter()
                .filter(|p| p.name != "self")
                .map(|p| {
                    format!(
                        "{}: {}",
                        p.name,
                        display_type(&p.ty, registry, DisplayStyle::Short)
                    )
                })
                .collect();
            let label = format!(
                "def {}({}) -> {}",
                function_name,
                params_str.join(", "),
                display_type(&sig.return_type, registry, DisplayStyle::Short)
            );

            let active_param = call_site.active_param as u32;
            let signature = SignatureInformation {
                label,
                documentation: None,
                parameters: Some(params),
                active_parameter: Some(active_param),
            };
            Ok(Some(SignatureHelp {
                signatures: vec![signature],
                active_signature: Some(0),
                active_parameter: Some(active_param),
            }))
        })
        .await
    }
}
