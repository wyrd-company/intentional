// ---
// relationships:
//   tests: release-planning-and-records
// ---

//! An applied release that waits for its tags: `apply` folds the intents
//! still pending into it, and `tag` and `check` refuse a waiting release that
//! omits an intent that was pending before its version commit.

use assert_cmd::Command;
use intentional_core::{
    canonical_json, sha256_digest, Config, Generator, Intent, PlanReleaseUnit, PlanSource, PlanTag,
    ReleasePlan,
};
use predicates::prelude::*;
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use tempfile::TempDir;

struct TestRepo {
    temp: TempDir,
    root: PathBuf,
}

impl TestRepo {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("temporary directory");
        let root = temp.path().join("sample");
        fs::create_dir(&root).expect("workspace directory");
        git(&root, &["init", "-q"]);
        git(&root, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git(&root, &["config", "user.name", "Fixture Author"]);
        git(&root, &["config", "user.email", "fixture@example.invalid"]);
        Self { temp, root }
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("fixture parent");
        }
        fs::write(path, contents).expect("fixture write");
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.root.join(relative)).expect("fixture read")
    }

    fn git(&self, args: &[&str]) -> String {
        git(&self.root, args)
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn intent(&self, slug: &str, bump: &str, message: &str) {
        self.write(
            &format!(".intentional/intents/{slug}.md"),
            &format!("---\nsample: {bump}\n---\n\n{message}\n"),
        );
        self.commit(&format!("add intent {slug}"));
    }

    fn cli(&self) -> Command {
        let mut command = Command::new(assert_cmd::cargo::cargo_bin!("intentional"));
        command.arg("-C").arg(&self.root);
        command
    }

    /// Emit a plan, keep it outside the workspace under `name`, and return it.
    fn plan(&self, name: &str) -> (PathBuf, Value) {
        let output = self.cli().arg("plan").output().expect("plan command");
        assert!(
            output.status.success(),
            "plan failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let path = self.temp.path().join(name);
        fs::write(&path, &output.stdout).expect("write plan");
        (
            path,
            serde_json::from_slice(&output.stdout).expect("plan JSON"),
        )
    }

    /// Plan, apply, and commit one release; return the kept plan.
    fn apply_release(&self, name: &str, message: &str) -> (PathBuf, Value) {
        let plan = self.plan(name);
        self.cli().arg("apply").assert().success();
        self.commit(message);
        plan
    }

    /// Run `verify --json`; return the exit code and the report.
    fn verify_report(&self, tag: &str) -> (Option<i32>, Value) {
        let output = self
            .cli()
            .args(["verify", tag, "--json"])
            .output()
            .expect("verify command");
        let report: Value = serde_json::from_slice(&output.stdout).expect("verify JSON");
        (output.status.code(), report)
    }

    fn verify(&self, tag: &str) -> Value {
        let (code, report) = self.verify_report(tag);
        assert_eq!(code, Some(0), "{report:#}");
        assert_eq!(report["verified"], true, "{report:#}");
        report
    }

    /// Replace tag `name` at HEAD with an annotated tag whose message is
    /// `message`, tagged the way Intentional tags.
    fn forge(&self, name: &str, message: &str) {
        self.git(&["tag", "-d", name]);
        let date = self.git(&["log", "-1", "--format=%cd", "--date=raw", "HEAD"]);
        let output = ProcessCommand::new("git")
            .args(["tag", "-a", name, "HEAD", "-m", message])
            .env("GIT_COMMITTER_NAME", "Intentional")
            .env("GIT_COMMITTER_EMAIL", "intentional@wyrd.company")
            .env("GIT_COMMITTER_DATE", date)
            .current_dir(&self.root)
            .output()
            .expect("run git tag");
        assert!(output.status.success(), "{output:?}");
    }

    fn message(&self, name: &str) -> String {
        let object = self.git(&["cat-file", "tag", name]);
        let (_, message) = object.split_once("\n\n").expect("tag message");
        format!("{message}\n")
    }
}

fn codes(report: &Value, severity: &str) -> Vec<String> {
    report["diagnostics"]
        .as_array()
        .expect("diagnostics")
        .iter()
        .filter(|diagnostic| diagnostic["severity"] == severity)
        .map(|diagnostic| diagnostic["code"].as_str().expect("code").to_owned())
        .collect()
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = ProcessCommand::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8 git output")
        .trim()
        .to_owned()
}

const CONFIG: &str = r#"contract: contract-2
settings:
  internal-dependency-bump: patch
release-units:
  sample:
    path: .
    projections:
      - adapter: npm
        file: package.json
        mode: committed
    tags:
      primary:
        role: primary
        template: '{id}@{version}'
"#;

/// One npm Release Unit `sample`, tagged at 1.2.0, with intents A (minor)
/// and B (patch) pending on `main`.
fn baselined() -> TestRepo {
    let repo = TestRepo::new();
    repo.write(
        "package.json",
        "{\n  \"name\": \"sample\",\n  \"version\": \"1.2.0\"\n}\n",
    );
    repo.write(
        "CHANGELOG.md",
        "# Changelog\n\n## 1.2.0\n\n### Features\n\n- Earlier release.\n",
    );
    repo.write(".intentional/config.yml", CONFIG);
    repo.write(".intentional/intents/.gitkeep", "");
    repo.commit("add fixture");
    repo.git(&["tag", "sample@1.2.0"]);
    repo.intent("change-a", "minor", "Change A");
    repo.intent("change-b", "patch", "Change B");
    repo
}

/// The reproduction of the raced release pull request: the release branch
/// applies A and B as 1.3.0, intent C (`c_bump`) merges into `main`, and the
/// release branch is rebuilt on `main` and fast-forwarded into it. `main`
/// then holds the version commit with C pending beneath it. Returns the plan
/// kept from the first apply.
fn raced(c_bump: &str) -> (TestRepo, PathBuf) {
    let repo = baselined();
    repo.git(&["checkout", "-q", "-b", "release/next"]);
    let (first_plan, _) = repo.apply_release("first-plan.json", "release 1.3.0");
    repo.git(&["checkout", "-q", "main"]);
    repo.intent("change-c", c_bump, "Change C");
    repo.git(&["checkout", "-q", "release/next"]);
    repo.git(&["rebase", "-q", "main"]);
    repo.git(&["checkout", "-q", "main"]);
    repo.git(&["merge", "-q", "--ff-only", "release/next"]);
    (repo, first_plan)
}

fn section<'a>(changelog: &'a str, version: &str) -> &'a str {
    let heading = format!("## {version}\n");
    let start = changelog
        .find(&heading)
        .unwrap_or_else(|| panic!("no {version} section in {changelog}"));
    let rest = &changelog[start + heading.len()..];
    let end = rest.find("\n## ").map_or(rest.len(), |end| end + 1);
    &rest[..end]
}

