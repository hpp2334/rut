//! The manifest's pure string validators that are not version-shaped:
//! registry origin canonicalization and the HTTP(S) URL origin key.

/// A canonical registry / package origin: `http(s)://host[:port]` with
/// no path, query, fragment, userinfo, or trailing slash.
pub fn valid_registry_origin(origin: &str) -> bool {
    let authority = match origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
    {
        Some(authority) => authority,
        None => return false,
    };
    if authority.is_empty()
        || authority.contains(['/', '?', '#', '@'])
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => {
            !host.is_empty()
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok()
        }
        None => true,
    }
}

/// The `scheme://host[:port]` origin of an http(s) URL, if any — the
/// comparison key the locked registry constraint lane uses (a lock
/// row's canonical URL must belong to the manifest's declared registry
/// origin).
pub fn url_origin(url: &str) -> Option<&str> {
    let scheme_end = url.find("://")?;
    let scheme = &url[..scheme_end];
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority_start = scheme_end + 3;
    let rest = &url[authority_start..];
    let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if authority_len == 0 {
        return None;
    }
    Some(&url[..authority_start + authority_len])
}
