//! AstPrinter — the tree renderer (was `dump`): one mapping, two
//! renderers. [`AstPrinter::tree`] maps the whole tree from the root;
//! [`AstPrinter::json`] emits the flattened tagged objects the demo's
//! tree UI consumes (no
//! display strings on the wire — the demo derives every label from
//! `source` + small tables); [`AstPrinter::text`] renders the same
//! tree for the CLI `rut dump` in the labeled `label: value` /
//! `- item` style.
//!
//! This file owns the printed tree's records (`PrintNode`,
//! `PrintField`/`PrintSeg`/…) and the printer's face; `tree.rs` is the
//! mapping, `json.rs`/`text.rs` the two renders (free functions over
//! the printed tree). Node ids are assigned in DFS pre-order (unique
//! across the per-kind arenas). `Error` slots print as `Error` rows
//! carrying their diag messages — the positional recovery view. The
//! kind labels read the `arenas!` macro's single `NodeKind::NAME`
//! table — a new kind cannot lack a printable name. THE WIRE IS
//! FROZEN: the emitted JSON and text bytes are the demo's and the
//! corpus oracle's contract.

mod json;
mod text;
mod tree;

use crate::ast::item::Vis;
use crate::Doc;
use crate::{BinOp, UnOp};

// ---- the print tree ----

pub struct PrintNode {
    id: u32,
    kind: &'static str,
    span: (u32, u32),
    fields: Vec<PrintField>,
}
struct PrintField {
    pub label: &'static str,
    pub val: PrintVal,
}

/// Concrete companions — the Rust mirror of the demo's `d.ts` companion
/// interfaces. The JSON writer is a dumb serializer over these.
struct PrintSeg {
    pub name: String,
    /// the segment ident's recorded span
    pub span: (u32, u32),
    pub generics: Vec<PrintNode>,
}
struct PrintMember {
    pub ident: String,
}
struct PrintRecordField {
    pub ident: String,
    /// the key expression's recorded span
    pub span: (u32, u32),
    /// the written key expression
    pub key: PrintNode,
    /// `Some` = a bare single-segment key (a data field name)
    pub field: Option<String>,
    /// the entry spelled `key: value`
    pub colon: bool,
    pub node: PrintNode,
}
struct PrintBound {
    pub ident: String,
    pub ty: PrintNode,
}
enum PrintFPart {
    Lit(String),
    Interpolation(PrintNode),
}

enum PrintVal {
    Node(Box<PrintNode>),
    Nodes(Vec<PrintNode>),
    Idents(Vec<String>),
    Members(Vec<PrintMember>),
    RecordFields(Vec<PrintRecordField>),
    Bounds(Vec<PrintBound>),
    Segs(Vec<PrintSeg>),
    FParts(Vec<PrintFPart>),
    /// stored strings: interned names
    Str(String),
    /// a raw span pair (`body` — the brace region): `[lo,hi]`, no
    /// fabrication
    Span(u32, u32),
    /// only emitted when true (quietness, not fabrication)
    Flag(bool),
    Vis(Vis),
    /// member visibility — only pushed when annotated (None = the
    /// unannotated module-private default)
    OptVis(Option<Vis>),
    Op(BinOp),
    UnOp(UnOp),
}

// ---- the printer: the mapping's owner ----

/// The tree renderer. Its face is five associated functions; the mapping
/// runs on one printer whose `next` is the walk's id counter.
pub struct AstPrinter {
    next: u32,
}

// ---- the visibility tables both renderers read ----

/// an ITEM's visibility tier, spelled — the one table both renderers
/// read (JSON and text alike: `export`, `export(pkg)`, `private`). The
/// demo's `VisTag` union is this exact vocabulary.
fn vis_tag(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "export",
        Vis::Pkg => "export(pkg)",
        Vis::Self_ => "private",
    }
}

/// a MEMBER's visibility dial, spelled — the one table both renderers
/// read (`public`, `public(pkg)`); `None` is the unannotated default
/// and emits nothing
fn member_tag(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "public",
        Vis::Pkg => "public(pkg)",
        Vis::Self_ => "private",
    }
}

// ---- the printer's face: the named doors over the one mapping ----

// ---- the printer's face: the named doors over the one mapping ----

impl AstPrinter {
    /// the whole tree from the root — the one mapping (the demo wire's
    /// source; the ids are this single walk's DFS order)
    pub fn tree(doc: &Doc) -> PrintNode {
        let mut printer = AstPrinter { next: 0 };
        printer.tree_of(doc)
    }

    /// the flattened tagged objects the demo's tree UI consumes —
    /// FROZEN bytes
    pub fn json(t: &PrintNode) -> String {
        json::render_json(t)
    }

    /// the CLI's labeled text style (spans on every header; `Lit`
    /// values sliced from the source)
    pub fn text(t: &PrintNode, src: &str) -> String {
        text::render_text(t, src)
    }

    /// tree → json in one call
    pub fn json_of(doc: &Doc) -> String {
        Self::json(&Self::tree(doc))
    }

    /// tree → text in one call
    pub fn text_of(doc: &Doc) -> String {
        Self::text(&Self::tree(doc), doc.text(doc.span()))
    }
}
