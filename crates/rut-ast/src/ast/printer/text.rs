//! The text render — the CLI `rut dump` style over the printed tree:
//! labeled `label: value` rows and `- item` lists, spans on every
//! node header; `Lit` values sliced from the source.

use super::{member_tag, vis_tag, PrintFPart, PrintNode, PrintVal};
use crate::ast::handle::NodeKind;
use crate::LitNode;
use crate::{BinOp, UnOp};

// ---- renderer 2: text (CLI `rut dump`) ----

fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Mod => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Le => "<=",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

fn unop_str(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Not => "!",
    }
}

fn ind(n: usize) -> String {
    "  ".repeat(n)
}

fn header(n: &PrintNode, src: &str) -> String {
    // collapsed-row label: prefer the `name` field; literals slice the source
    let name = n
        .fields
        .iter()
        .find(|f| f.label == "name")
        .and_then(|f| match &f.val {
            PrintVal::Str(s) => Some(s.clone()),
            _ => None,
        });
    let name = name.unwrap_or_else(|| {
        if n.kind == <LitNode as NodeKind>::NAME {
            src.get(n.span.0 as usize..n.span.1 as usize)
                .unwrap_or("")
                .to_string()
        } else {
            String::new()
        }
    });
    if name.is_empty() {
        format!("@{} {} [{},{})", n.id, n.kind, n.span.0, n.span.1)
    } else {
        format!("@{} {} {} [{},{})", n.id, n.kind, name, n.span.0, n.span.1)
    }
}

fn node_text(n: &PrintNode, d: usize, src: &str, out: &mut String) {
    out.push_str(&format!("{}{}\n", ind(d), header(n, src)));
    for f in &n.fields {
        val_text(f.label, &f.val, d + 1, src, out);
    }
}

fn val_text(label: &str, v: &PrintVal, d: usize, src: &str, out: &mut String) {
    let i = ind(d);
    match v {
        PrintVal::Node(n) => {
            out.push_str(&format!("{i}{label}:\n"));
            node_text(n, d + 1, src, out);
        }
        PrintVal::Nodes(ns) => {
            out.push_str(&format!("{i}{label}:\n"));
            for n in ns {
                node_text(n, d + 1, src, out);
            }
        }
        PrintVal::Idents(xs) => {
            out.push_str(&format!("{i}{label}:\n"));
            for x in xs {
                out.push_str(&format!("{}- {x}\n", ind(d + 1)));
            }
        }
        PrintVal::Members(ms) => {
            out.push_str(&format!("{i}{label}:\n"));
            for m in ms {
                out.push_str(&format!("{}- {}\n", ind(d + 1), m.ident));
            }
        }
        PrintVal::RecordFields(fs) => {
            out.push_str(&format!("{i}{label}:\n"));
            for f in fs {
                if let Some(field) = &f.field {
                    out.push_str(&format!("{}- {field}:\n", ind(d + 1)));
                } else {
                    out.push_str(&format!("{}- key:\n", ind(d + 1)));
                    node_text(&f.key, d + 2, src, out);
                }
                node_text(&f.node, d + 2, src, out);
            }
        }
        PrintVal::Bounds(ws) => {
            out.push_str(&format!("{i}{label}:\n"));
            for w in ws {
                out.push_str(&format!("{}- {} requires\n", ind(d + 1), w.ident));
                node_text(&w.ty, d + 2, src, out);
            }
        }
        PrintVal::Segs(segs) => {
            out.push_str(&format!("{i}{label}:\n"));
            for s in segs {
                if s.generics.is_empty() {
                    out.push_str(&format!("{}- {}\n", ind(d + 1), s.name));
                } else {
                    out.push_str(&format!(
                        "{}- {}<{} generics>\n",
                        ind(d + 1),
                        s.name,
                        s.generics.len()
                    ));
                    for g in &s.generics {
                        node_text(g, d + 2, src, out);
                    }
                }
            }
        }
        PrintVal::FParts(ps) => {
            out.push_str(&format!("{i}{label}:\n"));
            for p in ps {
                match p {
                    PrintFPart::Lit(s) => out.push_str(&format!("{}- {s:?}\n", ind(d + 1))),
                    PrintFPart::Interpolation(n) => node_text(n, d + 1, src, out),
                }
            }
        }
        PrintVal::Str(s) => out.push_str(&format!("{i}{label}: {s}\n")),
        PrintVal::Span(lo, hi) => out.push_str(&format!("{i}{label}: [{lo},{hi})\n")),
        PrintVal::Flag(b) => out.push_str(&format!("{i}{label}: {b}\n")),
        PrintVal::Vis(v) => out.push_str(&format!("{i}{label}: {}\n", vis_tag(*v))),
        PrintVal::OptVis(v) => {
            if let Some(v) = v {
                out.push_str(&format!("{i}{label}: {}\n", member_tag(*v)))
            }
        }
        PrintVal::Op(op) => out.push_str(&format!("{i}{label}: {}\n", binop_str(*op))),
        PrintVal::UnOp(op) => out.push_str(&format!("{i}{label}: {}\n", unop_str(*op))),
    }
}

/// CLI text style — same tree, labeled. Spans on every node header;
/// `Lit` values are sliced from the source.
pub(super) fn render_text(root: &PrintNode, src: &str) -> String {
    let mut out = String::new();
    node_text(root, 0, src, &mut out);
    out
}
