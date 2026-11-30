// ---
// relationships:
//   implements: release-plan
// ---

//! Deterministic release planning, changelog rendering, and digest sealing.

use crate::config::Config;
use crate::contract_1::Interpretation;
use crate::error::{Error, Result};
use crate::intent::Intent;
use crate::model::{Bump, TagPhase, TagRole};
use crate::schema::{self, SchemaRecord};
use crate::version::{
    aggregate_bumps, aggregate_graduations, resolve_versions_with, VersionRepository,
};
use semver::{Prerelease, Version};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Release Plan schema identifier written into every plan.
pub const RELEASE_PLAN_SCHEMA: &str = "https://intentional.foo/schemas/0.3/release-plan";

/// The commit and tree a release plan was computed from.
///
/// Read it from [`ReleasePlan::source`]. Code outside this crate cannot build
/// it with a struct literal, so that a later member is not a breaking change:
///
/// ```compile_fail,E0639
/// use intentional_core::PlanSource;
///
/// fn source(commit: String, tree: String) -> PlanSource {
///     PlanSource { commit, tree }
/// }
/// ```
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlanSource {
    /// Source commit object id.
    pub commit: String,
    /// Tree object id of the source commit.
    pub tree: String,
}

impl PlanSource {
    /// Read the source identity of `commit` in `repository`.
    pub(crate) fn of_commit(repository: &gix::Repository, commit: gix::ObjectId) -> Result<Self> {
        let tree = repository
            .find_commit(commit)
            .map_err(|error| Error::Git(format!("failed to read source commit: {error}")))?
            .tree_id()
            .map_err(|error| Error::Git(format!("failed to read source tree: {error}")))?;
        Ok(Self {
            commit: commit.to_string(),
            tree: tree.to_string(),
        })
    }

    /// Source identity of HEAD, or `None` when the repository has no commit.
    pub(crate) fn at_head(root: &Path) -> Result<Option<Self>> {
        let repository = gix::discover(root)
            .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
        let head = repository
            .head()
            .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
            .id()
            .map(|id| id.detach());
        head.map(|commit| Self::of_commit(&repository, commit))
            .transpose()
    }
}

/// One release unit in a canonical release plan.
///
/// Read it from [`ReleasePlan::release_units`]. Code outside this crate cannot
/// build it with a struct literal, so that a later member is not a breaking
/// change:
///
/// ```compile_fail,E0639
/// use intentional_core::{Bump, PlanReleaseUnit};
///
/// fn unit(id: String, bump: Bump) -> PlanReleaseUnit {
///     PlanReleaseUnit {
///         id,
///         old_version: String::new(),
///         new_version: String::new(),
///         bump,
///         contributing_intent_ids: Vec::new(),
///         tag_ids: Vec::new(),
///         release_notes: String::new(),
///     }
/// }
/// ```
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlanReleaseUnit {
    /// Release-unit id.
    pub id: String,
    /// Latest final tag-derived version.
    pub old_version: String,
    /// Intent-derived release version, optionally with a channel suffix.
    pub new_version: String,
    /// Effective aggregate bump.
    pub bump: Bump,
    /// Whether this release graduates the release unit from `0.x` to `1.0.0`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub graduates: bool,
    /// Directly contributing intent ids.
    pub contributing_intent_ids: Vec<String>,
    /// Canonical ids of release-unit tags to create.
    pub tag_ids: Vec<String>,
    /// Deterministically rendered changelog section.
    pub release_notes: String,
}

/// Generator identity embedded inside the sealed payload.
///
/// Read it from [`ReleasePlan::generator`]. Code outside this crate cannot
/// build it with a struct literal, so that a later member is not a breaking
/// change:
///
/// ```compile_fail,E0639
/// use intentional_core::Generator;
///
/// fn generator(tool: String, version: String) -> Generator {
///     Generator { tool, version }
/// }
/// ```
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[non_exhaustive]
pub struct Generator {
    /// Tool name.
    pub tool: String,
    /// Tool version.
    pub version: String,
}

