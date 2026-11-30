// ---
// relationships:
//   implements: release-planning-and-records
// ---

//! An applied final release that waits for its tags.
//!
//! Applying a release removes its intent files, but the intents are consumed
//! only once tags establish the release. Until then, the next `apply` folds
//! the intents still pending into the waiting release.

use crate::config::Config;
use crate::error::{Error, Result};
use crate::intent::{Intent, INTENTS_PATH};
use crate::tag::{changelog_version_at, deleted_intents_between, render_tag};
use crate::version::VersionRepository;
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// An applied final release that no release tag establishes yet.
#[derive(Debug)]
pub(crate) struct WaitingRelease {
    /// The latest first-parent commit that applied the release.
    pub(crate) version_commit: gix::ObjectId,
    /// The parent of `version_commit`, from which that apply was planned.
    pub(crate) source: gix::ObjectId,
    /// Every intent the release has removed since the latest release tags,
    /// through each apply folded into it, in filename order.
    pub(crate) consumed: Vec<Intent>,
    /// The version each Release Unit of the release leads its changelog with.
    pub(crate) versions: BTreeMap<String, Version>,
}

impl WaitingRelease {
    /// The release waiting for its tags at HEAD of the repository at `root`.
    pub(crate) fn at_head(root: &Path, config: &Config) -> Result<Option<Self>> {
        let repository = gix::discover(root)
            .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
        let Some(head) = repository
            .head()
            .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
            .id()
            .map(|id| id.detach())
        else {
            return Ok(None);
        };
        let boundaries = release_boundaries(root, config)?;
        Self::at(&repository, config, &boundaries, head)
    }

    /// The release waiting for its tags at `commit`. Walking first parents
    /// back from `commit` and stopping at a commit in `boundaries`, the
    /// version commit is the first that removes intents and rewrites the
    /// changelog of a Release Unit to lead with a final version; a commit
    /// that only withdraws intents is passed over. The release waits when
    /// `commit` still leads with a version that commit applied. A release
    /// whose source is itself a waiting release folded it, so its consumed
    /// intents include that release's.
    pub(crate) fn at(
        repository: &gix::Repository,
        config: &Config,
        boundaries: &BTreeSet<gix::ObjectId>,
        commit: gix::ObjectId,
    ) -> Result<Option<Self>> {
        let examined = find_commit(repository, commit)?;
        let mut release = examined.clone();
        let (parent, deleted, applied) = loop {
            if boundaries.contains(&release.id) {
                return Ok(None);
            }
            let Some(parent_id) = release.parent_ids().next() else {
                return Ok(None);
            };
            let parent = find_commit(repository, parent_id.detach())?;
            let deleted = deleted_intents_between(&parent, &release)?;
            if !deleted.is_empty() {
                let applied = applied_versions(config, &parent, &release)?;
                if !applied.is_empty() {
                    break (parent, deleted, applied);
                }
            }
            release = parent;
        };

        let mut versions = BTreeMap::new();
        for (id, version) in applied {
            let changelog = changelog_path(&config.release_units[&id].path);
            if changelog_version_at(&examined, &changelog)? == Some(version.to_string()) {
                versions.insert(id, version);
            }
        }
        if versions.is_empty() {
            return Ok(None);
        }

        let mut consumed = deleted
            .into_iter()
            .map(|(path, bytes)| parse_intent(&path, &bytes, config))
            .collect::<Result<Vec<_>>>()?;
        if let Some(folded) = Self::at(repository, config, boundaries, parent.id)? {
            consumed = merge_intents(consumed, folded.consumed);
        }
        Ok(Some(Self {
            version_commit: release.id,
            source: parent.id,
            consumed,
            versions,
        }))
    }

    /// Ids of `pending` intents that were already pending, with the same
    /// content, at the source of this release, so its apply should have
    /// consumed them. A change merged before the version commit landed
    /// leaves such an intent behind.
    pub(crate) fn omitted(
        &self,
        repository: &gix::Repository,
        config: &Config,
        pending: &[Intent],
    ) -> Result<Vec<String>> {
        let tree = find_commit(repository, self.source)?
            .tree()
            .map_err(|error| Error::Git(format!("failed to read release source tree: {error}")))?;
        let mut omitted = Vec::new();
        for intent in pending {
            let path = Path::new(INTENTS_PATH).join(format!("{}.md", intent.id));
            let Some(entry) = tree.lookup_entry_by_path(&path).map_err(|error| {
                Error::Git(format!("failed to look up {}: {error}", path.display()))
            })?
            else {
                continue;
            };
            let object = entry.object().map_err(|error| {
                Error::Git(format!("failed to read {}: {error}", path.display()))
            })?;
            if parse_intent(&path, &object.data, config)
                .is_ok_and(|earlier| same_intent(&earlier, intent))
            {
                omitted.push(intent.id.clone());
            }
        }
        Ok(omitted)
    }

