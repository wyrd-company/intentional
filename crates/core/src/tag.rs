// ---
// relationships:
//   implements: tag-record
// ---

//! Annotated tag records and baseline establishment.

use crate::apply::ApplyResult;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::intent::Intent;
use crate::materialize::Checkout;
use crate::model::{Adapter, ProjectionMode, TagPhase};
use crate::ownership::check_physical_ownership;
use crate::plan::{Generator, PlanSource, ReleasePlan};
use crate::status::read_projection_version;
use crate::tag_record::{baseline_digest, TagRecord};
use crate::verify::materialization_differences;
use crate::version::VersionRepository;
use crate::waiting::{fold_semantics, merge_intents, release_boundaries, WaitingRelease};
use crate::workspace_files::{contained, read_contained};
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// One annotated Git tag to create.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlannedTag {
    /// Canonical configured tag id.
    pub id: String,
    /// Rendered Git tag name.
    pub name: String,
    /// Canonical annotated tag message.
    pub message: String,
}

/// Planned annotated tags for an applied release or baseline.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct TagResult {
    /// Tags in prerequisite-safe order.
    pub tags: Vec<PlannedTag>,
}

/// One configured tag rendered at the version of its Release Unit or
/// workspace tag.
#[derive(Debug, Clone)]
pub(crate) struct TagCandidate {
    /// Rendered Git tag name.
    pub(crate) name: String,
    /// Version the tag records.
    pub(crate) version: String,
    required_phase: Option<TagPhase>,
    prerequisites: Vec<String>,
}

impl TagResult {
    /// Recover an applied release and plan its annotated tags.
    pub fn build(root: &Path, channel: Option<&str>, phase: Option<TagPhase>) -> Result<Self> {
        Self::build_with_plan(root, channel, phase, None)
    }

    /// Verify a supplied sealed plan or recover one locally, then plan annotated tags.
    pub fn build_with_plan(
        root: &Path,
        channel: Option<&str>,
        phase: Option<TagPhase>,
        plan_path: Option<&Path>,
    ) -> Result<Self> {
        let config = Config::load(root)?;
        check_physical_ownership(root, &config)?;
        let repository = VersionRepository::discover(root)?;
        let git = gix::discover(root)
            .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
        let mut versions_by_release_unit = BTreeMap::new();
        for (id, release_unit) in &config.release_units {
            let (_, primary) = config.primary_tag(id)?;
            let current = repository.current_version(id, &primary.template)?;
            let Some(version) = release_version(root, &release_unit.path, &current)? else {
                continue;
            };
            let matches_channel = match channel {
                Some(channel) => channel_iteration(&version, channel).is_some(),
                None => version.pre.is_empty(),
            };
            if !matches_channel {
                continue;
            }
            // A unit still at its tagged version is part of this release only
            // when that tag marks HEAD, which is a retry of this release.
            // Otherwise it did not move and is not in the release set.
            let unmoved = version == current
                && !tag_targets_head(
                    &git,
                    &render_tag(&primary.template, id, &current.to_string()),
                )?;
            if unmoved {
                continue;
            }
            versions_by_release_unit.insert(id.clone(), version);
        }
        if versions_by_release_unit.is_empty() {
            return Err(Error::Validation(
                "no applied release is available to tag".to_owned(),
            ));
        }

        let release_unit_versions = versions_by_release_unit
            .iter()
            .map(|(id, version)| (id.clone(), version.to_string()))
            .collect::<BTreeMap<_, _>>();
        verify_version_projections(root, &config, &release_unit_versions)?;
        if channel.is_none() {
            refuse_omitted_intents(root, &config)?;
        }
        let plan = match plan_path {
            Some(path) => {
                supplied_release_plan(root, &config, &release_unit_versions, channel, path)?
            }
            None => recovered_release_plan(root, &config, &release_unit_versions, channel)?,
        };
        let versions = plan_versions(&plan)?;
        match existing_tag_set_digest(&git, &config, &versions, false)? {
            Some(existing) if existing != plan.digest => {
                return Err(Error::Validation(
                    "release plan disagrees with existing tag records".to_owned(),
                ));
            }
            _ => {}
        }
        Self::from_versions(root, &config, &versions, phase, false, &plan.digest)
    }

    /// Infer and plan initial annotated baseline tags.
    pub fn build_baseline(root: &Path, explicit: &BTreeMap<String, Version>) -> Result<Self> {
        let config = Config::load(root)?;
        check_physical_ownership(root, &config)?;
        let git = gix::discover(root)
            .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
        let versions = baseline_versions(root, &config, explicit, &|name, id, version| {
            is_established(&git, name, id, version, &config.contract)
        })?;
        let digest = match existing_tag_set_digest(&git, &config, &versions, true)? {
            Some(existing) => existing,
            None => baseline_digest(&config.contract, crate::VERSION, &versions)?,
        };
        Self::from_versions(root, &config, &versions, None, true, &digest)
    }