/// One annotated tag record in creation order.
///
/// Read it from [`ReleasePlan::tags`]. Code outside this crate cannot build it
/// with a struct literal, so that a later member is not a breaking change:
///
/// ```compile_fail,E0639
/// use intentional_core::PlanTag;
///
/// fn tag(id: String, name: String, version: String) -> PlanTag {
///     PlanTag {
///         id,
///         name,
///         version,
///         release_unit: None,
///         role: None,
///         require_phase: None,
///         tag_after: Vec::new(),
///     }
/// }
/// ```
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[non_exhaustive]
pub struct PlanTag {
    /// Canonical configuration tag id.
    pub id: String,
    /// Rendered Git tag name.
    pub name: String,
    /// Version recorded by the tag.
    pub version: String,
    /// Release-unit id for release-unit tags.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_unit: Option<String>,
    /// Release-unit tag role. Workspace tags have no release-unit role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<TagRole>,
    /// Required executor declaration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_phase: Option<TagPhase>,
    /// Canonical prerequisite tag ids.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tag_after: Vec<String>,
}

/// Canonical digest-bound release plan.
///
/// Compute a plan with [`ReleasePlan::build`] or [`ReleasePlan::from_inputs`],
/// or read one with [`ReleasePlan::decode`]. Code outside this crate cannot
/// build it with a struct literal, so that a later member is not a breaking
/// change:
///
/// ```compile_fail,E0639
/// use intentional_core::{Generator, PlanReleaseUnit, PlanTag, ReleasePlan};
///
/// fn plan(generator: Generator, units: Vec<PlanReleaseUnit>, tags: Vec<PlanTag>) -> ReleasePlan {
///     ReleasePlan {
///         schema: None,
///         digest: String::new(),
///         contract: String::new(),
///         generator,
///         source: None,
///         channel: None,
///         release_units: units,
///         tags,
///         tag_order: Vec::new(),
///     }
/// }
/// ```
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[non_exhaustive]
pub struct ReleasePlan {
    /// Release Plan schema identity. Plans written before this member existed omit it.
    #[serde(rename = "$schema", default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// SHA-256 digest of the canonical plan payload excluding this seal.
    pub digest: String,
    /// Interpretation contract used to compute the plan.
    pub contract: String,
    /// Generator identity included in the digest.
    pub generator: Generator,
    /// Commit and tree the plan was computed from. Absent without a commit and
    /// in plans written before this member existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PlanSource>,
    /// Optional release channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Changed release units ordered by id.
    pub release_units: Vec<PlanReleaseUnit>,
    /// All release-unit and workspace tags in canonical id order.
    pub tags: Vec<PlanTag>,
    /// Observable tag creation order derived only from `tag-after` edges.
    pub tag_order: Vec<String>,
}

#[derive(Serialize)]
struct PlanPayload<'a> {
    #[serde(rename = "$schema", skip_serializing_if = "Option::is_none")]
    schema: &'a Option<String>,
    contract: &'a str,
    generator: &'a Generator,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: &'a Option<PlanSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel: &'a Option<String>,
    release_units: &'a [PlanReleaseUnit],
    tags: &'a [PlanTag],
    tag_order: &'a [String],
}

/// One release note assigned to a semantic bump group.
///
/// Build it with [`ChangelogEntry::new`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ChangelogEntry {
    /// Section group.
    pub bump: Bump,
    /// Markdown changelog prose.
    pub text: String,
}

impl ChangelogEntry {
    /// An entry in the `bump` group with `text` as its prose.
    pub fn new(bump: Bump, text: impl Into<String>) -> Self {
        Self {
            bump,
            text: text.into(),
        }
    }
}

impl ReleasePlan {
    /// Build a release plan from workspace state. A final release folds the
    /// pending intents into an applied release that waits for its tags, so
    /// the plan covers that release's intents as well; a channel release
    /// refuses a release that still waits for its tags, as `apply` does.
    pub fn build(root: &Path, channel: Option<&str>) -> Result<Self> {
        let config = Config::load(root)?;
        let mut intents = Intent::load_all(root, &config)?;
        match channel {
            None => intents = crate::waiting::fold_pending(root, &config, &intents)?.0,
            Some(_) if !intents.is_empty() => {
                crate::waiting::refuse_waiting_release(root, &config, channel)?;
            }
            Some(_) => {}
        }
        Self::from_inputs(root, &config, &intents, channel)
    }

