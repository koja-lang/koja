use std::path::Path;
use std::rc::Rc;

use koja_ast::ast::{Comment, Diagnostic, File, Item, Name, Severity, Statement, Visibility};
use koja_ast::span::{FileId, Position, Span};
use koja_ast::token::{Token, TokenKind};
use koja_lexer::{LexResult, lex};

/// Sentinel name emitted in place of a missing identifier so the
/// parser can keep building an AST after a diagnostic. Downstream
/// passes treat this as opaque text and never resolve it.
pub(crate) const ERROR_IDENT: &str = "<error>";

/// Selects the top-level grammar accepted by the parser.
///
/// `ParseMode::File` (default) parses today's `.koja` compilation-unit
/// grammar: only declarations (`def`, `struct`, `enum`, `protocol`,
/// `impl`, `const`, ...) at the top level. `File.body` is always
/// `None` in this mode.
///
/// `ParseMode::Script` additionally accepts top-level statements (bare
/// expressions, assignments, etc.) interleaved with declarations.
/// Statements collect into `File.body = Some(...)` and stay there
/// through typecheck. Downstream passes (`koja-ir::lower_script`)
/// consume the body directly. There is no synthetic `def main` wrapper.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ParseMode {
    #[default]
    File,
    Script,
}

impl ParseMode {
    /// Selects the parse mode for a source file by extension: `.kojs`
    /// scripts allow top-level statements ([`ParseMode::Script`]),
    /// while `.koja` modules and everything else are declaration-only
    /// compilation units ([`ParseMode::File`]). Mirrors the CLI's
    /// source-shape dispatch so `check`, `format`, and the LSP agree on
    /// how a file is parsed.
    pub fn for_path(path: &Path) -> ParseMode {
        match path.extension().and_then(|ext| ext.to_str()) {
            Some("kojs") => ParseMode::Script,
            _ => ParseMode::File,
        }
    }
}

pub struct ParseResult {
    pub ast: File,
    pub errors: Vec<Diagnostic>,
}

pub(crate) struct Parser {
    pub(crate) tokens: Vec<Token>,
    pub(crate) comments: Vec<Comment>,
    pub(crate) pos: usize,
    pub(crate) errors: Vec<Diagnostic>,
    pub(crate) pending_token: Option<TokenKind>,
    /// The text the tokens came from. `assert` slices it by span to
    /// record the condition's source text, since no later stage keeps
    /// the text alongside the AST.
    pub(crate) source: Rc<str>,
    /// The display path of the file, `test/stack_test.koja`, or
    /// `<unknown>` for the bare-string entry points.
    pub(crate) display_path: String,
}

/// Snapshot of `Parser` state for speculative parsing. Restoring
/// also truncates any diagnostics emitted during the discarded
/// branch.
#[derive(Clone, Copy)]
pub(crate) struct Checkpoint {
    pos: usize,
    error_count: usize,
}

