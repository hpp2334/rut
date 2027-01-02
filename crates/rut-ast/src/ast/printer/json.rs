//! The JSON render — flattened tagged objects over the printed tree,
//! no display strings (the demo's wire; FROZEN bytes).

use super::{member_tag, vis_tag, PrintFPart, PrintNode, PrintVal};

fn json_escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn node_json(n: &PrintNode, out: &mut String) {
    out.push_str(&format!("{{\"id\":{},\"kind\":", n.id));
    json_escape(n.kind, out);
    out.push_str(&format!(",\"span\":[{},{}]", n.span.0, n.span.1));
    for f in &n.fields {
        out.push(',');
        json_escape(f.label, out);
        out.push(':');
        val_json(&f.val, out);
    }
    out.push('}');
}

fn val_json(v: &PrintVal, out: &mut String) {
    match v {
        PrintVal::Node(n) => node_json(n, out),
        PrintVal::Nodes(ns) => {
            out.push('[');
            for (i, n) in ns.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                node_json(n, out);
            }
            out.push(']');
        }
        PrintVal::Idents(xs) => {
            out.push('[');
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_escape(x, out);
            }
            out.push(']');
        }
        PrintVal::Members(ms) => {
            out.push('[');
            for (i, m) in ms.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("ident", out);
                out.push(':');
                json_escape(&m.ident, out);
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::RecordFields(fs) => {
            out.push('[');
            for (i, f) in fs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("ident", out);
                out.push(':');
                json_escape(&f.ident, out);
                out.push_str(&format!(",\"span\":[{},{}],", f.span.0, f.span.1));
                if let Some(field) = &f.field {
                    json_escape("field", out);
                    out.push(':');
                    json_escape(field, out);
                    out.push(',');
                }
                out.push_str(&format!("\"colon\":{},", f.colon));
                json_escape("key", out);
                out.push(':');
                node_json(&f.key, out);
                out.push_str(",\"node\":");
                node_json(&f.node, out);
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::Bounds(ws) => {
            out.push('[');
            for (i, w) in ws.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("ident", out);
                out.push(':');
                json_escape(&w.ident, out);
                out.push_str(",\"ty\":");
                node_json(&w.ty, out);
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::Segs(segs) => {
            out.push('[');
            for (i, s) in segs.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('{');
                json_escape("name", out);
                out.push(':');
                json_escape(&s.name, out);
                out.push_str(&format!(",\"span\":[{},{}]", s.span.0, s.span.1));
                if !s.generics.is_empty() {
                    out.push_str(",\"generics\":[");
                    for (j, g) in s.generics.iter().enumerate() {
                        if j > 0 {
                            out.push(',');
                        }
                        node_json(g, out);
                    }
                    out.push(']');
                }
                out.push('}');
            }
            out.push(']');
        }
        PrintVal::FParts(ps) => {
            out.push('[');
            for (i, p) in ps.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match p {
                    PrintFPart::Lit(s) => {
                        out.push_str("{\"kind\":\"FStrLit\",\"str\":");
                        json_escape(s, out);
                        out.push('}');
                    }
                    PrintFPart::Interpolation(n) => node_json(n, out),
                }
            }
            out.push(']');
        }
        PrintVal::Str(s) => json_escape(s, out),
        PrintVal::Span(lo, hi) => out.push_str(&format!("[{lo},{hi}]")),
        PrintVal::Flag(b) => out.push_str(if *b { "true" } else { "false" }),
        PrintVal::Vis(v) => out.push_str(&format!("\"{}\"", vis_tag(*v))),
        PrintVal::OptVis(v) => match v {
            Some(v) => out.push_str(&format!("\"{}\"", member_tag(*v))),
            None => out.push_str("null"),
        },
        PrintVal::Op(op) => out.push_str(&format!("\"{:?}\"", op)),
        PrintVal::UnOp(op) => out.push_str(&format!("\"{:?}\"", op)),
    }
}

/// The demo tree: `{"id":..,"kind":..,"span":[lo,hi],<label>:<val>,...}`.
pub(super) fn render_json(root: &PrintNode) -> String {
    let mut out = String::new();
    node_json(root, &mut out);
    out
}