    /// Build a plan from already-loaded configuration and intents.
    pub fn from_inputs(
        root: &Path,
        config: &Config,
        intents: &[Intent],
        channel: Option<&str>,
    ) -> Result<Self> {
        let source = PlanSource::at_head(root)?;
        Self::from_inputs_before(root, config, intents, channel, None, None, source)
    }

    pub(crate) fn from_inputs_before(
        root: &Path,
        config: &Config,
        intents: &[Intent],
        channel: Option<&str>,
        excluded_target: Option<gix::ObjectId>,
        generator_version: Option<&str>,
        source: Option<PlanSource>,
    ) -> Result<Self> {
        Self::from_inputs_interpreted(
            root,
            config,
            intents,
            channel,
            excluded_target,
            generator_version,
            source,
            Interpretation::Current,
        )
    }

    /// Build the plan of a Release that `verify` rebuilds, under the
    /// interpretation it was made under.
    pub(crate) fn from_inputs_as(
        root: &Path,
        config: &Config,
        intents: &[Intent],
        channel: Option<&str>,
        interpretation: Interpretation,
    ) -> Result<Self> {
        let source = PlanSource::at_head(root)?;
        Self::from_inputs_interpreted(
            root,
            config,
            intents,
            channel,
            None,
            None,
            source,
            interpretation,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_inputs_interpreted(
        root: &Path,
        config: &Config,
        intents: &[Intent],
        channel: Option<&str>,
        excluded_target: Option<gix::ObjectId>,
        generator_version: Option<&str>,
        source: Option<PlanSource>,
        interpretation: Interpretation,
    ) -> Result<Self> {
        if channel.is_some_and(str::is_empty) {
            return Err(Error::Validation("channel must not be empty".to_owned()));
        }
        let repository = VersionRepository::discover(root)?;
        let declared = aggregate_bumps(intents.iter().map(|intent| &intent.release_units));
        let graduating = aggregate_graduations(intents.iter().map(|intent| &intent.graduates));
        let mut current_versions = BTreeMap::new();
        for id in config.release_units.keys() {
            let (_, primary) = config.primary_tag(id)?;
            let current = match excluded_target {
                Some(target) => repository.current_version_before(id, &primary.template, target)?,
                None => repository.current_version(id, &primary.template)?,
            };
            current_versions.insert(id.clone(), current);
        }
        interpretation.check_graduation(graduating.len())?;
        let resolved = resolve_versions_with(
            config,
            &declared,
            &graduating,
            &current_versions,
            interpretation.bump_fn(),
        )?;
        let changed: BTreeSet<_> = resolved
            .iter()
            .filter(|(_, versions)| versions.bump != Bump::None)
            .map(|(id, _)| id.clone())
            .collect();
        let mut versions = BTreeMap::new();
        for id in &changed {
            let (_, primary) = config.primary_tag(id)?;
            let current = resolved[id].current.clone();
            let base = resolved[id].next.clone();
            let release = match channel {
                Some(channel) => channel_version(
                    &repository,
                    id,
                    &primary.template,
                    &base,
                    channel,
                    excluded_target,
                )?,
                None => base,
            };
            versions.insert(id.clone(), (current, release));
        }

        let mut release_units = Vec::with_capacity(changed.len());
        for id in &changed {
            let (current, release) = &versions[id];
            let intent_ids = intents
                .iter()
                .filter(|intent| intent.release_units.contains_key(id))
                .map(|intent| intent.id.clone())
                .collect::<Vec<_>>();
            let effective = resolved
                .iter()
                .map(|(id, versions)| (id.clone(), versions.bump))
                .collect();
            let entries = note_entries(id, config, intents, &effective, &versions);
            let release_notes = render_changelog_section(release, resolved[id].graduates, &entries);
            release_units.push(PlanReleaseUnit {
                id: id.clone(),
                old_version: current.to_string(),
                new_version: release.to_string(),
                bump: resolved[id].bump,
                graduates: resolved[id].graduates,
                contributing_intent_ids: intent_ids,
                tag_ids: config.release_units[id]
                    .tags
                    .keys()
                    .map(|tag_id| Config::release_unit_tag_id(id, tag_id))
                    .collect(),
                release_notes,
            });
        }

        let channel = channel.map(str::to_owned);
        let mut tags = Vec::new();
        for release_unit in &release_units {
            let config_release_unit = &config.release_units[&release_unit.id];
            let version = Version::parse(&release_unit.new_version)?;
            for (tag_id, tag) in &config_release_unit.tags {
                tags.push(PlanTag {
                    id: Config::release_unit_tag_id(&release_unit.id, tag_id),
                    name: render_tag(&tag.template, &release_unit.id, &version),
                    version: version.to_string(),
                    release_unit: Some(release_unit.id.clone()),
                    role: Some(tag.role),
                    require_phase: tag.require_phase,
                    tag_after: tag.tag_after.clone(),
                });
            }
        }
        let highest_bump = release_units
            .iter()
            .map(|release_unit| release_unit.bump)
            .max()
            .unwrap_or(Bump::None);
        if highest_bump != Bump::None {
            for (tag_id, tag) in &config.workspace_tags {
                let current = match excluded_target {
                    Some(target) => {
                        repository.current_version_before(tag_id, &tag.template, target)?
                    }
                    None => repository.current_version(tag_id, &tag.template)?,
                };
                // Workspace tags are independent version lines. A release-unit
                // graduation is a major change for them, not a graduation.
                let base = interpretation.bump(&current, highest_bump);
                let version = match channel.as_deref() {
                    Some(channel) => channel_version(
                        &repository,
                        tag_id,
                        &tag.template,
                        &base,
                        channel,
                        excluded_target,
                    )?,
                    None => base,
                };
                tags.push(PlanTag {
                    id: Config::workspace_tag_id(tag_id),
                    name: render_tag(&tag.template, tag_id, &version),
                    version: version.to_string(),
                    release_unit: None,
                    role: None,
                    require_phase: tag.require_phase,
                    tag_after: tag.tag_after.clone(),
                });
            }
        }
        tags.sort_by(|left, right| left.id.cmp(&right.id));
        let tag_order = tag_order(&tags)?;
        let generator = Generator {
            tool: "intentional".to_owned(),
            version: generator_version.unwrap_or(crate::VERSION).to_owned(),
        };
        let mut plan = Self {
            schema: Some(RELEASE_PLAN_SCHEMA.to_owned()),
            digest: String::new(),
            contract: config.contract.clone(),
            generator,
            source,
            channel,
            release_units,
            tags,
            tag_order,
        };
        plan.digest = plan.payload_digest()?;
        Ok(plan)
    }

    /// Carry over the optional members as `supplied` records them and reseal.
    /// A plan written before `$schema` and `source` existed then compares
    /// equal to a reconstruction exactly when every other member agrees.
    pub(crate) fn with_optional_members_of(mut self, supplied: &Self) -> Result<Self> {
        if supplied.schema.is_none() {
            self.schema = None;
        }
        self.source = supplied.source.clone();
        self.digest = self.payload_digest()?;
        Ok(self)
    }

    /// Digests this plan would carry under `generator_version` in each shape a
    /// producer writes: with `$schema` and `source`, with neither (released
    /// `0.2.0`), and with `$schema` only (no commit to name).
    pub(crate) fn candidate_digests(&self, generator_version: &str) -> Result<Vec<String>> {
        let mut plan = self.clone();
        plan.generator.version = generator_version.to_owned();
        let mut digests = vec![plan.payload_digest()?];
        let schema = plan.schema.take();
        let source = plan.source.take();
        if schema.is_some() || source.is_some() {
            digests.push(plan.payload_digest()?);
        }
        if schema.is_some() && source.is_some() {
            plan.schema = schema;
            digests.push(plan.payload_digest()?);
        }
        Ok(digests)
    }

    fn payload_digest(&self) -> Result<String> {
        let payload = PlanPayload {
            schema: &self.schema,
            contract: &self.contract,
            generator: &self.generator,
            source: &self.source,
            channel: &self.channel,
            release_units: &self.release_units,
            tags: &self.tags,
            tag_order: &self.tag_order,
        };
        Ok(sha256_digest(canonical_json(&payload)?.as_bytes()))
    }

    /// Encode this plan as its canonical document: compact JSON with object
    /// keys sorted at every depth. The document must satisfy the published
    /// Release Plan schema.
    pub fn encode(&self) -> Result<String> {
        let document = serde_json::to_value(self)
            .map_err(|error| Error::Validation(format!("JSON serialization failed: {error}")))?;
        schema::validate(SchemaRecord::ReleasePlan, &document)?;
        canonical_json(&document)
    }

    /// Decode a Release Plan document. The document must satisfy the published
    /// Release Plan schema, and its digest must seal its payload.
    pub fn decode(text: &str) -> Result<Self> {
        let document: Value = serde_json::from_str(text)
            .map_err(|error| Error::Validation(format!("release plan is not JSON: {error}")))?;
        schema::validate(SchemaRecord::ReleasePlan, &document)?;
        let plan: Self = serde_json::from_value(document)
            .map_err(|error| Error::Validation(format!("invalid release plan: {error}")))?;
        plan.verify_digest()?;
        Ok(plan)
    }

    /// Verify that the embedded digest seals the complete plan payload.
    pub fn verify_digest(&self) -> Result<()> {
        let actual = self.payload_digest()?;
        if actual != self.digest {
            return Err(Error::Validation(format!(
                "release plan digest mismatch: expected {}, computed {actual}",
                self.digest
            )));
        }
        Ok(())
    }
}

/// Render the SHA-256 digest of `bytes` as `sha256:` followed by lowercase hex.
pub fn sha256_digest(bytes: &[u8]) -> String {
    format!("sha256:{}", lower_hex(&Sha256::digest(bytes)))
}

pub(crate) fn lower_hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(
        String::with_capacity(bytes.len() * 2),
        |mut output, byte| {
            let _ = write!(output, "{byte:02x}");
            output
        },
    )
}

#[cfg(test)]
mod schema_tests {
    #[test]
    fn published_release_plan_schema_carries_only_release_contracts() {
        let schema: serde_yaml::Value = serde_yaml::from_str(include_str!(
            "../../../docs/specifications/release-plan.schema.yml"
        ))
        .expect("release-plan schema parses");
        let required: Vec<&str> = schema["required"]
            .as_sequence()
            .expect("required release-plan fields")
            .iter()
            .filter_map(serde_yaml::Value::as_str)
            .collect();
        assert_eq!(
            required,
            [
                "digest",
                "contract",
                "generator",
                "release_units",
                "tags",
                "tag_order"
            ]
        );
        for field in [
            "workflow",
            "packages",
            "custom-release-gates",
            "release-units",
        ] {
            assert!(schema["properties"].get(field).is_none(), "{field}");
        }
        let release_unit = &schema["$defs"]["release-unit"];
        assert_eq!(
            release_unit["properties"]["id"]["$ref"].as_str(),
            Some("#/$defs/stable-id")
        );
        assert!(release_unit["properties"].get("release-record").is_none());
        assert!(release_unit["properties"].get("release_record").is_none());
        assert_eq!(
            schema["$defs"]["tag"]["properties"]["require_phase"]["$ref"].as_str(),
            Some("https://intentional.foo/schemas/0.2/config#/$defs/tag-phase")
        );
    }
}

/// Serialize a value as compact JSON with recursively sorted object keys.
pub fn canonical_json(value: &impl Serialize) -> Result<String> {
    let value = serde_json::to_value(value)
        .map_err(|error| Error::Validation(format!("JSON serialization failed: {error}")))?;
    let mut output = String::new();
    write_canonical(&value, &mut output)?;
    Ok(output)
}

fn write_canonical(value: &Value, output: &mut String) -> Result<()> {
    match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {
            output.push_str(&serde_json::to_string(value).map_err(|error| {
                Error::Validation(format!("JSON serialization failed: {error}"))
            })?);
        }
        Value::Array(values) => {
            output.push('[');
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_canonical(value, output)?;
            }
            output.push(']');
        }
        Value::Object(values) => {
            output.push('{');
            let mut keys = values.keys().collect::<Vec<_>>();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                output.push_str(&serde_json::to_string(key).map_err(|error| {
                    Error::Validation(format!("JSON key serialization failed: {error}"))
                })?);
                output.push(':');
                write_canonical(&values[key], output)?;
            }
            output.push('}');
        }
    }
    Ok(())
}

