//! The pinned JSON envelopes (hand-written; no serde on this path).
//!
//! CompileResult: `{diags, ast, dump, runnable, error}`
//! RunResult: `{lines, trap, err, fuelUsed, heapBytes, pending, nextDeadline}`
//! mount_package: `{ok, package, spec, error}`
//! set_capabilities: `{ok, error}`
//! abandon: `{ok, trap}`

use rut_driver::Diag;

fn json_escape(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn opt_str(v: Option<&str>, out: &mut String) {
    match v {
        Some(s) => json_escape(s, out),
        None => out.push_str("null"),
    }
}

pub fn compile_result(
    diags: &[Diag],
    ast_json: Option<&str>,
    dump: &str,
    runnable: bool,
    error: Option<&str>,
) -> String {
    let mut json = String::from("{\"diags\":[");
    for (i, d) in diags.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json.push_str("{\"file\":");
        json_escape(&d.file, &mut json);
        json.push_str(&format!(
            ",\"start\":{},\"end\":{},\"kind\":",
            d.start, d.end
        ));
        json_escape(&d.kind, &mut json);
        json.push_str(",\"message\":");
        json_escape(&d.message, &mut json);
        json.push('}');
    }
    json.push_str("],\"ast\":");
    match ast_json {
        Some(ast) if !ast.is_empty() => json.push_str(ast),
        _ => json.push_str("null"),
    }
    json.push_str(",\"dump\":");
    json_escape(dump, &mut json);
    json.push_str(",\"runnable\":");
    json.push_str(if runnable { "true" } else { "false" });
    json.push_str(",\"error\":");
    opt_str(error, &mut json);
    json.push('}');
    json
}

pub struct RunEnvelope<'a> {
    pub lines: &'a [String],
    pub trap: Option<&'a str>,
    pub err: Option<&'a str>,
    pub fuel_used: u64,
    pub heap_bytes: u64,
    pub pending: bool,
    pub next_deadline: Option<u64>,
}

pub fn run_result(r: &RunEnvelope<'_>) -> String {
    let mut json = String::from("{\"lines\":[");
    for (i, line) in r.lines.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json_escape(line, &mut json);
    }
    json.push_str("],\"trap\":");
    opt_str(r.trap, &mut json);
    json.push_str(",\"err\":");
    opt_str(r.err, &mut json);
    json.push_str(",\"fuelUsed\":");
    json_escape(&r.fuel_used.to_string(), &mut json);
    json.push_str(",\"heapBytes\":");
    json_escape(&r.heap_bytes.to_string(), &mut json);
    json.push_str(",\"pending\":");
    json.push_str(if r.pending { "true" } else { "false" });
    json.push_str(",\"nextDeadline\":");
    match r.next_deadline {
        Some(d) => json_escape(&d.to_string(), &mut json),
        None => json.push_str("null"),
    }
    json.push('}');
    json
}

pub fn mount_success(package: &str, spec: &str) -> String {
    let mut json = String::from("{\"ok\":true,\"package\":");
    json_escape(package, &mut json);
    json.push_str(",\"spec\":");
    json_escape(spec, &mut json);
    json.push_str(",\"error\":null}");
    json
}

pub fn mount_failure(error: &str) -> String {
    let mut json = String::from("{\"ok\":false,\"package\":null,\"spec\":null,\"error\":");
    json_escape(error, &mut json);
    json.push('}');
    json
}

pub fn set_capabilities_result(result: Result<(), &str>) -> String {
    let mut json = String::from("{\"ok\":");
    match result {
        Ok(()) => json.push_str("true,\"error\":null}"),
        Err(e) => {
            json.push_str("false,\"error\":");
            json_escape(e, &mut json);
            json.push('}');
        }
    }
    json
}

pub fn abandon_result(ok: bool, trap: Option<&str>) -> String {
    let mut json = String::from("{\"ok\":");
    json.push_str(if ok { "true" } else { "false" });
    json.push_str(",\"trap\":");
    opt_str(trap, &mut json);
    json.push('}');
    json
}