#[test]
fn apply_folds_a_raced_intent_into_the_waiting_release() {
    let (repo, _) = raced("minor");
    assert!(repo.root.join(".intentional/intents/change-c.md").exists());

    let (plan_path, plan) = repo.plan("folded-plan.json");
    let unit = &plan["release_units"][0];
    assert_eq!(unit["old_version"], "1.2.0");
    assert_eq!(unit["new_version"], "1.3.0");
    assert_eq!(unit["bump"], "minor");
    assert_eq!(
        unit["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c"])
    );

    repo.cli().arg("apply").assert().success();
    let changelog = repo.read("CHANGELOG.md");
    assert_eq!(changelog.matches("## 1.3.0\n").count(), 1, "{changelog}");
    assert_eq!(
        section(&changelog, "1.3.0"),
        "\n### Features\n\n- Change A\n- Change C\n\n### Fixes\n\n- Change B\n\n"
    );
    assert!(changelog.contains("## 1.2.0\n\n### Features\n\n- Earlier release.\n"));
    assert!(repo.read("package.json").contains("\"version\": \"1.3.0\""));
    assert!(!repo.root.join(".intentional/intents/change-c.md").exists());
    repo.commit("release 1.3.0 with change C");

    repo.cli().arg("check").assert().success();
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&plan_path)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "create annotated tag sample@1.3.0",
        ));
    let digest = repo.git(&["cat-file", "tag", "sample@1.3.0"]);
    assert!(
        digest.contains(plan["digest"].as_str().expect("digest")),
        "{digest}"
    );
    repo.verify("sample@1.3.0");
}

#[test]
fn tag_without_the_plan_recovers_the_folded_release() {
    let (repo, _) = raced("minor");
    let (_, plan) = repo.apply_release("folded-plan.json", "release 1.3.0 with change C");

    repo.cli().arg("tag").assert().success();
    let record = repo.git(&["cat-file", "tag", "sample@1.3.0"]);
    assert!(
        record.contains(plan["digest"].as_str().expect("digest")),
        "{record}"
    );
    repo.verify("sample@1.3.0");
}