fn channel_version(
    repository: &VersionRepository,
    release_unit_id: &str,
    template: &str,
    base: &Version,
    channel: &str,
    excluded_target: Option<gix::ObjectId>,
) -> Result<Version> {
    let versions = match excluded_target {
        Some(target) => repository.all_versions_before(release_unit_id, template, target)?,
        None => repository.all_versions(release_unit_id, template)?,
    };
    let max_iteration = versions
        .into_iter()
        .filter(|version| {
            version.major == base.major
                && version.minor == base.minor
                && version.patch == base.patch
        })
        .filter_map(|version| parse_channel_iteration(&version, channel))
        .max()
        .unwrap_or(0);
    let mut version = base.clone();
    version.pre = Prerelease::new(&format!("{channel}.{}", max_iteration + 1))?;
    Ok(version)
}

fn parse_channel_iteration(version: &Version, channel: &str) -> Option<u64> {
    let (name, iteration) = version.pre.as_str().split_once('.')?;
    (name == channel).then(|| iteration.parse().ok()).flatten()
}

fn render_tag(template: &str, id: &str, version: &Version) -> String {
    template
        .replace("{id}", id)
        .replace("{version}", &version.to_string())
}

fn note_entries(
    release_unit_id: &str,
    config: &Config,
    intents: &[Intent],
    effective: &BTreeMap<String, Bump>,
    versions: &BTreeMap<String, (Version, Version)>,
) -> Vec<ChangelogEntry> {
    let mut entries = intents
        .iter()
        .filter_map(|intent| {
            intent
                .release_units
                .get(release_unit_id)
                .map(|bump| ChangelogEntry::new(*bump, intent.message.clone()))
        })
        .collect::<Vec<_>>();
    for dependency in &config.release_units[release_unit_id].depends_on {
        if effective[dependency] == Bump::None
            || !versions.contains_key(dependency)
            || !shares_ecosystem(config, release_unit_id, dependency)
        {
            continue;
        }
        entries.push(ChangelogEntry {
            bump: config.settings.internal_dependency_bump,
            text: format!(
                "Update internal dependency `{dependency}` to `{}`.",
                versions[dependency].1
            ),
        });
    }
    entries
}

