// ---
// relationships:
//   tests: release-planning-and-records
// ---

//! An applied release that waits for its tags: `apply` folds the intents
//! still pending into it, and `tag` and `check` refuse a waiting release that
//! omits an intent that was pending before its version commit.

use assert_cmd::Command;
use predicates::prelude::*;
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
        git(&root, &["init", "-q", "-b", "main"]);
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
    repo.git(&["switch", "-q", "-c", "release/next"]);
    let (first_plan, _) = repo.apply_release("first-plan.json", "release 1.3.0");
    repo.git(&["switch", "-q", "main"]);
    repo.intent("change-c", c_bump, "Change C");
    repo.git(&["switch", "-q", "release/next"]);
    repo.git(&["rebase", "-q", "main"]);
    repo.git(&["switch", "-q", "main"]);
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

/// A release made by Intentional 0.5.0 and earlier on top of a waiting
/// release replaced its changelog section. Verification rebuilds it the way
/// its producing version made it, so it still verifies, while a release this
/// version made the same way fails.
#[test]
fn a_release_that_replaced_a_waiting_release_verifies_under_its_producing_version() {
    let (repo, _) = raced("minor");
    repo.write(
        "CHANGELOG.md",
        "# Changelog\n\n## 1.3.0\n\n### Features\n\n- Change C\n\n## 1.2.0\n\n### Features\n\n- Earlier release.\n",
    );
    fs::remove_file(repo.root.join(".intentional/intents/change-c.md")).expect("remove intent");
    repo.commit("release 1.3.0 as Intentional 0.5.0 applied it");
    repo.cli().arg("tag").assert().success();

    let (code, report) = repo.verify_report("sample@1.3.0");
    assert_eq!(code, Some(1), "{report:#}");
    assert!(
        codes(&report, "error").contains(&"materialized-tree-mismatch".to_owned()),
        "{report:#}"
    );

    let current = format!("generator: intentional {}", env!("CARGO_PKG_VERSION"));
    let message = repo
        .message("sample@1.3.0")
        .replace(&current, "generator: intentional 0.4.1");
    repo.forge("sample@1.3.0", &message);
    let (code, report) = repo.verify_report("sample@1.3.0");
    assert_eq!(code, Some(0), "{report:#}");
    assert!(codes(&report, "error").is_empty(), "{report:#}");
    assert_eq!(
        codes(&report, "advisory"),
        ["producing-version-differs".to_owned()]
    );
}