#[test]
fn fold_recomputes_the_bump_and_replaces_the_waiting_section() {
    let (repo, _) = raced("major");
    let (plan_path, plan) = repo.apply_release("folded-plan.json", "release 2.0.0");
    assert_eq!(plan["release_units"][0]["new_version"], "2.0.0");

    let changelog = repo.read("CHANGELOG.md");
    assert!(!changelog.contains("## 1.3.0"), "{changelog}");
    assert_eq!(
        section(&changelog, "2.0.0"),
        "\n### Breaking\n\n- Change C\n\n### Features\n\n- Change A\n\n### Fixes\n\n- Change B\n\n"
    );
    assert!(repo.read("package.json").contains("\"version\": \"2.0.0\""));
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&plan_path)
        .assert()
        .success();
    repo.verify("sample@2.0.0");
}

#[test]
fn a_second_fold_keeps_every_earlier_intent() {
    let (repo, _) = raced("minor");
    repo.apply_release("second-plan.json", "release 1.3.0 with change C");
    repo.intent("change-d", "patch", "Change D");

    let (plan_path, plan) = repo.apply_release("third-plan.json", "release 1.3.0 with change D");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c", "change-d"])
    );
    assert_eq!(
        section(&repo.read("CHANGELOG.md"), "1.3.0"),
        "\n### Features\n\n- Change A\n- Change C\n\n### Fixes\n\n- Change B\n- Change D\n\n"
    );
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&plan_path)
        .assert()
        .success();
    repo.verify("sample@1.3.0");
}

#[test]
fn tag_and_check_refuse_a_waiting_release_that_omits_a_raced_intent() {
    let (repo, first_plan) = raced("minor");
    let refusal = || {
        predicate::str::contains("[release-omits-intent]")
            .and(predicate::str::contains("change-c"))
            .and(predicate::str::contains("intentional apply"))
    };

    repo.cli().arg("check").assert().failure().stderr(refusal());
    repo.cli()
        .args(["tag", "--dry-run"])
        .assert()
        .failure()
        .stderr(refusal());
    repo.cli()
        .args(["tag", "--dry-run", "--plan"])
        .arg(&first_plan)
        .assert()
        .failure()
        .stderr(refusal());
    assert_eq!(repo.git(&["tag", "--list"]), "sample@1.2.0");
}

#[test]
fn an_intent_added_after_the_version_commit_does_not_block_its_tags() {
    let repo = baselined();
    let (plan_path, _) = repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-c", "minor", "Change C");

    repo.cli().arg("check").assert().success();
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&plan_path)
        .assert()
        .success();
    repo.verify("sample@1.3.0");
}

#[test]
fn a_waiting_release_without_pending_intents_plans_nothing() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");

    let (_, plan) = repo.plan("empty-plan.json");
    assert_eq!(plan["release_units"], serde_json::json!([]));
    repo.cli()
        .args(["apply", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

#[test]
fn a_tagged_release_is_not_folded() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.cli().arg("tag").assert().success();
    repo.intent("change-c", "patch", "Change C");

    let (_, plan) = repo.plan("next-plan.json");
    let unit = &plan["release_units"][0];
    assert_eq!(unit["old_version"], "1.3.0");
    assert_eq!(unit["new_version"], "1.3.1");
    assert_eq!(
        unit["contributing_intent_ids"],
        serde_json::json!(["change-c"])
    );
}

#[test]
fn a_reverted_release_is_not_folded() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.git(&["revert", "--no-edit", "HEAD"]);
    repo.intent("change-c", "patch", "Change C");

    let (_, plan) = repo.plan("replanned.json");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c"])
    );
}

#[test]
fn status_reports_the_folded_release_and_only_pending_intents() {
    let (repo, _) = raced("patch");
    let output = repo
        .cli()
        .args(["status", "--json"])
        .output()
        .expect("status command");
    assert!(output.status.success());
    let status: Value = serde_json::from_slice(&output.stdout).expect("status JSON");
    assert_eq!(status["intents"], serde_json::json!(["change-c"]));
    assert_eq!(status["release_units"][0]["current"], "1.2.0");
    assert_eq!(status["release_units"][0]["next"], "1.3.0");
    assert_eq!(status["release_units"][0]["bump"], "minor");
}

/// The plan Intentional 0.5.0 made over the raced release: intent C alone,
/// replacing the waiting 1.3.0, sealed under generator 0.5.0.
fn replacing_plan(repo: &TestRepo) -> PathBuf {
    let config = Config::load(&repo.root).expect("config");
    let intents = Intent::load_all(&repo.root, &config).expect("intents");
    let plan = ReleasePlan::from_inputs(&repo.root, &config, &intents, None).expect("plan");
    let plan = reseal_plan_with_generator(plan, "0.5.0");
    let path = repo.temp.path().join("replacing-plan.json");
    fs::write(&path, plan.encode().expect("encode plan")).expect("write plan");
    path
}

