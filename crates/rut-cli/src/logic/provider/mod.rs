//! `rut provider build`: the provider artifact build/check operation — pow
//! over `rut_native::build_providers`, mapping its refusal to the failure
//! face.

use std::path::PathBuf;

use crate::logic::Failure;

/// Why a provider build refused.
#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("{0}")]
    Law(String),
}

impl From<ProviderError> for Failure {
    fn from(e: ProviderError) -> Failure {
        Failure::runtime(e.to_string())
    }
}

pub struct BuildRequest<'a> {
    pub check: bool,
    pub workspace: bool,
    pub root: Option<&'a str>,
    pub package_dirs: &'a [String],
}

pub struct BuildReport {
    pub packages: Vec<String>,
    pub artifacts: Vec<String>,
    pub checked: bool,
}

pub fn build(req: &BuildRequest<'_>) -> Result<BuildReport, ProviderError> {
    let options = rut_native::ProviderBuildOptions {
        check: req.check,
        workspace: req.workspace,
        root: req.root.map(PathBuf::from),
        package_dirs: req.package_dirs.iter().map(PathBuf::from).collect(),
    };
    let report = rut_native::build_providers(&options).map_err(ProviderError::Law)?;
    Ok(BuildReport {
        packages: report.packages,
        artifacts: report.artifacts,
        checked: report.checked,
    })
}