impl Parser {
    pub(crate) fn new(lex_result: LexResult, source: &str, display_path: Option<&Path>) -> Self {
        Self {
            tokens: lex_result.tokens,
            comments: lex_result.comments,
            pos: 0,
            errors: lex_result.errors,
            pending_token: None,
            source: Rc::from(source),
            display_path: display_path
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "<unknown>".to_string()),
        }
    }

    /// The source text under `span`. Empty when the span falls
    /// outside the text, which only a synthesized span can do.
    pub(crate) fn source_slice(&self, span: Span) -> &str {
        let start = span.start.offset as usize;
        let end = span.end.offset as usize;
        self.source.get(start..end).unwrap_or("")
    }

    /// The source text under `span` on one line, with each run of
    /// whitespace as one space. A hint shows source text this way.
    pub(crate) fn source_on_one_line(&self, span: Span) -> String {
        let words: Vec<&str> = self.source_slice(span).split_whitespace().collect();
        words.join(" ")
    }

    /// The full line that contains `span.start`, without its line
    /// terminator.
    pub(crate) fn source_line(&self, span: Span) -> &str {
        let offset = (span.start.offset as usize).min(self.source.len());
        let line_start = self.source[..offset]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        let line_end = self.source[offset..]
            .find('\n')
            .map(|index| offset + index)
            .unwrap_or(self.source.len());
        self.source[line_start..line_end].trim_end_matches('\r')
    }

    // =========================================================================
    // Token navigation
    // =========================================================================

    pub(crate) fn peek(&self) -> &TokenKind {
        if let Some(ref pt) = self.pending_token {
            pt
        } else {
            &self.tokens[self.pos].kind
        }
    }

    pub(crate) fn peek_nth(&self, n: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + n)
            .map(|t| &t.kind)
            .unwrap_or(&TokenKind::EndOfFile)
    }

    pub(crate) fn current_span(&self) -> Span {
        self.tokens[self.pos].span
    }

    pub(crate) fn advance(&mut self) -> Token {
        if let Some(pt) = self.pending_token.take() {
            return Token {
                kind: pt,
                span: self.tokens[self.pos].span,
            };
        }
        let tok = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    pub(crate) fn at(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(self.peek()) == std::mem::discriminant(kind)
    }

    /// Matches a specific lowercase identifier in argument position
    /// (used by the binary-segment grammar for `byte`, `signed`,
    /// `unsigned`, `big`, `little`). These are not reserved
    /// keywords, just recognized in the segment-suffix position.
    pub(crate) fn at_contextual_ident(&self, name: &str) -> bool {
        matches!(self.peek(), TokenKind::Ident(n) if n == name)
    }

    pub(crate) fn at_eof(&self) -> bool {
        matches!(self.peek(), TokenKind::EndOfFile)
    }

    /// Whether the current token is a keyword that declares a
    /// function.
    pub(crate) fn at_function_keyword(&self) -> bool {
        is_function_keyword(self.peek())
    }

    /// Whether the cursor is at `fn` and a name, the old spelling of a
    /// function declaration. `fn _` starts a closure.
    pub(crate) fn at_old_function_keyword(&self) -> bool {
        self.at(&TokenKind::Fn) && matches!(self.peek_nth(1), TokenKind::Ident(name) if name != "_")
    }

    /// Whether the cursor is at the next function declaration, which
    /// ends a signature that has no body. `fn name ->` is also a
    /// closure head, so it counts only when `after_old_spelling` says
    /// the signature before it is written with `fn` too.
    pub(crate) fn at_next_function(&self, after_old_spelling: bool) -> bool {
        match self.peek() {
            TokenKind::Def => true,
            TokenKind::Fn => {
                self.at_old_function_keyword()
                    && (after_old_spelling || !matches!(self.peek_nth(2), TokenKind::Arrow))
            }
            _ => false,
        }
    }

    pub(crate) fn eat(&mut self, kind: &TokenKind) -> Option<Token> {
        if self.at(kind) {
            Some(self.advance())
        } else {
            None
        }
    }

    /// Generic "arm loop": parse items until `should_stop` fires
    /// or we hit EOF. Each iteration verifies forward progress and
    /// emits an `unexpected token` diagnostic + recovery advance
    /// when the inner parser stalls, so a malformed item doesn't
    /// wedge the entire block. Trailing newlines between items are
    /// trimmed for the caller.
    ///
    /// Used by `match`, `cond`, `receive`, and plain blocks.
    pub(crate) fn parse_until<F, P, T>(&mut self, mut should_stop: F, mut parse_one: P) -> Vec<T>
    where
        F: FnMut(&Self) -> bool,
        P: FnMut(&mut Self) -> T,
    {
        let mut items = Vec::new();
        while !should_stop(self) && !self.at_eof() {
            let before = self.pos;
            items.push(parse_one(self));
            if self.pos == before {
                self.error(
                    format!("unexpected token {}", self.peek()),
                    self.current_span(),
                );
                self.advance();
            }
            self.skip_newlines();
        }
        items
    }

    /// Parse a comma-separated sequence of items terminated by
    /// `terminator`, tolerating newlines around items and a trailing
    /// comma. The opening delimiter must already be consumed, and the
    /// terminator is left unconsumed so callers can attach a custom
    /// error to the `expect` that closes the construct.
    pub(crate) fn comma_separated<T>(
        &mut self,
        terminator: &TokenKind,
        mut parse_one: impl FnMut(&mut Self) -> T,
    ) -> Vec<T> {
        self.skip_newlines();
        if self.at(terminator) {
            return Vec::new();
        }
        let mut items = vec![parse_one(self)];
        while self.eat(&TokenKind::Comma).is_some() {
            self.skip_newlines();
            if self.at(terminator) {
                break;
            }
            items.push(parse_one(self));
        }
        self.skip_newlines();
        items
    }

    pub(crate) fn expect(&mut self, kind: &TokenKind) -> Token {
        if self.at(kind) {
            self.advance()
        } else {
            let span = self.current_span();
            let message = format!("expected {kind}, found {}", self.peek());
            let hint = match kind {
                TokenKind::End => Some("every 'def', 'if', 'while', 'loop', 'for', and 'struct' must be closed with 'end'".into()),
                _ => None,
            };
            self.errors.push(Diagnostic {
                severity: Severity::Error,
                message,
                hint,
                span,
                related: None,
                fix: None,
            });
            self.advance()
        }
    }

    /// Expect a closing `>` for generics. Handles the `>>` ambiguity:
    /// if the current token is `>>`, consumes it and stashes a leftover `>`
    /// for the outer generic to pick up on the next call.
    pub(crate) fn expect_gt(&mut self) {
        if self.pending_token == Some(TokenKind::Gt) {
            self.pending_token = None;
        } else if self.eat(&TokenKind::Gt).is_some() {
            // Normal single > in the token stream.
        } else if self.eat(&TokenKind::GtGt).is_some() {
            self.pending_token = Some(TokenKind::Gt);
        } else {
            let span = self.current_span();
            self.error(format!("expected `>`, found {}", self.peek()), span);
        }
    }

    pub(crate) fn expect_ident(&mut self) -> String {
        match self.peek().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                name
            }
            _ => {
                let span = self.current_span();
                self.error(format!("expected identifier, found {}", self.peek()), span);
                self.advance();
                ERROR_IDENT.to_string()
            }
        }
    }

    /// [`Self::expect_ident`] with the token's span, for declared names.
    pub(crate) fn expect_name(&mut self) -> Name {
        let span = self.current_span();
        Name::new(self.expect_ident(), span)
    }

    /// [`Self::expect_type_ident`] with the token's span, for declared
    /// type names.
    pub(crate) fn expect_type_name(&mut self) -> Name {
        let span = self.current_span();
        Name::new(self.expect_type_ident(), span)
    }

    pub(crate) fn expect_type_ident(&mut self) -> String {
        match self.peek().clone() {
            TokenKind::TypeIdent(name) => {
                self.advance();
                name
            }
            _ => {
                let span = self.current_span();
                self.error(
                    format!("expected type identifier, found {}", self.peek()),
                    span,
                );
                self.advance();
                ERROR_IDENT.to_string()
            }
        }
    }

    /// Parse a possibly-dotted declaration name (`A`, or `A.B.C` for a
    /// nested type) into its full path. The last segment is the
    /// declared type's leaf name. Any preceding segments are the
    /// owning type path.
    pub(crate) fn parse_decl_path(&mut self) -> Vec<Name> {
        let mut segments = vec![self.expect_type_name()];
        while self.at(&TokenKind::Dot) && matches!(self.peek_nth(1), TokenKind::TypeIdent(_)) {
            self.advance(); // .
            segments.push(self.expect_type_name());
        }
        segments
    }

    pub(crate) fn save_pos(&self) -> Checkpoint {
        Checkpoint {
            pos: self.pos,
            error_count: self.errors.len(),
        }
    }

    pub(crate) fn restore_pos(&mut self, saved: Checkpoint) {
        self.pos = saved.pos;
        self.errors.truncate(saved.error_count);
    }

    pub(crate) fn skip_newlines(&mut self) {
        while matches!(self.peek(), TokenKind::Newline) {
            self.advance();
        }
    }

    pub(crate) fn span_from(&self, start: Span) -> Span {
        Span::new(start.start, self.prev_end(), start.file)
    }

    pub(crate) fn prev_end(&self) -> Position {
        if self.pos > 0 {
            self.tokens[self.pos - 1].span.end
        } else {
            Position {
                offset: 0,
                line: 1,
                column: 1,
            }
        }
    }

    // =========================================================================
    // Error handling
    // =========================================================================

    pub(crate) fn error(&mut self, message: String, span: Span) {
        self.errors.push(Diagnostic::error(message, span));
    }

    pub(crate) fn error_with_hint(&mut self, message: String, hint: String, span: Span) {
        self.errors
            .push(Diagnostic::error_with_hint(message, hint, span));
    }

    /// Push a diagnostic built by the caller, for the few sites that
    /// attach a [`Fix`](koja_ast::ast::Fix) or a related location.
    pub(crate) fn report(&mut self, diagnostic: Diagnostic) {
        self.errors.push(diagnostic);
    }

    // =========================================================================
    // Top-level parsing
    // =========================================================================

    pub(crate) fn parse_file(&mut self, mode: ParseMode) -> File {
        let start = self.current_span();
        let mut items = Vec::new();
        let mut body: Vec<Statement> = Vec::new();

        self.skip_newlines();
        while !self.at_eof() {
            match mode {
                ParseMode::File => {
                    if let Some(item) = self.parse_item() {
                        items.push(item);
                    }
                }
                ParseMode::Script => {
                    if self.at_top_level_item_starter() {
                        if let Some(item) = self.parse_item() {
                            items.push(item);
                        }
                    } else {
                        body.push(self.parse_statement());
                    }
                }
            }
            self.skip_newlines();
        }

        // Script-mode body is only `Some` when there's actually
        // something to hoist. An empty `body` (`def main; ... end`
        // parsed in script mode) collapses to `None` so downstream
        // passes can tell "items-only script" apart from "script with
        // top-level statements" purely by the body shape.
        let body = match mode {
            ParseMode::File => None,
            ParseMode::Script if body.is_empty() => None,
            ParseMode::Script => Some(body),
        };

        File {
            body,
            comments: self.comments.clone(),
            items,
            package: String::new(),
            path: None,
            span: self.span_from(start),
        }
    }

    /// Whether the current token starts a top-level declaration rather
    /// than a statement, for script-mode dispatch.
    ///
    /// `def` always starts a function item. `fn` with a name is the
    /// old spelling of a function item, and the item parser reports
    /// it. A closure that stands alone at the top level has no use,
    /// so `fn x -> ...` reads as an old item here too. `fn (`, `fn ->`,
    /// and `fn _` start a closure expression. The `@` annotation
    /// prefix counts as an item starter because the only legal
    /// followers are declaration keywords.
    pub(crate) fn at_top_level_item_starter(&self) -> bool {
        match self.peek() {
            TokenKind::Alias
            | TokenKind::At
            | TokenKind::Builtin
            | TokenKind::Const
            | TokenKind::Def
            | TokenKind::Enum
            | TokenKind::Extend
            | TokenKind::Impl
            | TokenKind::Priv
            | TokenKind::Protocol
            | TokenKind::Struct
            | TokenKind::Test
            | TokenKind::Type => true,
            TokenKind::Fn => self.at_old_function_keyword(),
            _ => false,
        }
    }

    /// Parse a single top-level item. Annotations (`@name [value]`)
    /// and the optional `priv` marker are read once up front so the
    /// dispatch table below stays flat. Every declaration kind gets
    /// the (possibly empty) annotation list and visibility directly.
    /// `impl`, `extend`, and `alias` decline both. If either is
    /// present we route to a guiding diagnostic instead.
    fn parse_item(&mut self) -> Option<Item> {
        self.skip_newlines();
        let annotations = self.parse_annotations();
        self.skip_newlines();
        let visibility = if self.eat(&TokenKind::Priv).is_some() {
            Visibility::Private
        } else {
            Visibility::Public
        };

        match self.peek().clone() {
            TokenKind::Struct => Some(self.parse_struct_item(annotations, visibility)),
            TokenKind::Builtin => Some(self.parse_builtin_item(annotations, visibility)),
            TokenKind::Enum => Some(self.parse_enum_item(annotations, visibility)),
            TokenKind::Protocol => Some(self.parse_protocol_item(annotations, visibility)),
            TokenKind::Def | TokenKind::Fn => {
                Some(self.parse_function_item(annotations, visibility))
            }
            TokenKind::Const => Some(self.parse_constant_item(annotations, visibility)),
            TokenKind::Type => Some(self.parse_type_alias_item(annotations, visibility)),
            // `priv impl` and friends fall through to the visibility
            // diagnostic below without consuming the keyword, so the
            // next parse_item call recovers by parsing the block as
            // public.
            TokenKind::Impl if annotations.is_empty() && visibility == Visibility::Public => {
                Some(self.parse_impl_item())
            }
            TokenKind::Extend if annotations.is_empty() && visibility == Visibility::Public => {
                Some(self.parse_extend_item())
            }
            TokenKind::Alias if annotations.is_empty() && visibility == Visibility::Public => {
                Some(self.parse_alias_item())
            }
            TokenKind::Test if annotations.is_empty() && visibility == Visibility::Public => {
                Some(Item::Test(self.parse_test_decl()))
            }
            _ if visibility == Visibility::Private => {
                let span = self.current_span();
                self.error(
                    "`priv` must be followed by `def`, `struct`, `enum`, `const`, `type`, \
                     or `protocol`"
                        .to_string(),
                    span,
                );
                None
            }
            _ if !annotations.is_empty() => {
                let span = self.current_span();
                self.error(
                    "annotation must be followed by a declaration".to_string(),
                    span,
                );
                None
            }
            _ => {
                let span = self.current_span();
                self.error(
                    format!("unexpected token at top level: {}", self.peek()),
                    span,
                );
                self.advance();
                None
            }
        }
    }
}