/// Commit the release 0.5.0 applied over the raced release: the 1.3.0
/// section holds Change C alone.
fn commit_replacing_release(repo: &TestRepo) {
    repo.write(
        "CHANGELOG.md",
        "# Changelog\n\n## 1.3.0\n\n### Features\n\n- Change C\n\n## 1.2.0\n\n### Features\n\n- Earlier release.\n",
    );
    fs::remove_file(repo.root.join(".intentional/intents/change-c.md")).expect("remove intent");
    repo.commit("release 1.3.0 as Intentional 0.5.0 applied it");
}

#[derive(Serialize)]
struct PlanDigestPayload<'a> {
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

fn reseal_plan_with_generator(mut plan: ReleasePlan, generator_version: &str) -> ReleasePlan {
    plan.generator.version = generator_version.to_owned();
    let payload = PlanDigestPayload {
        schema: &plan.schema,
        source: &plan.source,
        contract: &plan.contract,
        generator: &plan.generator,
        channel: &plan.channel,
        release_units: &plan.release_units,
        tags: &plan.tags,
        tag_order: &plan.tag_order,
    };
    plan.digest = sha256_digest(canonical_json(&payload).expect("canonical JSON").as_bytes());
    plan
}

/// A release Intentional 0.5.0 planned, applied, and tagged over a waiting
/// release replaced its changelog section. Its sealed plan still tags, and
/// its record still verifies with every guarantee, because both rebuild it
/// the way 0.5.0 made it.
#[test]
fn a_release_intentional_0_5_0_made_over_a_waiting_release_tags_and_verifies() {
    let (repo, _) = raced("minor");
    let plan = replacing_plan(&repo);
    commit_replacing_release(&repo);

    repo.cli()
        .args(["tag", "--dry-run", "--plan"])
        .arg(&plan)
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "create annotated tag sample@1.3.0",
        ));
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&plan)
        .assert()
        .success();
    // As emitted, the record names this version, which differs from the plan's
    // generator once this version is released; the release it names is still
    // the one its commit materializes.
    let (_, report) = repo.verify_report("sample@1.3.0");
    assert!(
        report["guarantees"]
            .as_array()
            .expect("guarantees")
            .contains(&Value::from("materialized-source")),
        "{report:#}"
    );
    let current = format!("generator: intentional {}", env!("CARGO_PKG_VERSION"));
    let message = repo
        .message("sample@1.3.0")
        .replace(&current, "generator: intentional 0.5.0");
    repo.forge("sample@1.3.0", &message);

    let report = repo.verify("sample@1.3.0");
    assert!(codes(&report, "advisory").is_empty(), "{report:#}");
    assert_eq!(
        report["guarantees"],
        serde_json::json!([
            "tag-record",
            "plan-reconstruction",
            "materialized-source",
            "identity-tags"
        ]),
        "{report:#}"
    );
}

/// Without its plan, `tag` recovers the release Intentional 0.5.0 applied
/// over a waiting release, since HEAD materializes that release and not the
/// fold, so the tag it creates verifies.
#[test]
fn tag_without_the_plan_recovers_a_release_that_replaced_a_waiting_release() {
    let (repo, _) = raced("minor");
    commit_replacing_release(&repo);
    repo.cli().arg("tag").assert().success();
    repo.verify("sample@1.3.0");
}

#[test]
fn a_withdrawn_intent_does_not_hide_the_waiting_release() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-c", "minor", "Change C");
    repo.intent("change-d", "patch", "Change D");
    repo.git(&["rm", "-q", ".intentional/intents/change-d.md"]);
    repo.commit("withdraw change D");

    let (_, plan) = repo.apply_release("folded-plan.json", "release 1.3.0 with change C");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c"])
    );
    assert_eq!(
        section(&repo.read("CHANGELOG.md"), "1.3.0"),
        "\n### Features\n\n- Change A\n- Change C\n\n### Fixes\n\n- Change B\n\n"
    );
    repo.cli().arg("tag").assert().success();
    repo.verify("sample@1.3.0");
}

#[test]
fn a_channel_release_refuses_a_waiting_final_release() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-c", "minor", "Change C");

    for command in ["plan", "apply"] {
        repo.cli()
            .args([command, "--channel", "beta"])
            .assert()
            .code(1)
            .stderr(predicate::str::contains("[release-awaits-tags]"))
            .stderr(predicate::str::contains("sample 1.3.0"));
    }
    repo.git(&["checkout", "-q", "--detach", "HEAD~1"]);
    repo.cli().arg("tag").assert().success();
    repo.git(&["checkout", "-q", "main"]);
    repo.cli()
        .args(["apply", "--channel", "beta"])
        .assert()
        .success();
    assert!(repo.read("CHANGELOG.md").contains("## 1.4.0-beta.1\n"));
}