    fn from_versions(
        root: &Path,
        config: &Config,
        versions: &BTreeMap<String, String>,
        phase: Option<TagPhase>,
        baseline: bool,
        digest: &str,
    ) -> Result<Self> {
        let candidates = tag_candidates(config, versions);
        let selected = if baseline {
            candidates.clone()
        } else {
            candidates
                .iter()
                .filter(|(_, candidate)| candidate.required_phase == phase)
                .map(|(id, candidate)| (id.clone(), candidate.clone()))
                .collect::<BTreeMap<_, _>>()
        };
        if selected.is_empty() {
            return Err(Error::Validation(match phase {
                Some(phase) => format!("no release tags require --phase {phase}"),
                None => "no unphased release tags are available".to_owned(),
            }));
        }
        let order = order_tags(&selected)?;
        let repository = gix::discover(root)
            .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
        let head = repository
            .head_id()
            .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
            .detach();
        let mut tags = Vec::new();
        for id in order {
            let candidate = &selected[&id];
            if let Some(record) = read_tag_record(&repository, &candidate.name)? {
                validate_existing_candidate(
                    &candidate.name,
                    &record,
                    &id,
                    &candidate.version,
                    &config.contract,
                    digest,
                    baseline,
                    head,
                )?;
                continue;
            }
            if repository
                .try_find_reference(format!("refs/tags/{}", candidate.name).as_str())
                .map_err(|error| {
                    Error::Git(format!("failed to inspect tag {}: {error}", candidate.name))
                })?
                .is_some()
            {
                if baseline {
                    // Pre-Intentional history already marks this version. The
                    // baseline is established by that tag; do not retag it.
                    continue;
                }
                return Err(Error::Validation(format!(
                    "existing tag {} carries no annotated tag record",
                    candidate.name
                )));
            }
            for prerequisite in &candidate.prerequisites {
                if selected.contains_key(prerequisite) {
                    continue;
                }
                let prerequisite_name = candidates
                    .get(prerequisite)
                    .map(|entry| entry.name.as_str())
                    .ok_or_else(|| {
                        Error::Validation(format!(
                            "release tag {id} requires unavailable tag {prerequisite}"
                        ))
                    })?;
                verify_existing_prerequisite(
                    &repository,
                    prerequisite,
                    prerequisite_name,
                    head,
                    &config.contract,
                    digest,
                    &candidates[prerequisite].version,
                )?;
            }
            tags.push(PlannedTag {
                id: id.clone(),
                name: candidate.name.clone(),
                message: TagRecord::new(
                    &config.contract,
                    crate::VERSION,
                    digest,
                    &id,
                    &candidate.version,
                    baseline,
                )
                .encode()?,
            });
        }
        Ok(Self { tags })
    }

    /// Human-readable operations printed identically for dry and real runs.
    pub fn operations(&self) -> Vec<String> {
        self.tags
            .iter()
            .map(|tag| format!("create annotated tag {}", tag.name))
            .collect()
    }

    /// Create annotated tags at HEAD unless `dry_run` is enabled.
    pub fn apply(&self, root: &Path, dry_run: bool) -> Result<()> {
        if dry_run {
            return Ok(());
        }
        let repository = gix::discover(root)
            .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
        let head = repository
            .head_id()
            .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
            .detach();
        let head_commit = repository
            .find_object(head)
            .map_err(|error| Error::Git(format!("failed to read HEAD commit: {error}")))?
            .try_into_commit()
            .map_err(|error| Error::Git(format!("HEAD is not a commit: {error}")))?;
        let tagger = tagger_signature(&head_commit)?;
        for tag in &self.tags {
            repository
                .tag(
                    &tag.name,
                    head,
                    gix::object::Kind::Commit,
                    Some(tagger),
                    &tag.message,
                    gix::refs::transaction::PreviousValue::MustNotExist,
                )
                .map_err(|error| {
                    Error::Git(format!(
                        "failed to create annotated tag {}: {error}",
                        tag.name
                    ))
                })?;
        }
        Ok(())
    }
}

/// Refuse an applied release waiting for its tags at HEAD that omits an
/// intent pending before its version commit.
pub(crate) fn refuse_omitted_intents(root: &Path, config: &Config) -> Result<()> {
    let Some(waiting) = WaitingRelease::at_head(root, config)? else {
        return Ok(());
    };
    let repository = gix::discover(root)
        .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
    let omitted = waiting.omitted(&repository, &Intent::load_all(root, config)?)?;
    if omitted.is_empty() {
        return Ok(());
    }
    Err(waiting.omission_error(&omitted))
}

/// Every configured tag of the Release Units and workspace tags in `versions`,
/// keyed by canonical tag ID, rendered at its version.
pub(crate) fn tag_candidates(
    config: &Config,
    versions: &BTreeMap<String, String>,
) -> BTreeMap<String, TagCandidate> {
    let mut candidates = BTreeMap::<String, TagCandidate>::new();
    for (release_unit_id, version) in versions {
        let Some(release_unit) = config.release_units.get(release_unit_id) else {
            continue;
        };
        for (tag_id, tag) in &release_unit.tags {
            let canonical = Config::release_unit_tag_id(release_unit_id, tag_id);
            candidates.insert(
                canonical,
                TagCandidate {
                    name: render_tag(&tag.template, release_unit_id, version),
                    version: version.clone(),
                    required_phase: tag.require_phase,
                    prerequisites: tag.tag_after.clone(),
                },
            );
        }
    }
    for (tag_id, tag) in &config.workspace_tags {
        let canonical = Config::workspace_tag_id(tag_id);
        let Some(version) = versions.get(&canonical) else {
            continue;
        };
        candidates.insert(
            canonical,
            TagCandidate {
                name: render_tag(&tag.template, tag_id, version),
                version: version.clone(),
                required_phase: tag.require_phase,
                prerequisites: tag.tag_after.clone(),
            },
        );
    }
    candidates
}

