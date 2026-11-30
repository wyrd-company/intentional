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
use crate::plan::{changelog_group, render_changelog_entry};
use crate::tag::{changelog_version_at, deleted_intents_between, render_tag};
use crate::version::VersionRepository;
use semver::Version;
use std::collections::{BTreeMap, BTreeSet, HashSet};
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
    /// changelog of a Release Unit to lead with a final version that no
    /// primary tag established before it. A commit that keeps the version its
    /// parent already led with consumed the removed intents only when it
    /// added the entry of one of them; a commit that only withdraws intents,
    /// even while it edits a changelog section, is passed over. The release waits when `commit` still leads with a
    /// version that commit applied. A release whose source is itself a
    /// waiting release folded it, so its consumed intents include that
    /// release's, and the versions it left in place stay the release's.
    pub(crate) fn at(
        repository: &gix::Repository,
        config: &Config,
        boundaries: &BTreeSet<gix::ObjectId>,
        commit: gix::ObjectId,
    ) -> Result<Option<Self>> {
        Self::find(repository, config, boundaries, commit, true)
    }

    /// As `at`, without reading the consumed intents, which may name Release
    /// Units that the configuration has since retired.
    fn located(
        repository: &gix::Repository,
        config: &Config,
        boundaries: &BTreeSet<gix::ObjectId>,
        commit: gix::ObjectId,
    ) -> Result<Option<Self>> {
        Self::find(repository, config, boundaries, commit, false)
    }

    fn find(
        repository: &gix::Repository,
        config: &Config,
        boundaries: &BTreeSet<gix::ObjectId>,
        commit: gix::ObjectId,
        read_intents: bool,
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
                let applied = applied_versions(repository, config, &parent, &release)?;
                if !applied.is_empty() {
                    let deleted = applied_intents(&parent, &release, config, &applied, deleted)?;
                    if !deleted.is_empty() {
                        break (parent, deleted, applied);
                    }
                }
            }
            release = parent;
        };

        let leads_with = |id: &str, version: &Version| -> Result<bool> {
            let changelog = changelog_path(&config.release_units[id].path);
            Ok(changelog_version_at(&examined, &changelog)? == Some(version.to_string()))
        };
        let mut versions = BTreeMap::new();
        for (id, version) in applied {
            if leads_with(&id, &version)? {
                versions.insert(id, version);
            }
        }
        if versions.is_empty() {
            return Ok(None);
        }

        let mut consumed = if read_intents {
            deleted
                .into_iter()
                .map(|(path, bytes)| parse_intent(&path, &bytes, config))
                .collect::<Result<Vec<_>>>()?
        } else {
            Vec::new()
        };
        if let Some(folded) = Self::find(repository, config, boundaries, parent.id, read_intents)? {
            consumed = merge_intents(consumed, folded.consumed);
            for (id, version) in folded.versions {
                if !versions.contains_key(&id) && leads_with(&id, &version)? {
                    versions.insert(id, version);
                }
            }
        }
        Ok(Some(Self {
            version_commit: release.id,
            source: parent.id,
            consumed,
            versions,
        }))
    }

    /// Ids of `pending` intents whose files survived the version commit:
    /// pending at its source and still present after it, so its apply should
    /// have consumed them. A change merged before the version commit landed
    /// leaves such an intent behind. An intent file the version commit removed
    /// and a later commit adds again is a new intent, not an omitted one.
    pub(crate) fn omitted(
        &self,
        repository: &gix::Repository,
        pending: &[Intent],
    ) -> Result<Vec<String>> {
        let source = find_commit(repository, self.source)?;
        let release = find_commit(repository, self.version_commit)?;
        let mut omitted = Vec::new();
        for intent in pending {
            let path = Path::new(INTENTS_PATH).join(format!("{}.md", intent.id));
            if blob_id(&source, &path)?.is_some() && blob_id(&release, &path)?.is_some() {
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
    if let Some(waiting) = WaitingRelease::located(&repository, config, &boundaries, head)? {
        // No primary tag establishes the waiting release, but a phase may
        // already have created its other tags.
        let mut present = Vec::new();
        let mut missing = Vec::new();
        for (id, version) in &waiting.versions {
            for tag in config.release_units[id].tags.values() {
                let name = render_tag(&tag.template, id, &version.to_string());
                match tag_target(&repository, &name)? {
                    Some(target) => present.push((name, target)),
                    None => missing.push(name),
                }
            }
        }
        if present.is_empty() {
            // A workspace tag versions independently of the changelogs, so
            // one the waiting release created targets a commit since it.
            let since = first_parent_commits_since(&repository, head, waiting.source)?;
            let versions = VersionRepository::discover(root)?;
            for (tag_id, tag) in &config.workspace_tags {
                if let Some(target) = versions
                    .final_tag_targets(tag_id, &tag.template)?
                    .into_iter()
                    .find(|target| since.contains(target))
                {
                    present.push((Config::workspace_tag_id(tag_id), target));
                }
            }
        }
        if let Some((_, target)) = present.first() {
            return Err(partly_tagged(&waiting, *target, &missing));
        }
        if let Some(channel) = channel {
            return Err(Error::Validation(format!(
                "[{WAITING_RELEASE_CODE}] the applied release {} waits for its tags at {}; tag it before applying a {channel} release",
                waiting.version_list(),
                waiting.version_commit
            )));
        }
        return Ok(());
    }
    let mut commit = find_commit(&repository, head)?;
    while !boundaries.contains(&commit.id) {
        let Some(parent) = commit.parent_ids().next() else {
            return Ok(());
        };
        commit = find_commit(&repository, parent.detach())?;
    }
    let mut earlier = boundaries.clone();
    earlier.remove(&commit.id);
    let Some(release) = WaitingRelease::located(&repository, config, &earlier, commit.id)? else {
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
        if tag_target(&repository, &name)?.is_none() {
            missing.push(name);
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(partly_tagged(&release, commit.id, &missing))
}

/// The refusal for `release`, tagged at `target` but lacking `missing`.
fn partly_tagged(release: &WaitingRelease, target: gix::ObjectId, missing: &[String]) -> Error {
    Error::Validation(format!(
        "[{WAITING_RELEASE_CODE}] the release {} tagged at {target} still lacks tags {}; finish its tags at that commit with `intentional tag` before applying another release",
        release.version_list(),
        missing.join(", ")
    ))
}

/// The fold semantics to rebuild a release whose plan or tag record names
/// `producing`, in the order to try them: `true` folds pending intents into
/// a release waiting for its tags, `false` replaces that release's changelog
/// section, as Intentional 0.5.0 and earlier did. Both are tried, since a
/// release tagged from a sealed plan names its tagging version, which can be
/// newer than the version that planned it, and builds of the fold made
/// before its release carry 0.5.0.
pub(crate) fn fold_semantics(producing: &str) -> &'static [bool] {
    match Version::parse(producing) {
        Ok(version) if version <= Version::new(0, 5, 0) => &[false, true],
        _ => &[true, false],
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

/// The `deleted` intent files that `release` consumed. A commit that leads
/// the changelog of a Release Unit among `applied` with a version `parent`
/// did not lead it with applied a release, which consumed every one. A
/// commit that only rewrites the section of the versions `parent` already
/// led with folded intents into that waiting release when it added the entry
/// of one of them, as `apply` renders it in its bump's group; otherwise it
/// withdrew them while editing that section, and consumed none.
fn applied_intents(
    parent: &gix::Commit<'_>,
    release: &gix::Commit<'_>,
    config: &Config,
    applied: &[(String, Version)],
    deleted: Vec<(PathBuf, Vec<u8>)>,
) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let mut added = BTreeMap::new();
    for (id, version) in applied {
        let changelog = changelog_path(&config.release_units[id].path);
        if changelog_version_at(parent, &changelog)? != Some(version.to_string()) {
            return Ok(deleted);
        }
        let before = leading_section_at(parent, &changelog)?.unwrap_or_default();
        let after = leading_section_at(release, &changelog)?.unwrap_or_default();
        let mut entries = section_entries(&after);
        for entry in section_entries(&before) {
            if let Some(index) = entries.iter().position(|kept| *kept == entry) {
                entries.swap_remove(index);
            }
        }
        added.insert(id.as_str(), entries);
    }
    let folded = deleted.iter().any(|(path, bytes)| {
        let Some(intent) = std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| Intent::parse_unvalidated(path, text).ok())
        else {
            return false;
        };
        let entry = render_changelog_entry(&intent.message);
        intent.release_units.iter().any(|(id, bump)| {
            let Some(group) = changelog_group(*bump) else {
                return false;
            };
            added.get(id.as_str()).is_some_and(|entries| {
                entries
                    .iter()
                    .any(|(heading, text)| heading == group && text == entry.trim_end())
            })
        })
    });
    Ok(if folded { deleted } else { Vec::new() })
}

/// The entries of a changelog `section`: each list item with the heading of
/// the group it is listed under.
fn section_entries(section: &str) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    let mut group = String::new();
    let mut current: Option<String> = None;
    for line in section.split_inclusive('\n') {
        if line.starts_with("  ") {
            if let Some(entry) = current.as_mut() {
                entry.push_str(line);
                continue;
            }
        }
        if let Some(entry) = current.take() {
            entries.push((group.clone(), entry.trim_end().to_owned()));
        }
        if let Some(heading) = line.strip_prefix("### ") {
            heading.trim().clone_into(&mut group);
        } else if line.starts_with("- ") {
            current = Some(line.to_owned());
        }
    }
    if let Some(entry) = current {
        entries.push((group, entry.trim_end().to_owned()));
    }
    entries
}

/// The leading release section of the changelog at `path` in `commit`, from
/// its first `## ` heading up to the next.
fn leading_section_at(commit: &gix::Commit<'_>, path: &Path) -> Result<Option<String>> {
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
    let mut section = String::new();
    let mut lines = text
        .split_inclusive('\n')
        .skip_while(|line| !line.starts_with("## "));
    let Some(heading) = lines.next() else {
        return Ok(None);
    };
    section.push_str(heading);
    for line in lines.take_while(|line| !line.starts_with("## ")) {
        section.push_str(line);
    }
    Ok(Some(section))
}

/// The commits on the first-parent chain from `head` back to, but not
/// including, `stop`.
fn first_parent_commits_since(
    repository: &gix::Repository,
    head: gix::ObjectId,
    stop: gix::ObjectId,
) -> Result<HashSet<gix::ObjectId>> {
    let mut commits = HashSet::new();
    let mut commit = find_commit(repository, head)?;
    while commit.id != stop {
        commits.insert(commit.id);
        let Some(parent) = commit.parent_ids().next() else {
            break;
        };
        commit = find_commit(repository, parent.detach())?;
    }
    Ok(commits)
}

/// The final version each Release Unit leads its changelog with at
/// `release`, for the units whose changelog differs from `parent`'s and
/// whose version no primary tag established at or before `parent`.
fn applied_versions(
    repository: &gix::Repository,
    config: &Config,
    parent: &gix::Commit<'_>,
    release: &gix::Commit<'_>,
) -> Result<Vec<(String, Version)>> {
    let mut applied = Vec::new();
    let mut reachable = None;
    for (id, release_unit) in &config.release_units {
        let changelog = changelog_path(&release_unit.path);
        if blob_id(parent, &changelog)? == blob_id(release, &changelog)? {
            continue;
        }
        let Some(version) = changelog_version_at(release, &changelog)? else {
            continue;
        };
        let version = Version::parse(&version)?;
        if !version.pre.is_empty() {
            continue;
        }
        let (_, primary) = config.primary_tag(id)?;
        let name = render_tag(&primary.template, id, &version.to_string());
        if let Some(target) = tag_target(repository, &name)? {
            if reachable.is_none() {
                reachable = Some(reachable_commits(repository, parent.id)?);
            }
            if reachable
                .as_ref()
                .is_some_and(|reachable| reachable.contains(&target))
            {
                continue;
            }
        }
        applied.push((id.clone(), version));
    }
    Ok(applied)
}

/// The commit tag `name` peels to, when the tag exists.
fn tag_target(repository: &gix::Repository, name: &str) -> Result<Option<gix::ObjectId>> {
    let Some(mut reference) = repository
        .try_find_reference(format!("refs/tags/{name}").as_str())
        .map_err(|error| Error::Git(format!("failed to inspect tag {name}: {error}")))?
    else {
        return Ok(None);
    };
    Ok(Some(
        reference
            .peel_to_id()
            .map_err(|error| Error::Git(format!("failed to peel tag {name}: {error}")))?
            .detach(),
    ))
}

fn reachable_commits(
    repository: &gix::Repository,
    commit: gix::ObjectId,
) -> Result<HashSet<gix::ObjectId>> {
    repository
        .rev_walk([commit])
        .all()
        .map_err(|error| Error::Git(format!("failed to walk history from {commit}: {error}")))?
        .map(|info| {
            info.map(|info| info.id).map_err(|error| {
                Error::Git(format!("failed to walk history from {commit}: {error}"))
            })
        })
        .collect()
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
