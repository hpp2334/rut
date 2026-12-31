//! Parsed version vocabulary — an exact release version (`Version`) and a
//! dependency version request (`VersionRequest`). The manifest grammar
//! parses each text spelling once into these values; the rest of the
//! package model and its consumers compare parsed values, never raw text.

use std::fmt;

use super::ManifestError;

/// A strict canonical release version: `x.y.z`, three non-negative decimal
/// integers in `0..=4294967295` with no leading zeros.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Parse a strict canonical `x.y.z` release version.
    pub fn parse(text: &str) -> Result<Version, ManifestError> {
        let mut parts = text.split('.');
        let (Some(major), Some(minor), Some(patch), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Self::bad(text));
        };
        let major = parse_component(major).ok_or_else(|| Self::bad(text))?;
        let minor = parse_component(minor).ok_or_else(|| Self::bad(text))?;
        let patch = parse_component(patch).ok_or_else(|| Self::bad(text))?;
        Ok(Version {
            major,
            minor,
            patch,
        })
    }

    fn bad(text: &str) -> ManifestError {
        ManifestError::new(format!(
            "'{text}' is not a canonical x.y.z release version — three non-negative integers in 0..=4294967295, no leading zeros"
        ))
    }

    /// Does this exact release version satisfy the requested alias?
    pub fn satisfies(&self, request: &VersionRequest) -> bool {
        match request {
            VersionRequest::Latest => true,
            VersionRequest::Exact(other) => self == other,
            VersionRequest::Major(major) => self.major == *major,
            VersionRequest::MajorMinor(major, minor) => {
                self.major == *major && self.minor == *minor
            }
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A manifest dependency version request: exact `x.y.z`, partial `x.y` or
/// `x`, or `latest`. Numeric canonical components only (no leading zeros),
/// no ranges, prefixes, prereleases, or build metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VersionRequest {
    /// `latest`
    Latest,
    /// `x.y.z`
    Exact(Version),
    /// `x`
    Major(u32),
    /// `x.y`
    MajorMinor(u32, u32),
}

impl VersionRequest {
    /// Parse a canonical dependency version request.
    pub fn parse(text: &str) -> Result<VersionRequest, ManifestError> {
        if text == "latest" {
            return Ok(VersionRequest::Latest);
        }
        let parts: Vec<&str> = text.split('.').collect();
        let bad = || {
            ManifestError::new(format!(
                "'{text}' is not a canonical version request — expected x.y.z, x.y, x, or latest"
            ))
        };
        match parts.as_slice() {
            [major] => {
                let major = parse_component(major).ok_or_else(bad)?;
                Ok(VersionRequest::Major(major))
            }
            [major, minor] => {
                let major = parse_component(major).ok_or_else(bad)?;
                let minor = parse_component(minor).ok_or_else(bad)?;
                Ok(VersionRequest::MajorMinor(major, minor))
            }
            [major, minor, patch] => {
                let major = parse_component(major).ok_or_else(bad)?;
                let minor = parse_component(minor).ok_or_else(bad)?;
                let patch = parse_component(patch).ok_or_else(bad)?;
                Ok(VersionRequest::Exact(Version {
                    major,
                    minor,
                    patch,
                }))
            }
            _ => Err(bad()),
        }
    }
}

impl fmt::Display for VersionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VersionRequest::Latest => f.write_str("latest"),
            VersionRequest::Exact(version) => version.fmt(f),
            VersionRequest::Major(major) => write!(f, "{major}"),
            VersionRequest::MajorMinor(major, minor) => write!(f, "{major}.{minor}"),
        }
    }
}

/// Does an exact release version satisfy a requested alias? Both values are
/// already parsed/precondition-validated.
pub fn version_satisfies(request: &VersionRequest, exact: &Version) -> bool {
    exact.satisfies(request)
}

/// Is `text` a strict canonical `x.y.z` release version?
pub fn valid_version(text: &str) -> bool {
    Version::parse(text).is_ok()
}

/// Is `text` a canonical dependency version request?
pub fn valid_version_request(text: &str) -> bool {
    VersionRequest::parse(text).is_ok()
}

fn parse_component(part: &str) -> Option<u32> {
    if part.is_empty() || part.len() > 10 {
        return None;
    }
    if part.len() > 1 && part.starts_with('0') {
        return None;
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok()
}