#[test]
fn a_reused_intent_id_is_refused_instead_of_dropped() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-a", "minor", "Another change A");

    for command in ["plan", "apply", "check"] {
        repo.cli()
            .arg(command)
            .assert()
            .code(1)
            .stderr(predicate::str::contains("[intent-id-reused]"))
            .stderr(predicate::str::contains(".intentional/intents/change-a.md"));
    }
    repo.git(&[
        "mv",
        ".intentional/intents/change-a.md",
        ".intentional/intents/change-e.md",
    ]);
    repo.commit("rename the reused intent");
    let (_, plan) = repo.apply_release("folded-plan.json", "release 1.3.0 with change E");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-e"])
    );
}

const PHASED_CONFIG: &str = r#"contract: contract-2
settings:
  internal-dependency-bump: patch
release-units:
  alpha:
    path: alpha
    projections:
      - adapter: npm
        file: package.json
        mode: committed
    tags:
      primary:
        role: primary
        template: '{id}@{version}'
  beta:
    path: beta
    projections:
      - adapter: npm
        file: package.json
        mode: committed
    tags:
      primary:
        role: primary
        template: '{id}@{version}'
        require-phase: after-publication
"#;

/// A release of two Release Units whose primary tags `tag` creates in two
/// phases waits for the second phase until it is tagged.
#[test]
fn a_partly_tagged_release_refuses_another_apply_until_its_tags_finish() {
    let repo = TestRepo::new();
    for unit in ["alpha", "beta"] {
        repo.write(
            &format!("{unit}/package.json"),
            &format!("{{\n  \"name\": \"{unit}\",\n  \"version\": \"1.0.0\"\n}}\n"),
        );
        repo.write(
            &format!("{unit}/CHANGELOG.md"),
            "# Changelog\n\n## 1.0.0\n\n### Features\n\n- First release.\n",
        );
    }
    repo.write(".intentional/config.yml", PHASED_CONFIG);
    repo.write(".intentional/intents/.gitkeep", "");
    repo.commit("add fixture");
    repo.git(&["tag", "alpha@1.0.0"]);
    repo.git(&["tag", "beta@1.0.0"]);
    repo.write(
        ".intentional/intents/both.md",
        "---\nalpha: minor\nbeta: minor\n---\n\nChange both\n",
    );
    repo.commit("add intent both");
    repo.apply_release("plan.json", "release alpha and beta 1.1.0");
    repo.cli().arg("tag").assert().success();
    let release = repo.git(&["rev-parse", "HEAD"]);
    repo.write(
        ".intentional/intents/later.md",
        "---\nbeta: minor\n---\n\nChange beta later\n",
    );
    repo.commit("add intent later");

    repo.cli()
        .arg("apply")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("[release-awaits-tags]"))
        .stderr(predicate::str::contains("beta@1.1.0"))
        .stderr(predicate::str::contains(release.as_str()));

    repo.git(&["checkout", "-q", "--detach", &release]);
    repo.cli()
        .args(["tag", "--phase", "after-publication"])
        .assert()
        .success();
    repo.git(&["checkout", "-q", "main"]);
    let (_, plan) = repo.apply_release("next.json", "release beta 1.2.0");
    assert_eq!(plan["release_units"][0]["id"], "beta");
    assert_eq!(plan["release_units"][0]["new_version"], "1.2.0");
    assert!(repo.read("beta/CHANGELOG.md").contains("## 1.1.0\n"));
    repo.verify("alpha@1.1.0");
    repo.verify("beta@1.1.0");
}

/// Two unphased Release Units, `alpha` and `beta`, each tagged at 1.2.0.
fn two_units() -> TestRepo {
    let repo = TestRepo::new();
    for unit in ["alpha", "beta"] {
        repo.write(
            &format!("{unit}/package.json"),
            &format!("{{\n  \"name\": \"{unit}\",\n  \"version\": \"1.2.0\"\n}}\n"),
        );
        repo.write(
            &format!("{unit}/CHANGELOG.md"),
            "# Changelog\n\n## 1.2.0\n\n### Features\n\n- Earlier release.\n",
        );
    }
    repo.write(
        ".intentional/config.yml",
        &PHASED_CONFIG.replace("        require-phase: after-publication\n", ""),
    );
    repo.write(".intentional/intents/.gitkeep", "");
    repo.commit("add fixture");
    repo.git(&["tag", "alpha@1.2.0"]);
    repo.git(&["tag", "beta@1.2.0"]);
    repo
}