    /// The versions of the release, `<unit> <version>` joined by commas.
    fn version_list(&self) -> String {
        self.versions
            .iter()
            .map(|(id, version)| format!("{id} {version}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The refusal for a release that omits the intents `omitted`.
    pub(crate) fn omission_error(&self, omitted: &[String]) -> Error {
        let versions = self.version_list();
        Error::Validation(format!(
            "[{OMITTED_INTENT_CODE}] the applied release waiting for its tags ({versions}) omits pending intents {}, which were pending before its version commit {}; run `intentional apply` to fold them into the release, commit, and tag that commit",
            omitted.join(", "),
            self.version_commit
        ))
    }
}

/// Every commit that a final-version primary tag of a Release Unit marks:
/// each one is an established release, which a later release never folds.
pub(crate) fn release_boundaries(root: &Path, config: &Config) -> Result<BTreeSet<gix::ObjectId>> {
    let versions = VersionRepository::discover(root)?;
    let mut boundaries = BTreeSet::new();
    for id in config.release_units.keys() {
        let (_, primary) = config.primary_tag(id)?;
        boundaries.extend(versions.final_tag_targets(id, &primary.template)?);
    }
    Ok(boundaries)
}

/// Diagnostic code for a waiting release that omits an earlier pending intent.
pub(crate) const OMITTED_INTENT_CODE: &str = "release-omits-intent";

/// The intents a final release planned at HEAD of `root` covers: the
/// `pending` intents, and, when any intent is pending and an applied release
/// waits for its tags, every intent that release consumed. Returns the
/// waiting release it folds. A pending intent that reuses the id of a
/// consumed intent with other content is refused, since folding would drop
/// one of them.
pub(crate) fn fold_pending(
    root: &Path,
    config: &Config,
    pending: &[Intent],
) -> Result<(Vec<Intent>, Option<WaitingRelease>)> {
    if pending.is_empty() {
        return Ok((Vec::new(), None));
    }
    let Some(waiting) = WaitingRelease::at_head(root, config)? else {
        return Ok((pending.to_vec(), None));
    };
    for intent in pending {
        if waiting
            .consumed
            .iter()
            .any(|consumed| consumed.id == intent.id && !same_intent(consumed, intent))
        {
            return Err(Error::Validation(format!(
                "[{REUSED_INTENT_CODE}] pending intent {INTENTS_PATH}/{}.md reuses the id of an intent the applied release waiting for its tags ({}) consumed; rename the pending intent so both stay in the release",
                intent.id,
                waiting.version_list()
            )));
        }
    }
    Ok((
        merge_intents(pending.to_vec(), waiting.consumed.clone()),
        Some(waiting),
    ))
}

/// Diagnostic code for a pending intent that reuses a consumed intent's id.
pub(crate) const REUSED_INTENT_CODE: &str = "intent-id-reused";

/// Diagnostic code for an apply that a release waiting for its tags blocks.
pub(crate) const WAITING_RELEASE_CODE: &str = "release-awaits-tags";

/// Refuse `apply` while a release still waits for some of its tags, since
/// another apply would replace the release those tags must establish: a
/// channel release over a final release that no tag establishes yet, or any
/// release over a final release whose primary tags only some of its Release
/// Units carry.
pub(crate) fn refuse_waiting_release(
    root: &Path,
    config: &Config,
    channel: Option<&str>,
) -> Result<()> {
    if let Some(channel) = channel {
        if let Some(waiting) = WaitingRelease::at_head(root, config)? {
            return Err(Error::Validation(format!(
                "[{WAITING_RELEASE_CODE}] the applied release {} waits for its tags at {}; tag it before applying a {channel} release",
                waiting.version_list(),
                waiting.version_commit
            )));
        }
    }
    let repository = gix::discover(root)
        .map_err(|error| Error::Git(format!("failed to discover repository: {error}")))?;
    let Some(head) = repository
        .head()
        .map_err(|error| Error::Git(format!("failed to resolve HEAD: {error}")))?
        .id()
        .map(|id| id.detach())
    else {
        return Ok(());
    };
    let boundaries = release_boundaries(root, config)?;
    let mut commit = find_commit(&repository, head)?;
    while !boundaries.contains(&commit.id) {
        let Some(parent) = commit.parent_ids().next() else {
            return Ok(());
        };
        commit = find_commit(&repository, parent.detach())?;
    }
    let mut earlier = boundaries.clone();
    earlier.remove(&commit.id);
    let Some(release) = WaitingRelease::at(&repository, config, &earlier, commit.id)? else {
        return Ok(());
    };
    let examined = find_commit(&repository, head)?;
    let mut missing = Vec::new();
    for (id, version) in &release.versions {
        let release_unit = &config.release_units[id];
        if changelog_version_at(&examined, &changelog_path(&release_unit.path))?
            != Some(version.to_string())
        {
            continue;
        }
        let (_, primary) = config.primary_tag(id)?;
        let name = render_tag(&primary.template, id, &version.to_string());
        if repository
            .try_find_reference(format!("refs/tags/{name}").as_str())
            .map_err(|error| Error::Git(format!("failed to inspect tag {name}: {error}")))?
            .is_none()
        {
            missing.push(name);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(Error::Validation(format!(
        "[{WAITING_RELEASE_CODE}] the release {} at {} still lacks tags {}; finish its tags at that commit with `intentional tag` before applying another release",
        release.version_list(),
        commit.id,
        missing.join(", ")
    )))
}

/// The fold semantics to reconstruct a release whose plan or tag record
/// names `producing`, in the order to try them: `true` folds pending intents
/// into a release waiting for its tags. Intentional 0.5.0 and earlier
/// replaced that release's changelog section instead. Builds of the fold
/// made before its release carry 0.5.0 as well, so a 0.5.0 release
/// reconstructs the replacing way first and the folding way second.
pub(crate) fn fold_semantics(producing: &str) -> &'static [bool] {
    let replacing = Version::new(0, 5, 0);
    match Version::parse(producing) {
        Ok(version) if version < replacing => &[false],
        Ok(version) if version == replacing => &[false, true],
        _ => &[true],
    }
}

/// `first` and the intents of `second` whose ids it lacks, in the filename
/// order that loading pending intents uses.
pub(crate) fn merge_intents(first: Vec<Intent>, second: Vec<Intent>) -> Vec<Intent> {
    let mut merged = BTreeMap::new();
    for intent in first.into_iter().chain(second) {
        merged.entry(format!("{}.md", intent.id)).or_insert(intent);
    }
    merged.into_values().collect()
}

/// The final version each Release Unit leads its changelog with at
/// `release`, for the units whose changelog differs from `parent`'s.
fn applied_versions(
    config: &Config,
    parent: &gix::Commit<'_>,
    release: &gix::Commit<'_>,
) -> Result<Vec<(String, Version)>> {
    let mut applied = Vec::new();
    for (id, release_unit) in &config.release_units {
        let changelog = changelog_path(&release_unit.path);
        if blob_id(parent, &changelog)? == blob_id(release, &changelog)? {
            continue;
        }
        let Some(version) = changelog_version_at(release, &changelog)? else {
            continue;
        };
        let version = Version::parse(&version)?;
        if version.pre.is_empty() {
            applied.push((id.clone(), version));
        }
    }
    Ok(applied)
}

/// Whether `left` and `right` are the same intent: the same id, claims,
/// graduations, and prose.
fn same_intent(left: &Intent, right: &Intent) -> bool {
    left.id == right.id
        && left.release_units == right.release_units
        && left.graduates == right.graduates
        && left.message == right.message
}

fn parse_intent(path: &Path, bytes: &[u8], config: &Config) -> Result<Intent> {
    let text = std::str::from_utf8(bytes).map_err(|error| {
        Error::Validation(format!("intent {} is not UTF-8: {error}", path.display()))
    })?;
    Intent::parse(path, text, config)
}

fn changelog_path(unit_path: &Path) -> PathBuf {
    unit_path
        .components()
        .filter(|component| matches!(component, std::path::Component::Normal(_)))
        .collect::<PathBuf>()
        .join("CHANGELOG.md")
}

fn blob_id(commit: &gix::Commit<'_>, path: &Path) -> Result<Option<gix::ObjectId>> {
    let tree = commit
        .tree()
        .map_err(|error| Error::Git(format!("failed to read commit tree: {error}")))?;
    Ok(tree
        .lookup_entry_by_path(path)
        .map_err(|error| Error::Git(format!("failed to look up {}: {error}", path.display())))?
        .map(|entry| entry.object_id()))
}

fn find_commit(repository: &gix::Repository, id: gix::ObjectId) -> Result<gix::Commit<'_>> {
    repository
        .find_commit(id)
        .map_err(|error| Error::Git(format!("failed to read commit {id}: {error}")))
}
