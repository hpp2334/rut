//! The legend — semantic token types in legend order, plus the word
//! structs the token layer owns by text.

/// Semantic token types, in legend order. **Standard types only** — stock
/// themes color them in every LSP editor without scope mappings (the VS
/// Code extension still ships `semanticTokenScopes` as belt & braces).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenType {
    Keyword,
    Number,
    String,
    Type,
    Function,
    Method,
    Variable,
    Parameter,
    Property,
    Enum,
    EnumMember,
    Struct,
    Interface,
    /// a name-resolution module segment (`layout` in `layout::mk`) —
    /// the `::` law's head struct; `.` value access never spells one
    Namespace,
    Operator,
}

pub(crate) const ALL: [TokenType; 15] = [
    TokenType::Keyword,
    TokenType::Number,
    TokenType::String,
    TokenType::Type,
    TokenType::Function,
    TokenType::Method,
    TokenType::Variable,
    TokenType::Parameter,
    TokenType::Property,
    TokenType::Enum,
    TokenType::EnumMember,
    TokenType::Struct,
    TokenType::Interface,
    TokenType::Namespace,
    TokenType::Operator,
];

impl TokenType {
    pub fn name(self) -> &'static str {
        match self {
            TokenType::Keyword => "keyword",
            TokenType::Number => "number",
            TokenType::String => "string",
            TokenType::Type => "type",
            TokenType::Function => "function",
            TokenType::Method => "method",
            TokenType::Variable => "variable",
            TokenType::Parameter => "parameter",
            TokenType::Property => "property",
            TokenType::Enum => "enum",
            TokenType::EnumMember => "enumMember",
            TokenType::Struct => "struct",
            TokenType::Interface => "interface",
            TokenType::Namespace => "namespace",
            TokenType::Operator => "operator",
        }
    }
    pub fn index(self) -> u32 {
        ALL.iter().position(|t| *t == self).unwrap() as u32
    }
    pub fn legend() -> Vec<&'static str> {
        ALL.iter().map(|t| t.name()).collect()
    }
}

/// The highlighting keyword set: the grammar's reserved words
/// (`rut_ast::parser::is_reserved_kw`) plus the contextual/statement
/// words the parser matches by text — the item introducer `type`
/// (item.rs:45/47), the boot item `primitive` and its `intrinsic`
/// linkage, the statement words `break`/`continue` (stmt.rs), the
/// numeric cast `as` (expr.rs), the import edge's `from` (import.rs),
/// the interface introducer `implement` (item.rs) — and the receiver
/// `self`. Every word in the `matches!` list joins by TEXT
/// for highlighting only: contextual in the grammar, never reserved —
/// so a name or path may still legally carry one, and `owned_by_tokens`
/// semantics then keep the token layer's keyword struct there (the AST
/// pass skips token-owned texts, so no same-named name is reclassified).
/// The corpus never spells an identifier with one, so the tradeoff costs
/// nothing. `true`/`false` lex as `Tok::Bool` and are classified there
/// (keyword constants).
pub fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "self"
            | "break"
            | "continue"
            | "as"
            | "from"
            | "implement"
            | "offer"
            | "type"
            | "primitive"
            | "intrinsic"
    ) || rut_ast::parser::is_reserved_kw(s)
}

pub fn is_primitive_ty(s: &str) -> bool {
    // the canonical table lives with the grammar
    rut_ast::parser::is_primitive_ty(s)
}

/// A word the token layer already owns by text (the keywords) — never
/// a name position. Primitives (`string`, `bytes`, …) are contextual type
/// names, NOT reserved: a field or param may legally carry one, and the
/// AST pass then overrides the token layer's `type` struct. (`nil` is
/// reserved, so it never needs that rescue.) The receiver `self` rides
/// `is_keyword`; the `Self` type spelling is the tree's own node kind —
/// the AST pass classifies those positions from the nodes.
pub(crate) fn owned_by_tokens(s: &str) -> bool {
    is_keyword(s)
}

pub(crate) fn is_cap(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_uppercase())
}