fn unit_intent(repo: &TestRepo, slug: &str, claims: &str, message: &str) {
    repo.write(
        &format!(".intentional/intents/{slug}.md"),
        &format!("---\n{claims}---\n\n{message}\n"),
    );
    repo.commit(&format!("add intent {slug}"));
}

#[test]
fn a_fold_chain_keeps_the_waiting_version_of_a_unit_it_left_unchanged() {
    let repo = two_units();
    unit_intent(
        &repo,
        "shared",
        "alpha: minor\nbeta: minor\n",
        "Shared change",
    );
    repo.apply_release("first.json", "release alpha and beta 1.3.0");
    unit_intent(&repo, "alpha-fix", "alpha: patch\n", "Alpha fix");
    repo.apply_release("second.json", "fold the alpha fix");
    unit_intent(&repo, "beta-break", "beta: major\n", "Beta break");
    let (_, plan) = repo.apply_release("third.json", "fold the beta break");

    let units = plan["release_units"].as_array().expect("release units");
    let beta = units
        .iter()
        .find(|unit| unit["id"] == "beta")
        .expect("beta planned");
    assert_eq!(beta["new_version"], "2.0.0");
    let changelog = repo.read("beta/CHANGELOG.md");
    assert!(!changelog.contains("## 1.3.0"), "{changelog}");
    assert_eq!(
        changelog.matches("- Shared change").count(),
        1,
        "{changelog}"
    );
    repo.cli().arg("tag").assert().success();
    repo.verify("alpha@1.3.0");
    repo.verify("beta@2.0.0");
}

#[test]
fn a_retired_unit_does_not_block_another_units_release() {
    let repo = two_units();
    unit_intent(
        &repo,
        "shared",
        "alpha: minor\nbeta: minor\n",
        "Shared change",
    );
    repo.apply_release("first.json", "release alpha and beta 1.3.0");
    repo.cli().arg("tag").assert().success();
    let config = repo.read(".intentional/config.yml");
    let retired = &config[..config.find("  beta:\n").expect("beta config")];
    repo.write(".intentional/config.yml", retired);
    repo.commit("retire beta");
    unit_intent(&repo, "alpha-fix", "alpha: patch\n", "Alpha fix");

    let (_, plan) = repo.apply_release("next.json", "release alpha 1.3.1");
    assert_eq!(plan["release_units"][0]["new_version"], "1.3.1");
}

#[test]
fn withdrawing_an_intent_while_correcting_a_tagged_section_is_not_a_release() {
    let repo = baselined();
    repo.intent("change-x", "major", "Change X");
    fs::remove_file(repo.root.join(".intentional/intents/change-x.md")).expect("withdraw");
    repo.write(
        "CHANGELOG.md",
        "# Changelog\n\n## 1.2.0\n\n### Features\n\n- Earlier release, reworded.\n",
    );
    repo.commit("withdraw change X and reword 1.2.0");

    let (_, plan) = repo.apply_release("plan.json", "release 1.3.0");
    assert_eq!(plan["release_units"][0]["new_version"], "1.3.0");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b"])
    );
    let changelog = repo.read("CHANGELOG.md");
    assert!(
        changelog.contains("## 1.2.0\n\n### Features\n\n- Earlier release, reworded.\n"),
        "{changelog}"
    );
    assert!(!changelog.contains("Change X"), "{changelog}");
}

#[test]
fn revising_a_raced_intent_still_refuses_the_release_that_omits_it() {
    let (repo, _) = raced("minor");
    repo.write(
        ".intentional/intents/change-c.md",
        "---\nsample: minor\n---\n\nChange C, revised\n",
    );
    repo.commit("revise change C");
    repo.cli()
        .arg("check")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("[release-omits-intent]"))
        .stderr(predicate::str::contains("change-c"));
}

const MIRRORED_CONFIG: &str = r#"contract: contract-2
settings:
  internal-dependency-bump: patch
release-units:
  sample:
    path: .
    projections:
      - adapter: npm
        file: package.json
        mode: committed
    tags:
      primary:
        role: primary
        template: '{id}@{version}'
        require-phase: after-publication
      mirror:
        role: projection
        template: 'mirror-{version}'
"#;

