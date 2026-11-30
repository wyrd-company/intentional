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
use crate::tag::{changelog_version_at, deleted_intents_between};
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

    /// The release waiting for its tags at `commit`: walking first parents
    /// back from `commit` and stopping at a commit in `boundaries`, the
    /// first commit that removes intents also rewrites the changelog of a
    /// Release Unit to lead with a final version, and `commit` still leads
    /// with that version. A release whose source is itself a waiting release
    /// folded it, so its consumed intents include that release's.
    pub(crate) fn at(
        repository: &gix::Repository,
        config: &Config,
        boundaries: &BTreeSet<gix::ObjectId>,
        commit: gix::ObjectId,
    ) -> Result<Option<Self>> {
        let examined = find_commit(repository, commit)?;
        let mut release = examined.clone();
        let (parent, deleted) = loop {
            if boundaries.contains(&release.id) {
                return Ok(None);
            }
            let Some(parent_id) = release.parent_ids().next() else {
                return Ok(None);
            };
            let parent = find_commit(repository, parent_id.detach())?;
            let deleted = deleted_intents_between(&parent, &release)?;
            if !deleted.is_empty() {
                break (parent, deleted);
            }
            release = parent;
        };

        let mut versions = BTreeMap::new();
        for (id, release_unit) in &config.release_units {
            let changelog = changelog_path(&release_unit.path);
            let applied = changelog_version_at(&release, &changelog)?;
            let Some(applied) = applied else { continue };
            if blob_id(&parent, &changelog)? == blob_id(&release, &changelog)?
                || changelog_version_at(&examined, &changelog)?.as_deref() != Some(applied.as_str())
            {
                continue;
            }
            let version = Version::parse(&applied)?;
            if version.pre.is_empty() {
                versions.insert(id.clone(), version);
            }
        }
        if versions.is_empty() {
            return Ok(None);
        }

        let mut consumed = deleted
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

    /// Ids of `pending` intents that were already pending at the source of
    /// this release, so its apply should have consumed them. A change merged
    /// before the version commit landed leaves such an intent behind.
    pub(crate) fn omitted(
        &self,
        repository: &gix::Repository,
        pending: &[Intent],
    ) -> Result<Vec<String>> {
        let tree = find_commit(repository, self.source)?
            .tree()
            .map_err(|error| Error::Git(format!("failed to read release source tree: {error}")))?;
        let mut omitted = Vec::new();
        for intent in pending {
            let path = Path::new(INTENTS_PATH).join(format!("{}.md", intent.id));
            if tree
                .lookup_entry_by_path(&path)
                .map_err(|error| {
                    Error::Git(format!("failed to look up {}: {error}", path.display()))
                })?
                .is_some()
            {
                omitted.push(intent.id.clone());
            }
        }
        Ok(omitted)
    }

    /// The refusal for a release that omits the intents `omitted`.
    pub(crate) fn omission_error(&self, omitted: &[String]) -> Error {
        let versions = self
            .versions
            .iter()
            .map(|(id, version)| format!("{id} {version}"))
            .collect::<Vec<_>>()
            .join(", ");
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
/// waiting release it folds.
pub(crate) fn fold_pending(
    root: &Path,
    config: &Config,
    pending: &[Intent],
) -> Result<(Vec<Intent>, Option<WaitingRelease>)> {
    if pending.is_empty() {
        return Ok((Vec::new(), None));
    }
    match WaitingRelease::at_head(root, config)? {
        Some(waiting) => Ok((
            merge_intents(pending.to_vec(), waiting.consumed.clone()),
            Some(waiting),
        )),
        None => Ok((pending.to_vec(), None)),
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
