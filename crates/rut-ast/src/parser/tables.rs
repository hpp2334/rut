//! The grammar's keyword tables: the reserved words, the name gate's
//! verdict over them, and the primitive type names — the ONE table per
//! vocabulary, shared with the LSP classifier and any tooling.

/// Reserved words of the grammar — keywords are `Ident`s matched by
/// TOKEN text (the lexer hands the spelling; the interner never
/// answers a keyword question). Public: the LSP classifier
/// and any tooling that needs the keyword set share this one table.
pub const RESERVED_KW: &[&str] = &[
    "let",
    "const",
    "if",
    "else",
    "while",
    "for",
    "of",
    "return",
    "when",
    "enum",
    "struct",
    "interface",
    "requires",
    "import",
    "export",
    "function",
    "public",
    "static",
    "async",
    "await",
    "__builtin_typeof",
    "host",
    "true",
    "false",
    "nil",
];

pub fn is_reserved_kw(s: &str) -> bool {
    RESERVED_KW.contains(&s)
}

/// The name gate's verdict. Every `RESERVED_KW` word is refused as a
/// name except the for-of header's contextual `of` — the loop grammar
/// matches `of` by text after the binding, while the surface names
/// constructors `of` (`Value::of`, `Rect::of`) and the standard
/// packages/tests already carry it as an ordinary method/path name.
/// `Self` is also a non-name outside its type/record-head positions: it
/// stays out of `RESERVED_KW` (the LSP token legend classifies it as a
/// type) but the one name gate refuses it with the ordinary
/// `expected <what>, found \`Self\`` diagnostic.
pub(super) fn is_name_reserved(s: &str) -> bool {
    s == "Self" || (is_reserved_kw(s) && s != "of")
}

/// The primitive type names, in canonical order — the ONE table.
pub const PRIMITIVE_TYS: &[&str] = &[
    "boolean", "string", "bytes", "nil", "float32", "float64", "int8", "int16", "int32", "int64",
    "uint8", "uint16", "uint32", "uint64", "map",
];

pub fn is_primitive_ty(s: &str) -> bool {
    PRIMITIVE_TYS.contains(&s)
}
