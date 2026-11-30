// ---
// relationships:
//   implements: intent-driven-polyglot-release
// ---

//! Workspace status computation.

use crate::adapters::{
    CargoAdapter, FormatAdapter, JsonFormat, MsbuildAdapter, NpmAdapter, PubAdapter, PythonAdapter,
    TomlFormat, YamlFormat,
};
use crate::config::Config;
use crate::error::Result;
use crate::intent::Intent;
use crate::model::{Adapter, Bump, ProjectionMode};
use crate::ownership::check_physical_ownership;
use crate::version::{aggregate_bumps, aggregate_graduations, resolve_versions, VersionRepository};
use crate::workspace_files::read_contained;
use semver::Version;
use serde::Serialize;
use std::path::Path;

/// Stable diagnostic code emitted while primary baseline authority is absent.
pub const MISSING_BASELINE_CODE: &str = "missing-baseline";

/// Stable recovery action emitted with missing-baseline diagnostics.
pub const MISSING_BASELINE_NEXT_ACTION: &str = "intentional tag --baseline";

/// Stable diagnostic code for a derived model that differs from workspace inputs.
pub const RELEASE_MODEL_STALE_CODE: &str = "release-model-stale";

/// Stable recovery action for a stale Release Model.
pub const RELEASE_MODEL_STALE_NEXT_ACTION: &str = "intentional model";

/// Shared human diagnostic for a stale Release Model, including its repair action.
pub fn release_model_stale_message() -> String {
    format!(
        "[{}] .intentional/release-model.json differs from workspace inputs; run {}",
        RELEASE_MODEL_STALE_CODE, RELEASE_MODEL_STALE_NEXT_ACTION
    )
}

/// Version status for one release unit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct ReleaseUnitStatus {
    /// Release-unit id.
    pub id: String,
    /// Tag-derived current version.
    pub current: Version,
    /// Intent-derived next version.
    pub next: Version,
    /// Effective bump after dependency propagation.
    pub bump: Bump,
    /// Whether the next release graduates the release unit to `1.0.0`.
    pub graduates: bool,
}

/// Complete read-only workspace status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct WorkspaceStatus {
    /// Pending intent ids.
    pub intents: Vec<String>,
    /// Release-unit versions in id order.
    pub release_units: Vec<ReleaseUnitStatus>,
    /// Manifest versions that differ from tag-derived current versions.
    pub drift: Vec<Drift>,
    /// Release units whose primary baseline tag has not been established.
    pub missing_baselines: Vec<String>,
    /// Recoverable missing or inconsistent annotated tag records.
    pub tag_record_issues: Vec<String>,
    /// Whether an existing Release Model differs from the working-tree inputs.
    pub release_model_stale: bool,
}

/// One manifest drift finding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Drift {
    /// Release-unit id.
    pub release_unit: String,
    /// Workspace-relative manifest path.
    pub file: std::path::PathBuf,
    /// Tag-derived version.
    pub expected: String,
    /// Manifest-projected version.
    pub actual: String,
}

impl WorkspaceStatus {
    /// Load config, intents, Git tags, and compute effective versions. The
    /// versions of a final release fold the pending intents into an applied
    /// release that waits for its tags, as `plan` does.
    pub fn load(root: &Path) -> Result<Self> {
        let config = Config::load(root)?;
        let intents = Intent::load_all(root, &config)?;
        let (planned, _) = crate::waiting::fold_pending(root, &config, &intents)?;
        Self::compute_with(root, &config, &intents, &planned)
    }

    /// Compute status from already-loaded inputs.
    pub fn compute(root: &Path, config: &Config, intents: &[Intent]) -> Result<Self> {
        Self::compute_with(root, config, intents, intents)
    }

    /// Status of the `pending` intents, with versions computed from the
    /// `planned` intents.
    fn compute_with(
        root: &Path,
        config: &Config,
        pending: &[Intent],
        planned: &[Intent],
    ) -> Result<Self> {
        check_physical_ownership(root, config)?;
        let repository = VersionRepository::discover(root)?;
        let declared = aggregate_bumps(planned.iter().map(|intent| &intent.release_units));
        let graduating = aggregate_graduations(planned.iter().map(|intent| &intent.graduates));
        let mut current_versions = std::collections::BTreeMap::new();
        let mut missing_baselines = Vec::new();
        for id in config.release_units.keys() {
            let (_, primary) = config.primary_tag(id)?;
            let current = repository.current_version(id, &primary.template)?;
            if !repository.has_matching_tag(id, &primary.template)? {
                missing_baselines.push(id.clone());
            }
            current_versions.insert(id.clone(), current);
        }
        let resolved = resolve_versions(config, &declared, &graduating, &current_versions)?;
        let mut release_units = Vec::with_capacity(config.release_units.len());
        let mut drift = Vec::new();
        for (id, release_unit) in &config.release_units {
            let versions = &resolved[id];
            let expected = versions.current.to_string();
            release_units.push(ReleaseUnitStatus {
                id: id.clone(),
                current: versions.current.clone(),
                next: versions.next.clone(),
                bump: versions.bump,
                graduates: versions.graduates,
            });
            for projection in &release_unit.projections {
                if projection.mode == ProjectionMode::None || projection.adapter == Adapter::Go {
                    continue;
                }
                let relative = projection.file.workspace_path(&release_unit.path);
                let text = read_contained(root, &relative)?;
                let actual = read_projection_version(root, &relative, projection, &text)?;
                if actual != expected {
                    drift.push(Drift {
                        release_unit: id.clone(),
                        file: relative,
                        expected: expected.clone(),
                        actual,
                    });
                }
            }
        }
        Ok(Self {
            intents: pending.iter().map(|intent| intent.id.clone()).collect(),
            release_units,
            drift,
            missing_baselines,
            tag_record_issues: crate::tag::tag_record_issues(root, config)?,
            release_model_stale: release_model_stale(root, config)?,
        })
    }
}

pub(crate) fn read_projection_version(
    root: &Path,
    relative: &Path,
    projection: &crate::Projection,
    text: &str,
) -> Result<String> {
    match projection.adapter {
        Adapter::Npm => NpmAdapter.version(text),
        Adapter::Cargo => match CargoAdapter.version(text)? {
            Some(version) => Ok(version),
            None => {
                let workspace_path = crate::apply::workspace_manifest(root, relative)?;
                let workspace = read_contained(root, &workspace_path)?;
                TomlFormat.read_text(&workspace, "/workspace/package/version")
            }
        },
        Adapter::Pub => PubAdapter.version(text),
        Adapter::Python => PythonAdapter.version(text),
        Adapter::Msbuild => MsbuildAdapter.version(text),
        Adapter::Json => JsonFormat.read_text(
            text,
            projection.pointer.as_deref().expect("validated pointer"),
        ),
        Adapter::Toml => TomlFormat.read_text(
            text,
            projection.pointer.as_deref().expect("validated pointer"),
        ),
        Adapter::Yaml => YamlFormat.read_text(
            text,
            projection.pointer.as_deref().expect("validated pointer"),
        ),
        Adapter::Go => unreachable!("Go has no manifest version"),
    }
}

// Compare canonical producer bytes with the working-tree file. Malformed JSON,
// another schema, and noncanonical formatting necessarily differ from these bytes.
fn release_model_stale(root: &Path, config: &Config) -> Result<bool> {
    let path = root.join(crate::RELEASE_MODEL_PATH);
    let current = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(crate::Error::io(&path, error)),
    };
    let expected = crate::ReleaseModel::from_config(root, config)?.encode()?;
    Ok(current != expected.as_bytes())
}