/// The complete baseline set at HEAD: every Release Unit and canonical
/// workspace tag ID whose current tag `established` does not report as
/// established by a tag record, at the version a matching tag, its
/// projections, or `explicit` supplies. `established` receives the tag name,
/// canonical tag ID, and version of each stream's current tag.
pub(crate) fn baseline_versions(
    root: &Path,
    config: &Config,
    explicit: &BTreeMap<String, Version>,
    established: &dyn Fn(&str, &str, &str) -> Result<bool>,
) -> Result<BTreeMap<String, String>> {
    let repository = VersionRepository::discover(root)?;
    let mut versions = BTreeMap::new();
    for (id, release_unit) in &config.release_units {
        let (primary_id, primary) = config.primary_tag(id)?;
        if repository.has_matching_tag(id, &primary.template)? {
            let version = repository
                .current_version(id, &primary.template)?
                .to_string();
            if !established(
                &render_tag(&primary.template, id, &version),
                &Config::release_unit_tag_id(id, primary_id),
                &version,
            )? {
                versions.insert(id.clone(), version);
            }
            continue;
        }
        let mut evidence = Vec::new();
        for projection in &release_unit.projections {
            if projection.mode == ProjectionMode::None || projection.adapter == Adapter::Go {
                continue;
            }
            let relative = projection.file.workspace_path(&release_unit.path);
            let text = read_contained(root, &relative)?;
            evidence.push((
                relative.clone(),
                read_projection_version(root, &relative, projection, &text)?,
            ));
        }
        let version = match (evidence.first(), explicit.get(id)) {
            (None, None) => {
                return Err(Error::Validation(format!(
                    "tag-only release unit {id} requires --version {id}=X.Y.Z"
                )))
            }
            (None, Some(version)) => version.clone(),
            (Some((_, first)), explicit_version) => {
                if evidence.iter().any(|(_, version)| version != first) {
                    let detail = evidence
                        .iter()
                        .map(|(path, version)| format!("{}={version}", path.display()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Err(Error::Validation(format!(
                        "baseline projections disagree for {id}: {detail}"
                    )));
                }
                let inferred = Version::parse(first)?;
                if explicit_version.is_some_and(|version| version != &inferred) {
                    return Err(Error::Validation(format!(
                        "explicit baseline for {id} disagrees with projection evidence {inferred}"
                    )));
                }
                inferred
            }
        };
        versions.insert(id.clone(), version.to_string());
    }
    for (id, tag) in &config.workspace_tags {
        let canonical = Config::workspace_tag_id(id);
        if repository.has_matching_tag(id, &tag.template)? {
            let version = repository.current_version(id, &tag.template)?.to_string();
            if !established(
                &render_tag(&tag.template, id, &version),
                &canonical,
                &version,
            )? {
                versions.insert(canonical, version);
            }
            continue;
        }
        let version = explicit.get(&canonical).ok_or_else(|| {
            Error::Validation(format!(
                "workspace tag {id} requires --version {canonical}=X.Y.Z"
            ))
        })?;
        versions.insert(canonical, version.to_string());
    }
    if versions.is_empty() {
        return Err(Error::Validation(
            "every release unit and workspace tag is already established by a tag record; nothing to baseline"
                .to_owned(),
        ));
    }
    Ok(versions)
}

#[allow(clippy::too_many_arguments)]
fn validate_existing_candidate(
    name: &str,
    record: &ParsedTagRecord,
    id: &str,
    version: &str,
    contract: &str,
    digest: &str,
    baseline: bool,
    head: gix::ObjectId,
) -> Result<()> {
    if record.target != head {
        return Err(Error::Validation(format!(
            "existing tag {name} targets a different commit"
        )));
    }
    let record = &record.record;
    for (field, matches) in [
        ("tag-id", record.tag_id == id),
        ("version", record.version == version),
        ("contract", record.contract == contract),
        ("plan-digest", record.plan_digest == digest),
        ("baseline", record.baseline == baseline),
    ] {
        if !matches {
            return Err(Error::Validation(format!(
                "existing tag {name} has unexpected {field}"
            )));
        }
    }
    Ok(())
}

/// Require every version-bearing projection of each Release Unit in
/// `versions` to read that unit's version.
pub(crate) fn verify_version_projections(
    root: &Path,
    config: &Config,
    versions: &BTreeMap<String, String>,
) -> Result<()> {
    for (id, release_unit) in &config.release_units {
        let Some(expected) = versions.get(id) else {
            continue;
        };
        for projection in &release_unit.projections {
            if projection.mode == ProjectionMode::None || projection.adapter == Adapter::Go {
                continue;
            }
            let relative = projection.file.workspace_path(&release_unit.path);
            let text = read_contained(root, &relative)?;
            let actual = read_projection_version(root, &relative, projection, &text)?;
            if &actual != expected {
                return Err(Error::Validation(format!(
                    "release unit {id} projection {} is {actual}, applied release is {expected}",
                    relative.display()
                )));
            }
        }
    }
    Ok(())
}

fn existing_tag_set_digest(
    repository: &gix::Repository,
    config: &Config,
    versions: &BTreeMap<String, String>,
    baseline: bool,
) -> Result<Option<String>> {
    let head = repository
        .head_id()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
        .detach();
    let mut digest = None;
    for (release_unit_id, release_unit) in &config.release_units {
        let Some(version) = versions.get(release_unit_id) else {
            continue;
        };
        for (tag_id, tag) in &release_unit.tags {
            let id = Config::release_unit_tag_id(release_unit_id, tag_id);
            collect_existing_digest(
                repository,
                &render_tag(&tag.template, release_unit_id, version),
                &id,
                version,
                &config.contract,
                head,
                baseline,
                &mut digest,
            )?;
        }
    }
    for (tag_id, tag) in &config.workspace_tags {
        let id = Config::workspace_tag_id(tag_id);
        let Some(version) = versions.get(&id) else {
            continue;
        };
        collect_existing_digest(
            repository,
            &render_tag(&tag.template, tag_id, version),
            &id,
            version,
            &config.contract,
            head,
            baseline,
            &mut digest,
        )?;
    }
    Ok(digest)
}

fn existing_head_release_digest(
    repository: &gix::Repository,
    config: &Config,
) -> Result<Option<String>> {
    let head = repository
        .head_id()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
        .detach();
    let mut canonical_ids = config
        .release_units
        .iter()
        .flat_map(|(release_unit_id, release_unit)| {
            release_unit
                .tags
                .keys()
                .map(|tag_id| Config::release_unit_tag_id(release_unit_id, tag_id))
        })
        .collect::<BTreeSet<_>>();
    canonical_ids.extend(
        config
            .workspace_tags
            .keys()
            .map(|tag_id| Config::workspace_tag_id(tag_id)),
    );
    let references = repository
        .references()
        .map_err(|error| Error::Git(format!("failed to read references: {error}")))?;
    let tags = references
        .tags()
        .map_err(|error| Error::Git(format!("failed to read tags: {error}")))?;
    let mut digest = None;
    for mut reference in tags.flatten() {
        let name = reference.name().shorten().to_string();
        let target = reference
            .peel_to_id()
            .map_err(|error| Error::Git(format!("failed to peel tag {name}: {error}")))?
            .detach();
        // Only tags at HEAD can belong to this release; a tag elsewhere is not
        // decoded, so its message cannot stop this release.
        if target != head {
            continue;
        }
        let Some(record) = read_tag_record(repository, &name)? else {
            continue;
        };
        let relevant = record.record.contract == config.contract
            && !record.record.baseline
            && canonical_ids.contains(&record.record.tag_id);
        if !relevant {
            continue;
        }
        let record_digest = record.record.plan_digest;
        if digest
            .as_ref()
            .is_some_and(|existing| existing != &record_digest)
        {
            return Err(Error::Validation(
                "existing release tags at HEAD disagree on plan-digest".to_owned(),
            ));
        }
        digest = Some(record_digest);
    }
    Ok(digest)
}

fn verify_plan_generator(generator: &Generator) -> Result<()> {
    if generator.tool != "intentional" {
        return Err(Error::Validation(format!(
            "release plan generator tool {} is not intentional",
            generator.tool
        )));
    }
    let version = Version::parse(&generator.version).map_err(|error| {
        Error::Validation(format!(
            "release plan generator version {} is not valid SemVer: {error}",
            generator.version
        ))
    })?;
    let current = Version::parse(crate::VERSION)?;
    if version > current {
        return Err(Error::Validation(format!(
            "release plan generator {} is newer than intentional {}",
            generator.version,
            crate::VERSION
        )));
    }
    Ok(())
}

fn supplied_release_plan(
    root: &Path,
    config: &Config,
    versions: &BTreeMap<String, String>,
    channel: Option<&str>,
    path: &Path,
) -> Result<ReleasePlan> {
    let text = std::fs::read_to_string(path).map_err(|error| Error::io(path, error))?;
    let plan = ReleasePlan::decode(&text)
        .map_err(|error| error.in_document(path.display().to_string()))?;
    if plan.contract != config.contract {
        return Err(Error::Validation(format!(
            "release plan contract {} does not match workspace {}",
            plan.contract, config.contract
        )));
    }
    verify_plan_generator(&plan.generator)?;
    if plan.channel.as_deref() != channel {
        return Err(Error::Validation(
            "release plan channel does not match tag invocation".to_owned(),
        ));
    }
    verify_plan_release_unit_versions(versions, &plan)?;
    verify_materialized_release(root, config, &plan)?;
    let repository = gix::discover(root)
        .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
    let partial_digest = existing_head_release_digest(&repository, config)?;
    let plan_versions = plan_versions(&plan)?;
    match existing_tag_set_digest(&repository, config, &plan_versions, false)? {
        Some(existing) if existing != plan.digest => {
            return Err(Error::Validation(
                "supplied release plan disagrees with existing tag records".to_owned(),
            ));
        }
        Some(_) => {}
        None => {
            let excluded_target = match partial_digest {
                Some(_) => Some(
                    repository
                        .head_id()
                        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
                        .detach(),
                ),
                None => None,
            };
            // A plan from Intentional 0.5.0 or earlier replaced a release
            // waiting for its tags instead of folding it. When folding and
            // replacing cover different intents, the plan must be the one
            // the release commit materializes.
            let mut candidates = Vec::new();
            for &fold in fold_semantics(&plan.generator.version) {
                candidates.push((
                    fold,
                    release_inputs(root, config, &repository, versions, channel, fold)?,
                ));
            }
            if candidates
                .iter()
                .any(|(_, inputs)| inputs.0.len() != candidates[0].1 .0.len())
            {
                let Some(fold) = materialized_fold(&repository, &candidates[0].1, channel)? else {
                    return Err(Error::Validation(
                        "supplied release plan cannot be matched to the release commit: folding and replacing the release waiting for its tags cover different intents, and the commit materializes neither; restore the changelog and projections `intentional apply` wrote".to_owned(),
                    ));
                };
                candidates.retain(|(candidate, _)| *candidate == fold);
            }
            let mut matched = false;
            for (_, (intents, source)) in candidates {
                if let Some(supplied) = &plan.source {
                    if source.as_ref() != Some(supplied) {
                        return Err(Error::Validation(match source {
                            Some(source) => format!(
                                "supplied release plan source {} is not {}, the commit the release was planned from",
                                supplied.commit, source.commit
                            ),
                            None => format!(
                                "supplied release plan source {} is not the commit the release was planned from; the release commit has no parent",
                                supplied.commit
                            ),
                        }));
                    }
                }
                let expected = ReleasePlan::from_inputs_before(
                    root,
                    config,
                    &intents,
                    channel,
                    excluded_target,
                    Some(plan.generator.version.as_str()),
                    None,
                )?
                .with_optional_members_of(&plan)?;
                if expected == plan {
                    matched = true;
                    break;
                }
            }
            if !matched {
                return Err(Error::Validation(
                    "supplied release plan does not match the release recovered from intents"
                        .to_owned(),
                ));
            }
        }
    }
    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
fn collect_existing_digest(
    repository: &gix::Repository,
    name: &str,
    expected_id: &str,
    expected_version: &str,
    expected_contract: &str,
    expected_target: gix::ObjectId,
    expected_baseline: bool,
    digest: &mut Option<String>,
) -> Result<()> {
    let Some(record) = read_tag_record(repository, name)? else {
        return Ok(());
    };
    for (field, matches) in [
        ("tag-id", record.record.tag_id == expected_id),
        ("version", record.record.version == expected_version),
        ("contract", record.record.contract == expected_contract),
        ("baseline", record.record.baseline == expected_baseline),
    ] {
        if !matches {
            return Err(Error::Validation(format!(
                "release tag {name} has unexpected {field}"
            )));
        }
    }
    if record.target != expected_target {
        return Err(Error::Validation(format!(
            "release tag {name} targets a different commit"
        )));
    }
    let record_digest = record.record.plan_digest;
    if digest
        .as_ref()
        .is_some_and(|digest| digest != &record_digest)
    {
        return Err(Error::Validation(
            "existing release tags disagree on plan-digest".to_owned(),
        ));
    }
    *digest = Some(record_digest);
    Ok(())
}

fn recovered_release_plan(
    root: &Path,
    config: &Config,
    versions: &BTreeMap<String, String>,
    channel: Option<&str>,
) -> Result<ReleasePlan> {
    let repository = gix::discover(root)
        .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
    let (intents, source) = recovered_inputs(root, config, &repository, versions, channel)?;
    let partial_digest = existing_head_release_digest(&repository, config)?;
    let excluded_target = match &partial_digest {
        Some(_) => Some(
            repository
                .head_id()
                .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
                .detach(),
        ),
        None => None,
    };
    let plan = ReleasePlan::from_inputs_before(
        root,
        config,
        &intents,
        channel,
        excluded_target,
        None,
        source,
    )?;
    if partial_digest
        .as_ref()
        .is_some_and(|digest| digest != &plan.digest)
    {
        return Err(Error::Validation(
            "existing tag records disagree with the recovered release plan".to_owned(),
        ));
    }
    verify_plan_release_unit_versions(versions, &plan)?;
    verify_materialized_release(root, config, &plan)?;
    Ok(plan)
}

/// The intents and source of the release at HEAD, recovered without its
/// plan. A final release folds the waiting release beneath it, unless HEAD
/// materializes the release that replaced it instead, as Intentional 0.5.0
/// and earlier applied it; then that release is the one to tag.
fn recovered_inputs(
    root: &Path,
    config: &Config,
    repository: &gix::Repository,
    versions: &BTreeMap<String, String>,
    channel: Option<&str>,
) -> Result<(Vec<Intent>, Option<PlanSource>)> {
    let folded = release_inputs(root, config, repository, versions, channel, true)?;
    if channel.is_some() {
        return Ok(folded);
    }
    let replaced = release_inputs(root, config, repository, versions, channel, false)?;
    // Folding covers every intent replacing does, and more when they differ.
    if folded.0.len() == replaced.0.len() {
        return Ok(folded);
    }
    Ok(match materialized_fold(repository, &folded, channel)? {
        Some(false) => replaced,
        _ => folded,
    })
}

/// Whether HEAD materializes the release rebuilt from the source of
/// `inputs` by folding (`true`) or by replacing (`false`) a release waiting
/// for its tags, trying folding first; `None` when it materializes neither.
fn materialized_fold(
    repository: &gix::Repository,
    inputs: &(Vec<Intent>, Option<PlanSource>),
    channel: Option<&str>,
) -> Result<Option<bool>> {
    let Some(source) = &inputs.1 else {
        return Ok(None);
    };
    let source = gix::ObjectId::from_hex(source.commit.as_bytes()).map_err(|error| {
        Error::Git(format!("invalid release source {}: {error}", source.commit))
    })?;
    let head = repository
        .head_id()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
        .detach();
    let checkout = Checkout::of(repository, source)?;
    for fold in [true, false] {
        let Ok(apply) = ApplyResult::build_released(checkout.root(), channel, fold) else {
            continue;
        };
        if materialization_differences(repository, head, &apply)?.is_empty() {
            return Ok(Some(fold));
        }
    }
    Ok(None)
}

/// The intents and source a release commit was planned from. The release
/// commit materializes a plan computed from its parent: the commit before the
/// one that deleted the intents, or, for a channel release, which keeps its
/// intents, the commit before the one that materialized the release versions.
/// With `fold`, a final release whose parent is itself an applied release
/// waiting for its tags folded that release, so its intents include that
/// release's.
fn release_inputs(
    root: &Path,
    config: &Config,
    repository: &gix::Repository,
    versions: &BTreeMap<String, String>,
    channel: Option<&str>,
    fold: bool,
) -> Result<(Vec<Intent>, Option<PlanSource>)> {
    let (intents, source_commit) = match channel {
        Some(_) => (
            Intent::load_all(root, config)?,
            materialized_release_parent(repository, config, versions)?,
        ),
        None => {
            let (intents, parent) = recover_deleted_intents(root, config)?;
            let folded = if fold {
                let boundaries = release_boundaries(root, config)?;
                WaitingRelease::at(repository, config, &boundaries, parent)?
            } else {
                None
            };
            let intents = match folded {
                Some(folded) => merge_intents(intents, folded.consumed),
                None => intents,
            };
            (intents, Some(parent))
        }
    };
    let source = source_commit
        .map(|commit| PlanSource::of_commit(repository, commit))
        .transpose()?;
    Ok((intents, source))
}

fn plan_versions(plan: &ReleasePlan) -> Result<BTreeMap<String, String>> {
    let mut planned_versions = BTreeMap::new();
    for tag in &plan.tags {
        let key = tag.release_unit.as_ref().unwrap_or(&tag.id);
        if let Some(existing) = planned_versions.insert(key.clone(), tag.version.clone()) {
            if existing != tag.version {
                return Err(Error::Validation(format!(
                    "release plan has conflicting versions for {key}"
                )));
            }
        }
    }
    Ok(planned_versions)
}

fn verify_plan_release_unit_versions(
    versions: &BTreeMap<String, String>,
    plan: &ReleasePlan,
) -> Result<()> {
    let planned_versions = plan_versions(plan)?;
    let planned_release_units = planned_versions
        .into_iter()
        .filter(|(id, _)| !id.starts_with("workspace/"))
        .collect::<BTreeMap<_, _>>();
    if &planned_release_units != versions {
        return Err(Error::Validation(format!(
            "applied release does not match recovered release plan: expected {planned_release_units:?}, found {versions:?}"
        )));
    }
    Ok(())
}

fn verify_materialized_release(root: &Path, config: &Config, plan: &ReleasePlan) -> Result<()> {
    for planned in &plan.release_units {
        let release_unit = &config.release_units[&planned.id];
        let changelog = read_contained(root, &release_unit.path.join("CHANGELOG.md"))?;
        if leading_changelog_version(&changelog)?
            .as_ref()
            .map(Version::to_string)
            != Some(planned.new_version.clone())
        {
            return Err(Error::Validation(format!(
                "{} leading changelog version does not match recovered plan {}",
                planned.id, planned.new_version
            )));
        }
        for projection in &release_unit.projections {
            if projection.mode == ProjectionMode::None || projection.adapter == Adapter::Go {
                continue;
            }
            let relative = projection.file.workspace_path(&release_unit.path);
            let text = read_contained(root, &relative)?;
            let actual = read_projection_version(root, &relative, projection, &text)?;
            if actual != planned.new_version {
                return Err(Error::Validation(format!(
                    "{} projection {} is {actual}, recovered plan requires {}",
                    planned.id,
                    relative.display(),
                    planned.new_version
                )));
            }
        }
    }
    Ok(())
}

/// Parent of the first-parent commit that materialized the release: walking
/// back from HEAD, the first commit whose parent does not lead a releasing
/// unit's changelog with that unit's release version. `None` when the
/// materializing commit has no parent.
pub(crate) fn materialized_release_parent(
    repository: &gix::Repository,
    config: &Config,
    versions: &BTreeMap<String, String>,
) -> Result<Option<gix::ObjectId>> {
    let (release_unit_id, version) = versions
        .iter()
        .next()
        .ok_or_else(|| Error::Validation("no applied release is available to tag".to_owned()))?;
    let changelog = config
        .release_units
        .get(release_unit_id)
        .ok_or_else(|| Error::Validation(format!("unknown release unit {release_unit_id}")))?
        .path
        .components()
        .filter(|component| matches!(component, std::path::Component::Normal(_)))
        .collect::<std::path::PathBuf>()
        .join("CHANGELOG.md");
    let mut release = repository
        .head_commit()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD commit: {error}")))?;
    loop {
        let Some(parent_id) = release.parent_ids().next() else {
            return Ok(None);
        };
        let parent = parent_id
            .object()
            .map_err(|error| Error::Git(format!("failed to read release parent: {error}")))?
            .try_into_commit()
            .map_err(|error| Error::Git(format!("release parent is not a commit: {error}")))?;
        if changelog_version_at(&parent, &changelog)?.as_deref() != Some(version.as_str()) {
            return Ok(Some(parent.id));
        }
        release = parent;
    }
}

/// Leading changelog version of the file at `path` in `commit`, or `None` when
/// the file is absent or leads with no version.
pub(crate) fn changelog_version_at(
    commit: &gix::Commit<'_>,
    path: &Path,
) -> Result<Option<String>> {
    let tree = commit
        .tree()
        .map_err(|error| Error::Git(format!("failed to read commit tree: {error}")))?;
    let Some(entry) = tree
        .lookup_entry_by_path(path)
        .map_err(|error| Error::Git(format!("failed to look up {}: {error}", path.display())))?
    else {
        return Ok(None);
    };
    let object = entry
        .object()
        .map_err(|error| Error::Git(format!("failed to read {}: {error}", path.display())))?;
    let Ok(text) = std::str::from_utf8(&object.data) else {
        return Ok(None);
    };
    Ok(leading_changelog_version(text)
        .ok()
        .flatten()
        .map(|version| version.to_string()))
}

/// Intents deleted by the latest first-parent commit that deleted any, with
/// the id of that commit's parent, from which the release was planned.
pub(crate) fn recover_deleted_intents(
    root: &Path,
    config: &Config,
) -> Result<(Vec<Intent>, gix::ObjectId)> {
    let repository = gix::discover(root)
        .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
    let mut boundaries = release_tag_targets(root, config, &repository)?;
    let mut release = repository
        .head_commit()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD commit: {error}")))?;
    boundaries.remove(&release.id);
    let deleted = loop {
        if boundaries.contains(&release.id) {
            return Err(Error::Validation(
                "no commit since the latest release tags deletes Intentional intents; supply the sealed release plan"
                    .to_owned(),
            ));
        }
        let Some(parent_id) = release.parent_ids().next() else {
            return Err(Error::Validation(
                "no first-parent commit deletes Intentional intents; supply the sealed release plan"
                    .to_owned(),
            ));
        };
        let parent = parent_id
            .object()
            .map_err(|error| Error::Git(format!("failed to read release parent: {error}")))?
            .try_into_commit()
            .map_err(|error| Error::Git(format!("release parent is not a commit: {error}")))?;
        let deleted = deleted_intents_between(&parent, &release)?;
        if !deleted.is_empty() {
            break (deleted, parent.id);
        }
        release = parent;
    };
    let (deleted, source) = deleted;
    let intents = deleted
        .into_iter()
        .map(|(path, bytes)| {
            let text = std::str::from_utf8(&bytes).map_err(|error| {
                Error::Validation(format!(
                    "deleted intent {} is not UTF-8: {error}",
                    path.display()
                ))
            })?;
            Intent::parse(&path, text, config)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((intents, source))
}

fn release_tag_targets(
    root: &Path,
    config: &Config,
    repository: &gix::Repository,
) -> Result<BTreeSet<gix::ObjectId>> {
    let versions = VersionRepository::discover(root)?;
    let mut tags = Vec::new();
    for id in config.release_units.keys() {
        let (_, primary) = config.primary_tag(id)?;
        if versions.has_matching_tag(id, &primary.template)? {
            let version = versions.current_version(id, &primary.template)?;
            tags.push(render_tag(&primary.template, id, &version.to_string()));
        }
    }
    for (id, tag) in &config.workspace_tags {
        if versions.has_matching_tag(id, &tag.template)? {
            let version = versions.current_version(id, &tag.template)?;
            tags.push(render_tag(&tag.template, id, &version.to_string()));
        }
    }
    let mut targets = BTreeSet::new();
    for name in tags {
        let Some(mut reference) = repository
            .try_find_reference(format!("refs/tags/{name}").as_str())
            .map_err(|error| {
                Error::Git(format!("failed to inspect release tag {name}: {error}"))
            })?
        else {
            continue;
        };
        targets.insert(
            reference
                .peel_to_id()
                .map_err(|error| Error::Git(format!("failed to peel release tag {name}: {error}")))?
                .detach(),
        );
    }
    Ok(targets)
}

pub(crate) fn deleted_intents_between(
    parent: &gix::Commit<'_>,
    release: &gix::Commit<'_>,
) -> Result<Vec<(std::path::PathBuf, Vec<u8>)>> {
    let old_tree = parent
        .tree()
        .map_err(|error| Error::Git(format!("failed to read release parent tree: {error}")))?;
    let new_tree = release
        .tree()
        .map_err(|error| Error::Git(format!("failed to read release tree: {error}")))?;
    let mut deleted = Vec::new();
    let mut changes = old_tree
        .changes()
        .map_err(|error| Error::Git(format!("failed to configure release diff: {error}")))?;
    changes.options(|options| {
        options.track_rewrites(None);
    });
    changes
        .for_each_to_obtain_tree(&new_tree, |change| {
            if let gix::object::tree::diff::Change::Deletion { location, id, .. } = change {
                let path = std::path::PathBuf::from(String::from_utf8_lossy(location).into_owned());
                if path.starts_with(crate::intent::INTENTS_PATH)
                    && path.extension().is_some_and(|extension| extension == "md")
                {
                    let object = id.object()?;
                    deleted.push((path, object.data.clone()));
                }
            }
            Ok(gix::object::tree::diff::Action::Continue(()))
        })
        .map_err(|error| Error::Git(format!("failed to inspect release diff: {error}")))?;
    deleted.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(deleted)
}

/// Validate annotated release-unit tag sets without rewriting recoverable omissions.
pub fn tag_record_issues(root: &Path, config: &Config) -> Result<Vec<String>> {
    let versions = VersionRepository::discover(root)?;
    let repository = gix::discover(root)
        .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
    let mut issues = Vec::new();
    for (release_unit_id, release_unit) in &config.release_units {
        let (primary_id, primary) = config.primary_tag(release_unit_id)?;
        if !versions.has_matching_tag(release_unit_id, &primary.template)? {
            continue;
        }
        let version = versions.current_version(release_unit_id, &primary.template)?;
        let primary_name = render_tag(&primary.template, release_unit_id, &version.to_string());
        let Some(primary_record) = read_tag_record(&repository, &primary_name)? else {
            // Lightweight history predating contract-aware records remains readable.
            continue;
        };
        let primary = &primary_record.record;
        for (field, matches) in [
            (
                "tag-id",
                primary.tag_id == Config::release_unit_tag_id(release_unit_id, primary_id),
            ),
            ("version", primary.version == version.to_string()),
        ] {
            if !matches {
                issues.push(format!(
                    "release unit {release_unit_id} primary tag {primary_name} has unexpected {field}"
                ));
            }
        }
        // A record keeps the contract it was created under. Records from
        // before an `init` upgrade carry contract-1 and stay valid history.
        if primary.contract != config.contract && primary.contract != crate::config::CONTRACT_1 {
            issues.push(format!(
                "release unit {release_unit_id} primary tag {primary_name} has unexpected contract"
            ));
        }
        for (tag_id, tag) in &release_unit.tags {
            let name = render_tag(&tag.template, release_unit_id, &version.to_string());
            let Some(record) = read_tag_record(&repository, &name)? else {
                issues.push(format!(
                    "release unit {release_unit_id} is missing annotated projection tag {name} for {version}"
                ));
                continue;
            };
            if record.record.tag_id != Config::release_unit_tag_id(release_unit_id, tag_id) {
                issues.push(format!(
                    "release unit {release_unit_id} tag {name} has unexpected tag-id"
                ));
            }
            for (field, matches) in [
                ("contract", record.record.contract == primary.contract),
                ("generator", record.record.generator == primary.generator),
                (
                    "plan-digest",
                    record.record.plan_digest == primary.plan_digest,
                ),
                ("version", record.record.version == primary.version),
            ] {
                if !matches {
                    issues.push(format!(
                        "release unit {release_unit_id} tag {name} disagrees with primary tag {primary_name} on {field}"
                    ));
                }
            }
            if record.target != primary_record.target {
                issues.push(format!(
                    "release unit {release_unit_id} tag {name} targets a different commit than {primary_name}"
                ));
            }
        }
    }
    Ok(issues)
}

struct ParsedTagRecord {
    /// Commit the tag peels to.
    target: gix::ObjectId,
    record: TagRecord,
}

fn read_tag_record(repository: &gix::Repository, name: &str) -> Result<Option<ParsedTagRecord>> {
    let Some(mut reference) = repository
        .try_find_reference(format!("refs/tags/{name}").as_str())
        .map_err(|error| Error::Git(format!("failed to inspect tag {name}: {error}")))?
    else {
        return Ok(None);
    };
    let object_id = reference
        .try_id()
        .ok_or_else(|| Error::Validation(format!("tag {name} is symbolic")))?
        .detach();
    let target = reference
        .peel_to_id()
        .map_err(|error| Error::Git(format!("failed to peel tag {name}: {error}")))?
        .detach();
    let object = repository
        .find_object(object_id)
        .map_err(|error| Error::Git(format!("failed to read tag {name}: {error}")))?;
    let Ok(tag) = object.try_into_tag() else {
        return Ok(None);
    };
    let decoded = tag
        .decode()
        .map_err(|error| Error::Git(format!("failed to decode tag {name}: {error}")))?;
    let message = decoded.message.to_string();
    if !TagRecord::is_claimed_by(&message) {
        // Pre-Intentional history: an annotated tag with no tag record field
        // at all is tolerated exactly like a lightweight tag.
        return Ok(None);
    }
    let record = TagRecord::decode(&message).map_err(|error| match error {
        Error::Validation(reason) => Error::Validation(format!("annotated tag {name}: {reason}")),
        other => other.in_document(format!("of annotated tag {name}")),
    })?;
    if record
        .target
        .as_ref()
        .is_some_and(|recorded| gix::ObjectId::from_hex(recorded.as_bytes()).ok() != Some(target))
    {
        return Err(Error::Validation(format!(
            "annotated tag {name} records a target other than the commit it tags"
        )));
    }
    Ok(Some(ParsedTagRecord { target, record }))
}

/// Whether tag `name` carries a tag record that a baseline must leave alone:
/// a non-baseline tag record, or a baseline tag record on an earlier commit. A
/// baseline tag record at HEAD is a retry and stays in the baseline set;
/// pre-Intentional history carries no tag record and stays as well. A tag
/// record whose identity does not match the tag it occupies is refused.
fn is_established(
    repository: &gix::Repository,
    name: &str,
    expected_id: &str,
    expected_version: &str,
    expected_contract: &str,
) -> Result<bool> {
    let Some(record) = read_tag_record(repository, name)? else {
        return Ok(false);
    };
    for (field, matches) in [
        ("tag-id", record.record.tag_id == expected_id),
        ("version", record.record.version == expected_version),
    ] {
        if !matches {
            return Err(Error::Validation(format!(
                "release tag {name} has unexpected {field}"
            )));
        }
    }
    // A record created under contract-1 before an `init` upgrade is
    // established history; it is never recreated under the new contract.
    if record.record.contract == crate::config::CONTRACT_1
        && expected_contract != crate::config::CONTRACT_1
    {
        return Ok(true);
    }
    if record.record.contract != expected_contract {
        return Err(Error::Validation(format!(
            "release tag {name} has unexpected contract"
        )));
    }
    let baseline = record.record.baseline;
    let head = repository
        .head_id()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
        .detach();
    Ok(!baseline || record.target != head)
}

/// Whether tag `name` exists and peels to the HEAD commit.
fn tag_targets_head(repository: &gix::Repository, name: &str) -> Result<bool> {
    let Some(mut reference) = repository
        .try_find_reference(format!("refs/tags/{name}").as_str())
        .map_err(|error| Error::Git(format!("failed to inspect tag {name}: {error}")))?
    else {
        return Ok(false);
    };
    let target = reference
        .peel_to_id()
        .map_err(|error| Error::Git(format!("failed to peel tag {name}: {error}")))?
        .detach();
    let head = repository
        .head_id()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
        .detach();
    Ok(target == head)
}

fn verify_existing_prerequisite(
    repository: &gix::Repository,
    prerequisite: &str,
    tag_name: &str,
    head: gix::ObjectId,
    contract: &str,
    digest: &str,
    version: &str,
) -> Result<()> {
    let record = read_tag_record(repository, tag_name)?.ok_or_else(|| {
        Error::Validation(format!(
            "missing prerequisite tag {prerequisite} or it is not annotated"
        ))
    })?;
    if record.target != head {
        return Err(Error::Validation(format!(
            "prerequisite tag {prerequisite} targets a different commit"
        )));
    }
    for (field, matches) in [
        ("contract", record.record.contract == contract),
        ("plan-digest", record.record.plan_digest == digest),
        ("tag-id", record.record.tag_id == prerequisite),
        ("version", record.record.version == version),
    ] {
        if !matches {
            return Err(Error::Validation(format!(
                "prerequisite tag {prerequisite} has unexpected {field}"
            )));
        }
    }
    Ok(())
}

fn order_tags(candidates: &BTreeMap<String, TagCandidate>) -> Result<Vec<String>> {
    fn visit(
        id: &str,
        candidates: &BTreeMap<String, TagCandidate>,
        visiting: &mut BTreeSet<String>,
        visited: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        if visited.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_owned()) {
            return Err(Error::Validation(format!("tag-order cycle includes {id}")));
        }
        for prerequisite in &candidates[id].prerequisites {
            if candidates.contains_key(prerequisite) {
                visit(prerequisite, candidates, visiting, visited, order)?;
            }
        }
        visiting.remove(id);
        visited.insert(id.to_owned());
        order.push(id.to_owned());
        Ok(())
    }
    let mut visiting = BTreeSet::new();
    let mut visited = BTreeSet::new();
    let mut order = Vec::new();
    for id in candidates.keys() {
        visit(id, candidates, &mut visiting, &mut visited, &mut order)?;
    }
    Ok(order)
}

fn tagger_signature<'a>(commit: &'a gix::Commit<'_>) -> Result<gix::actor::SignatureRef<'a>> {
    let committer = commit
        .committer()
        .map_err(|error| Error::Git(format!("failed to read committer signature: {error}")))?;
    Ok(gix::actor::SignatureRef {
        name: b"Intentional".into(),
        email: b"intentional@wyrd.company".into(),
        time: committer.time,
    })
}

pub(crate) fn render_tag(template: &str, id: &str, version: &str) -> String {
    template.replace("{id}", id).replace("{version}", version)
}

/// The release version of a release unit: its leading changelog version,
/// unless that is below the tag-derived current version. Above the current
/// version, it is an applied release that waits for its tag, and every
/// projection of the unit must hold it. An absent changelog means no release.
pub(crate) fn release_version(
    root: &Path,
    unit_path: &Path,
    current: &Version,
) -> Result<Option<Version>> {
    let changelog_path = contained(root, &unit_path.join("CHANGELOG.md"))?;
    let Ok(changelog) = std::fs::read_to_string(&changelog_path) else {
        return Ok(None);
    };
    Ok(leading_changelog_version(&changelog)?.filter(|version| version >= current))
}

fn leading_changelog_version(changelog: &str) -> Result<Option<Version>> {
    let Some(heading) = changelog.lines().find(|line| line.starts_with("## ")) else {
        return Ok(None);
    };
    Version::parse(heading.trim_start_matches("## ").trim())
        .map(Some)
        .map_err(Error::from)
}

fn channel_iteration(version: &Version, channel: &str) -> Option<u64> {
    let (name, iteration) = version.pre.as_str().split_once('.')?;
    (name == channel).then(|| iteration.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_leading_release_section() {
        let changelog = "# Changelog\n\n## 2.1.0\n\nNotes.\n\n## 2.0.0\n";
        assert_eq!(
            leading_changelog_version(changelog).expect("valid changelog"),
            Some(Version::new(2, 1, 0))
        );
    }

    #[test]
    fn accepts_compatible_prior_plan_generator() {
        let generator = Generator {
            tool: "intentional".to_owned(),
            version: "0.1.0".to_owned(),
        };
        verify_plan_generator(&generator).expect("older generator");
    }

    #[test]
    fn accepts_current_plan_generator() {
        let generator = Generator {
            tool: "intentional".to_owned(),
            version: crate::VERSION.to_owned(),
        };
        verify_plan_generator(&generator).expect("current generator");
    }

    #[test]
    fn rejects_non_intentional_plan_generator() {
        let generator = Generator {
            tool: "other-tool".to_owned(),
            version: "1.0.0".to_owned(),
        };
        let error = verify_plan_generator(&generator).expect_err("foreign tool");
        assert!(error.to_string().contains("is not intentional"));
    }

    #[test]
    fn rejects_malformed_plan_generator_version() {
        let generator = Generator {
            tool: "intentional".to_owned(),
            version: "not-semver".to_owned(),
        };
        let error = verify_plan_generator(&generator).expect_err("malformed version");
        assert!(error.to_string().contains("not valid SemVer"));
    }

    #[test]
    fn rejects_future_plan_generator_version() {
        let generator = Generator {
            tool: "intentional".to_owned(),
            version: "99.0.0".to_owned(),
        };
        let error = verify_plan_generator(&generator).expect_err("future version");
        assert!(error.to_string().contains("newer than intentional"));
    }
}