fn shares_ecosystem(config: &Config, left: &str, right: &str) -> bool {
    config.release_units[left]
        .projections
        .iter()
        .any(|left_projection| {
            left_projection.adapter.ecosystem().is_some()
                && config.release_units[right]
                    .projections
                    .iter()
                    .any(|right_projection| {
                        left_projection.adapter.ecosystem() == right_projection.adapter.ecosystem()
                    })
        })
}

/// The group heading of each bump in a changelog section, in section order.
const CHANGELOG_GROUPS: [(Bump, &str); 3] = [
    (Bump::Major, "Breaking"),
    (Bump::Minor, "Features"),
    (Bump::Patch, "Fixes"),
];

/// The heading of the changelog section group that lists entries of `bump`.
pub(crate) fn changelog_group(bump: Bump) -> Option<&'static str> {
    CHANGELOG_GROUPS
        .iter()
        .find(|(group, _)| *group == bump)
        .map(|(_, heading)| *heading)
}

/// Render one deterministic CommonMark changelog section. A graduating
/// release states the graduation before its entries.
pub fn render_changelog_section(
    version: &Version,
    graduates: bool,
    entries: &[ChangelogEntry],
) -> String {
    let mut output = format!("## {version}\n");
    if graduates {
        output.push_str("\nGraduates from `0.x` to `1.0.0`.\n");
    }
    for (bump, heading) in CHANGELOG_GROUPS {
        let matching = entries
            .iter()
            .filter(|entry| entry.bump == bump)
            .collect::<Vec<_>>();
        if matching.is_empty() {
            continue;
        }
        output.push_str(&format!("\n### {heading}\n\n"));
        for entry in matching {
            output.push_str(&render_changelog_entry(&entry.text));
        }
    }
    output
}

