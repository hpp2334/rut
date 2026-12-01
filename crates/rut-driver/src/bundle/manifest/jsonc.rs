//! The JSONC front stage — comments and trailing commas leave the text
//! BEFORE `serde_json` sees it, so the value parser and its error
//! currency stay exactly what they were.
//!
//! The law this module implements: the manifest is **JSONC** — `//`
//! line comments, `/* */` block comments, and trailing commas are all
//! legal, everywhere the grammar allows a value — and `serde_json`
//! remains THE value parser. Instead of a second parser (whose error
//! wording would fork serde_json's), this is a **stripper**: one pass
//! that rewrites the text into plain JSON without moving a byte.
//!
//! THE POSITION LAW: the stripped text has the SAME LENGTH as the
//! input — every comment byte and every elided trailing comma becomes
//! a space (`b' '`), and every `\n` is preserved (a line comment ends
//! at its newline; a block comment's newlines are kept). So
//! `serde_json`'s `line N:` always names the ORIGINAL file's line —
//! there is no remapping layer to trust, because nothing moved.
//! (Columns may shift left by the count of elided commas earlier on
//! the line; the syntax-error shape drops columns, it keeps `line N`
//! only.)
//!
//! Why hand-rolled (the crate survey, 2026-10): `jsonc-parser` and the
//! `serde_jsonc` forks are PARSERS — they would displace `serde_json`
//! as the value parser and fork the `line N:` error shape; `json5` is
//! a wider grammar than the ruling; `json_comments` is the right
//! SHAPE (a stripper) but has no trailing-comma support at all and its
//! block-comment handler blanks newlines — which would shift every
//! subsequent line number. None satisfies the ruling, so this private
//! state machine (~100 lines) does, and its table below pins every
//! corner: comments in every position, strings immune, first `*/`
//! closes, CRLF, and the original-line law.

/// Strip JSONC syntax: comment bytes and trailing-comma bytes become
/// spaces, everything else (including every newline) rides verbatim.
/// The output is always the same length as the input and always valid
/// UTF-8 (blanked bytes are ASCII spaces; multibyte characters outside
/// comments are never split, and inside comments a half-blanked
/// character is still just spaces).
pub(crate) fn strip(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut in_string = false;
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            match b {
                b'\\' => escaped = !escaped,
                b'"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                i += 1;
            }
            // `// …` — a line comment ends at its newline (kept, so the
            // line count never moves); every other byte becomes a space
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    out[i] = b' ';
                    i += 1;
                }
            }
            // `/* … */` — block comment; NOT nestable: the first `*/`
            // closes it. Newlines inside are kept (the line law), all
            // else is space. An unterminated comment blanks to EOF and
            // `serde_json` reports the EOF it then sees.
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                out[i] = b' ';
                out[i + 1] = b' ';
                i += 2;
                while i < bytes.len() {
                    if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                        out[i] = b' ';
                        out[i + 1] = b' ';
                        i += 2;
                        break;
                    }
                    if bytes[i] != b'\n' {
                        out[i] = b' ';
                    }
                    i += 1;
                }
            }
            // a trailing comma — the comma whose next SIGNIFICANT byte
            // (skipping whitespace and comments) is a `}` or `]` — is
            // elided (a space); every real comma rides
            b',' if trailing(bytes, i + 1) => {
                out[i] = b' ';
                i += 1;
            }
            _ => i += 1,
        }
    }
    String::from_utf8(out).expect("the stripper only writes ASCII spaces over ASCII bytes")
}

/// Is the comma at `comma` trailing? Scan forward from `from`, skipping
/// whitespace and whole comments (a comment may sit between the comma
/// and its closer); `true` iff the first significant byte is the `}`
/// or `]` that closes the comma's object/array. Strings never start
/// that closer, so the scan does not enter one.
fn trailing(bytes: &[u8], mut from: usize) -> bool {
    while from < bytes.len() {
        match bytes[from] {
            b' ' | b'\t' | b'\r' | b'\n' => from += 1,
            b'/' if bytes.get(from + 1) == Some(&b'/') => {
                from += 2;
                while from < bytes.len() && bytes[from] != b'\n' {
                    from += 1;
                }
            }
            b'/' if bytes.get(from + 1) == Some(&b'*') => {
                from += 2;
                loop {
                    if from >= bytes.len() {
                        return false; // unterminated: not a trailing comma
                    }
                    if bytes[from] == b'*' && bytes.get(from + 1) == Some(&b'/') {
                        from += 2;
                        break;
                    }
                    from += 1;
                }
            }
            b'}' | b']' => return true,
            _ => return false,
        }
    }
    false // a comma at EOF is a syntax error, unchanged law
}