/// A release whose unphased projection tag exists, while its primary waits
/// for the `after-publication` phase, is partly tagged.
#[test]
fn a_release_with_only_its_projection_tag_refuses_another_apply() {
    let repo = baselined();
    repo.write(".intentional/config.yml", MIRRORED_CONFIG);
    repo.commit("mirror releases");
    repo.git(&["tag", "mirror-1.2.0", "sample@1.2.0"]);
    repo.apply_release("plan.json", "release 1.3.0");
    repo.cli().arg("tag").assert().success();
    assert!(!repo.git(&["tag", "--list", "mirror-1.3.0"]).is_empty());
    let release = repo.git(&["rev-parse", "HEAD"]);
    repo.intent("change-c", "minor", "Change C");

    repo.cli()
        .arg("apply")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("[release-awaits-tags]"))
        .stderr(predicate::str::contains("sample@1.3.0"))
        .stderr(predicate::str::contains(release.as_str()));
    repo.git(&["checkout", "-q", "--detach", &release]);
    repo.cli()
        .args(["tag", "--phase", "after-publication"])
        .assert()
        .success();
    repo.git(&["checkout", "-q", "main"]);
    repo.apply_release("next.json", "release 1.4.0");
    repo.verify("sample@1.3.0");
}

const WORKSPACE_TAGGED_CONFIG: &str = r#"contract: contract-2
settings:
  internal-dependency-bump: patch
release-units:
  sample:
    path: .
    projections:
      - adapter: npm
        file: package.json
        mode: committed
    tags:
      primary:
        role: primary
        template: '{id}@{version}'
        require-phase: after-publication
workspace-tags:
  workspace:
    template: 'workspace-{version}'
"#;

/// A release whose unphased workspace tag exists, while its primary waits
/// for the `after-publication` phase, is partly tagged.
#[test]
fn a_release_with_only_its_workspace_tag_refuses_another_apply() {
    let repo = baselined();
    repo.write(".intentional/config.yml", WORKSPACE_TAGGED_CONFIG);
    repo.commit("tag the workspace");
    repo.git(&["tag", "workspace-1.2.0", "sample@1.2.0"]);
    repo.apply_release("plan.json", "release 1.3.0");
    repo.cli().arg("tag").assert().success();
    assert!(!repo.git(&["tag", "--list", "workspace-1.3.0"]).is_empty());
    assert!(repo.git(&["tag", "--list", "sample@1.3.0"]).is_empty());
    let release = repo.git(&["rev-parse", "HEAD"]);
    repo.intent("change-c", "minor", "Change C");

    repo.cli()
        .arg("apply")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("[release-awaits-tags]"))
        .stderr(predicate::str::contains("sample@1.3.0"))
        .stderr(predicate::str::contains(release.as_str()));
    repo.git(&["checkout", "-q", "--detach", &release]);
    repo.cli()
        .args(["tag", "--phase", "after-publication"])
        .assert()
        .success();
    repo.git(&["checkout", "-q", "main"]);
    repo.apply_release("next.json", "release 1.4.0");
    repo.verify("workspace-1.3.0");
    repo.verify("sample@1.3.0");
}

/// A commit that withdraws an intent while editing the section of the
/// release waiting for its tags did not apply that intent, so a later fold
/// leaves it out.
#[test]
fn withdrawing_an_intent_while_editing_the_waiting_section_does_not_fold_it() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-x", "major", "Change X");
    fs::remove_file(repo.root.join(".intentional/intents/change-x.md")).expect("withdraw");
    let changelog = repo.read("CHANGELOG.md");
    repo.write(
        "CHANGELOG.md",
        &changelog.replace("- Change A\n", "- Change A, reworded.\n"),
    );
    repo.commit("withdraw change X and reword 1.3.0");
    repo.intent("change-c", "patch", "Change C");

    let (_, plan) = repo.apply_release("folded-plan.json", "release 1.3.0 with change C");
    assert_eq!(plan["release_units"][0]["new_version"], "1.3.0");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c"])
    );
    let changelog = repo.read("CHANGELOG.md");
    assert!(!changelog.contains("Change X"), "{changelog}");
    repo.cli().arg("tag").assert().success();
    repo.verify("sample@1.3.0");
}