/// Render the list item a changelog section gives the prose `text`.
pub(crate) fn render_changelog_entry(text: &str) -> String {
    let mut output = String::new();
    let mut lines = text.trim().lines();
    if let Some(first) = lines.next() {
        output.push_str("- ");
        output.push_str(first);
        output.push('\n');
    }
    for line in lines {
        output.push_str("  ");
        output.push_str(line);
        output.push('\n');
    }
    output
}

fn tag_order(tags: &[PlanTag]) -> Result<Vec<String>> {
    let by_id = tags
        .iter()
        .map(|tag| (tag.id.as_str(), tag))
        .collect::<BTreeMap<_, _>>();
    let mut visited = BTreeSet::new();
    let mut order = Vec::new();
    fn visit(
        id: &str,
        by_id: &BTreeMap<&str, &PlanTag>,
        visited: &mut BTreeSet<String>,
        order: &mut Vec<String>,
    ) -> Result<()> {
        if !visited.insert(id.to_owned()) {
            return Ok(());
        }
        for prerequisite in &by_id[id].tag_after {
            if !by_id.contains_key(prerequisite.as_str()) {
                return Err(Error::Validation(format!(
                    "release tag {id} requires {prerequisite}, which is not part of this release"
                )));
            }
            visit(prerequisite, by_id, visited, order)?;
        }
        order.push(id.to_owned());
        Ok(())
    }
    for id in by_id.keys() {
        visit(id, &by_id, &mut visited, &mut order)?;
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_keys_and_is_compact() {
        let first = BTreeMap::from([("z", 1), ("a", 2)]);
        let second = BTreeMap::from([("a", 2), ("z", 1)]);
        let first = canonical_json(&first).expect("canonical JSON");
        let second = canonical_json(&second).expect("canonical JSON");
        assert_eq!(first, r#"{"a":2,"z":1}"#);
        assert_eq!(first, second);
    }

    #[test]
    fn sha256_digest_renders_prefixed_lowercase_hex() {
        assert_eq!(
            sha256_digest(b"abc"),
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn digest_is_stable_for_same_payload() {
        let release_units = vec![PlanReleaseUnit {
            id: "sample".to_owned(),
            old_version: "1.0.0".to_owned(),
            new_version: "1.1.0".to_owned(),
            bump: Bump::Minor,
            graduates: false,
            contributing_intent_ids: vec!["clear-river-1234".to_owned()],
            tag_ids: vec!["release-unit/sample/primary".to_owned()],
            release_notes: "## 1.1.0\n".to_owned(),
        }];
        let generator = Generator {
            tool: "intentional".to_owned(),
            version: "1.0.0".to_owned(),
        };
        let tags = Vec::new();
        let order = Vec::new();
        let payload = PlanPayload {
            schema: &None,
            source: &None,
            contract: "contract-2",
            generator: &generator,
            channel: &None,
            release_units: &release_units,
            tags: &tags,
            tag_order: &order,
        };
        let json = canonical_json(&payload).expect("canonical payload");
        let first = sha256_digest(json.as_bytes());
        let second = sha256_digest(json.as_bytes());
        assert_eq!(first, second);
        assert_eq!(first.len(), "sha256:".len() + 64);
    }

    #[test]
    fn changelog_groups_breaking_features_and_fixes() {
        let entries = vec![
            ChangelogEntry {
                bump: Bump::Patch,
                text: "Correct a defect.".to_owned(),
            },
            ChangelogEntry {
                bump: Bump::Major,
                text: "Change a contract.".to_owned(),
            },
            ChangelogEntry {
                bump: Bump::Minor,
                text: "Add a capability.".to_owned(),
            },
        ];
        let rendered = render_changelog_section(&Version::new(2, 0, 0), false, &entries);
        assert_eq!(
            rendered,
            "## 2.0.0\n\n### Breaking\n\n- Change a contract.\n\n### Features\n\n- Add a capability.\n\n### Fixes\n\n- Correct a defect.\n"
        );
    }

    #[test]
    fn changelog_states_graduation_first() {
        let entries = vec![ChangelogEntry {
            bump: Bump::Major,
            text: "Declare the stable interface.".to_owned(),
        }];
        let rendered = render_changelog_section(&Version::new(1, 0, 0), true, &entries);
        assert_eq!(
            rendered,
            "## 1.0.0\n\nGraduates from `0.x` to `1.0.0`.\n\n### Breaking\n\n- Declare the stable interface.\n"
        );
    }
}