/// Parse a JSON array of strings (the `set_capabilities` grants JSON).
/// Strict: only whitespace, bracket, comma, and JSON string literals.
pub fn parse_string_array(text: &str) -> Result<Vec<String>, String> {
    let bytes = text.as_bytes();
    let mut at = 0usize;
    let skip_ws = |at: &mut usize| {
        while *at < bytes.len() && matches!(bytes[*at], b' ' | b'\t' | b'\n' | b'\r') {
            *at += 1;
        }
    };
    skip_ws(&mut at);
    if at >= bytes.len() || bytes[at] != b'[' {
        return Err("grants must be a JSON array of capability names".into());
    }
    at += 1;
    let mut out = Vec::new();
    skip_ws(&mut at);
    if at < bytes.len() && bytes[at] == b']' {
        at += 1;
        skip_ws(&mut at);
        if at != bytes.len() {
            return Err("trailing bytes after grants JSON array".into());
        }
        return Ok(out);
    }
    loop {
        skip_ws(&mut at);
        if at >= bytes.len() || bytes[at] != b'"' {
            return Err("grants array entries must be strings".into());
        }
        at += 1;
        let mut s = String::new();
        let mut closed = false;
        while at < bytes.len() {
            let b = bytes[at];
            at += 1;
            match b {
                b'"' => {
                    closed = true;
                    break;
                }
                b'\\' => {
                    if at >= bytes.len() {
                        return Err("unterminated escape in grants string".into());
                    }
                    let esc = bytes[at];
                    at += 1;
                    match esc {
                        b'"' => s.push('"'),
                        b'\\' => s.push('\\'),
                        b'/' => s.push('/'),
                        b'b' => s.push('\u{08}'),
                        b'f' => s.push('\u{0c}'),
                        b'n' => s.push('\n'),
                        b'r' => s.push('\r'),
                        b't' => s.push('\t'),
                        b'u' => {
                            if at + 4 > bytes.len() {
                                return Err("short unicode escape in grants string".into());
                            }
                            let hex = std::str::from_utf8(&bytes[at..at + 4])
                                .map_err(|_| "invalid unicode escape".to_string())?;
                            let code = u32::from_str_radix(hex, 16)
                                .map_err(|_| "invalid unicode escape".to_string())?;
                            let ch = char::from_u32(code)
                                .ok_or_else(|| "invalid unicode escape".to_string())?;
                            s.push(ch);
                            at += 4;
                        }
                        _ => return Err("invalid escape in grants string".into()),
                    }
                }
                b if b < 0x20 => return Err("control character in grants string".into()),
                _ => {
                    // copy the full UTF-8 sequence
                    let start = at - 1;
                    let len = utf8_len(b).ok_or_else(|| "invalid UTF-8 in grants".to_string())?;
                    if start + len > bytes.len() {
                        return Err("invalid UTF-8 in grants".into());
                    }
                    let chunk = std::str::from_utf8(&bytes[start..start + len])
                        .map_err(|_| "invalid UTF-8 in grants".to_string())?;
                    s.push_str(chunk);
                    at = start + len;
                }
            }
        }
        if !closed {
            return Err("unterminated string in grants array".into());
        }
        out.push(s);
        skip_ws(&mut at);
        if at >= bytes.len() {
            return Err("unterminated grants array".into());
        }
        match bytes[at] {
            b',' => {
                at += 1;
            }
            b']' => {
                at += 1;
                skip_ws(&mut at);
                if at != bytes.len() {
                    return Err("trailing bytes after grants JSON array".into());
                }
                return Ok(out);
            }
            _ => return Err("expected `,` or `]` in grants array".into()),
        }
    }
}

fn utf8_len(first: u8) -> Option<usize> {
    if first < 0x80 {
        Some(1)
    } else if first & 0xE0 == 0xC0 {
        Some(2)
    } else if first & 0xF0 == 0xE0 {
        Some(3)
    } else if first & 0xF8 == 0xF0 {
        Some(4)
    } else {
        None
    }
}