/// A release Intentional 0.5.0 applied over a waiting release with an
/// intent at the path of one that release consumed, tagged by a newer
/// version, still reconstructs: the fold refuses the reused path, and the
/// replacing rebuild reproduces the release.
#[test]
fn a_release_that_replaced_a_reused_intent_path_reconstructs_after_an_upgrade() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-a", "minor", "Another change A");
    repo.write(
        "CHANGELOG.md",
        "# Changelog\n\n## 1.3.0\n\n### Features\n\n- Another change A\n\n## 1.2.0\n\n### Features\n\n- Earlier release.\n",
    );
    fs::remove_file(repo.root.join(".intentional/intents/change-a.md")).expect("remove intent");
    repo.commit("release 1.3.0 as Intentional 0.5.0 applied it");
    repo.cli().arg("tag").assert().success();
    repo.verify("sample@1.3.0");

    // A newer tagging version prefers the fold, which refuses the reused path.
    let current = format!("generator: intentional {}", env!("CARGO_PKG_VERSION"));
    let message = repo
        .message("sample@1.3.0")
        .replace(&current, "generator: intentional 0.5.1");
    repo.forge("sample@1.3.0", &message);
    let (_, report) = repo.verify_report("sample@1.3.0");
    assert!(
        !codes(&report, "error").contains(&"reconstruction-failed".to_owned()),
        "{report:#}"
    );
    assert!(
        report["guarantees"]
            .as_array()
            .expect("guarantees")
            .contains(&Value::from("materialized-source")),
        "{report:#}"
    );
}

/// When folding and replacing cover different intents, `tag --plan` takes
/// only the plan of the release its commit materializes.
#[test]
fn tag_refuses_the_plan_of_the_release_its_commit_does_not_materialize() {
    let (repo, _) = raced("minor");
    let replacing = replacing_plan(&repo);
    let (folding, _) = repo.apply_release("folded-plan.json", "release 1.3.0 with change C");
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&replacing)
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "supplied release plan does not match",
        ));
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&folding)
        .assert()
        .success();
    repo.verify("sample@1.3.0");

    let (repo, _) = raced("minor");
    let (folding, _) = repo.plan("folded-plan.json");
    commit_replacing_release(&repo);
    repo.cli()
        .args(["tag", "--plan"])
        .arg(&folding)
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "supplied release plan does not match",
        ));
}

/// A release whose generated entry was clarified before its version commit
/// still consumed every intent it removed, so a later fold keeps them all.
#[test]
fn a_clarified_entry_in_the_version_commit_keeps_its_intent() {
    let repo = baselined();
    repo.plan("plan.json");
    repo.cli().arg("apply").assert().success();
    let changelog = repo.read("CHANGELOG.md");
    repo.write(
        "CHANGELOG.md",
        &changelog.replace("- Change A\n", "- Change A, clarified.\n"),
    );
    repo.commit("release 1.3.0 with a clarified entry");
    repo.intent("change-c", "patch", "Change C");

    let (_, plan) = repo.apply_release("folded-plan.json", "release 1.3.0 with change C");
    assert_eq!(plan["release_units"][0]["new_version"], "1.3.0");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c"])
    );
    repo.cli().arg("tag").assert().success();
    repo.verify("sample@1.3.0");
}

/// A withdrawn intent whose prose matches an entry the waiting section
/// already lists, in another group, is still withdrawn.
#[test]
fn a_withdrawn_intent_matching_an_existing_entry_is_not_folded() {
    let repo = baselined();
    repo.apply_release("plan.json", "release 1.3.0");
    repo.intent("change-x", "major", "Change A");
    fs::remove_file(repo.root.join(".intentional/intents/change-x.md")).expect("withdraw");
    let changelog = repo.read("CHANGELOG.md");
    repo.write(
        "CHANGELOG.md",
        &changelog.replace("- Change A\n", "- Change A\n- A note added by hand.\n"),
    );
    repo.commit("withdraw change X and add a note");
    repo.intent("change-c", "patch", "Change C");

    let (_, plan) = repo.apply_release("folded-plan.json", "release 1.3.0 with change C");
    assert_eq!(plan["release_units"][0]["new_version"], "1.3.0");
    assert_eq!(
        plan["release_units"][0]["contributing_intent_ids"],
        serde_json::json!(["change-a", "change-b", "change-c"])
    );
    assert!(!repo.read("CHANGELOG.md").contains("### Breaking"));
}

/// When folding and replacing cover different intents and the release
/// commit materializes neither, `tag --plan` authorizes neither plan.
#[test]
fn tag_refuses_a_plan_when_the_commit_materializes_neither_rebuild() {
    let (repo, _) = raced("minor");
    let replacing = replacing_plan(&repo);
    let (folding, _) = repo.plan("folded-plan.json");
    repo.cli().arg("apply").assert().success();
    let changelog = repo.read("CHANGELOG.md");
    repo.write(
        "CHANGELOG.md",
        &changelog.replace("- Change A\n", "- Change A, clarified.\n"),
    );
    repo.commit("release 1.3.0 with change C and a clarified entry");
    for plan in [&replacing, &folding] {
        repo.cli()
            .args(["tag", "--plan"])
            .arg(plan)
            .assert()
            .code(1)
            .stderr(predicate::str::contains(
                "supplied release plan cannot be matched to the release commit",
            ));
    }
}