/// Whether `kind` is a keyword that declares a function. `def` is
/// the keyword. `fn` is the old spelling, which the declaration
/// parsers report and then read as `def`.
pub(crate) fn is_function_keyword(kind: &TokenKind) -> bool {
    matches!(kind, TokenKind::Def | TokenKind::Fn)
}

/// Bare-string entry point (REPL, formatter, tests). Spans carry
/// [`FileId::UNKNOWN`]. Multi-file callers use [`crate::parse_file`].
pub fn parse(source: &str, mode: ParseMode) -> ParseResult {
    parse_in_file(source, mode, FileId::UNKNOWN)
}

/// Parses `source` with every span attributed to `file`.
pub fn parse_in_file(source: &str, mode: ParseMode, file: FileId) -> ParseResult {
    parse_in_file_at(source, mode, file, None)
}

/// [`parse_in_file`] with the file's display path, which `assert`
/// records in the failure it reports. [`crate::parse_file`] passes
/// the [`crate::SourceFile`] path.
pub fn parse_in_file_at(
    source: &str,
    mode: ParseMode,
    file: FileId,
    display_path: Option<&Path>,
) -> ParseResult {
    let lex_result = lex(source, file);
    let mut parser = Parser::new(lex_result, source, display_path);
    let ast = parser.parse_file(mode);
    ParseResult {
        ast,
        errors: parser.errors,
    }
}
