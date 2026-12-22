//! Abstract syntax tree, tokens, and source spans for the Koja language.
//!
//! Koja is a statically compiled, GC-free language with Ruby/Elixir-inspired
//! syntax designed for readability and conciseness. Key syntax traits:
//!
//! - Blocks delimited by keywords and `end` (no braces)
//! - No semicolons (newlines are statement separators)
//! - `def` / `priv def` visibility model
//! - Pattern matching with exhaustive `match` / `when` guards
//! - String interpolation via `#{expr}`
//! - Value-semantics memory (deep-copy on acquisition) without GC

pub mod ast;
pub mod coercion;
mod debug_print;
pub mod identifier;
pub mod labels;
pub mod span;
pub mod token;
pub mod util;
pub mod visit;
pub mod visit_mut;

pub use debug_print::format_file;
