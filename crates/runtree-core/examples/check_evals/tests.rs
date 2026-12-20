use super::*;
use sha2::{Digest, Sha256};
use tempfile::TempDir;

// Keep the test archive independent of which trials happen to be pending.
const TRIAL: &str = r#"---
trial_id: abc
date: "2026-12-20"
project: sample
evaluation_mode: fresh
outcome: pass
scenario: standard
fixture_report: null
repo_commit: same
config_sha256: null
replayable: false
preset: local
selections: {app: local}
rubric_score: 9
rubric_scores: {a: 2, b: 2, c: 2, d: 1, e: 1, f: 1}
timings_sec: {turn1_setup: 0.1, turn2_presets: 0.2, total_agent_setup: 0.3, second_worktree_start: 1}
tokens: {total: 1200}
assessment: {first_failed_gate: null, scenario_passed: null}
verification: {main_configured: 1, main_passed: 1, linked_configured: 2, linked_passed: 2}
gates:
  context_uncontaminated: true
  zero_app_source_diff: true
  schema_valid: true
  main_cold_start_and_verify: true
  independent_oracle_main: true
  concurrent_second_worktree: true
  clean_teardown: true
---
"#;

const INDEX: &str = "\
## Completed evaluations index
| Date | Project | Mode | Setup Time | 2nd WT Start | Tokens | Gates | Rubric | Outcome | Report | Processed |
|---|---|---|---|---|---|---|---|---|---|---|
| 2026-12-20 | sample | fresh | 0.3 | 1 | 1,200 | 4/4 | 9/12 | pass | [abc](a.md) | — |
";
const REVIEW: &str = "## Reports processed\n\n- [abc](../reports/a.md) — sample\n";
const LINK: &str = "[Review 001](../reviews/001-first.md)";

fn archive() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for folder in ["reports", "reviews"] {
        fs::create_dir(dir.path().join(folder)).unwrap();
    }
    for (name, text) in [
        ("TEMPLATE.md", TRIAL),
        ("README.md", INDEX),
        ("a.md", TRIAL),
    ] {
        fs::write(dir.path().join("reports").join(name), text).unwrap();
    }
    dir
}

#[test]
fn processing_requires_both_links_and_leaves_reports_unchanged() {
    let dir = archive();
    let root = dir.path();
    assert_eq!(check_archive(root, true).unwrap(), "evals/reports/a.md\n");
    fs::write(root.join("reviews/001-first.md"), REVIEW).unwrap();
    assert!(check_archive(root, true).unwrap_err().contains(LINK));
    fs::write(root.join("reports/README.md"), INDEX.replace('—', LINK)).unwrap();
    assert_eq!(check_archive(root, true).unwrap(), "");
    assert_eq!(
        check_archive(root, false).unwrap(),
        "1 report: 1 processed, 0 unprocessed.\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("reports/a.md")).unwrap(),
        TRIAL
    );
    fs::remove_file(root.join("reviews/001-first.md")).unwrap();
    assert!(check_archive(root, true).unwrap_err().contains("Processed"));
}

#[test]
fn trial_ids_and_review_numbers_are_unique_across_files() {
    let dir = archive();
    let root = dir.path();
    fs::write(root.join("reports/other.md"), TRIAL).unwrap();
    let error = check_archive(root, true).unwrap_err();
    assert!(error.contains("duplicate trial_id"), "{error}");
    fs::remove_file(root.join("reports/other.md")).unwrap();
    for file in ["001-first.md", "0001-second.md"] {
        fs::write(root.join("reviews").join(file), REVIEW).unwrap();
    }
    let error = check_archive(root, true).unwrap_err();
    assert!(error.contains("duplicate review number"), "{error}");
}

#[test]
fn citations_do_not_process_a_trial_and_duplicates_are_rejected() {
    let dir = archive();
    let root = dir.path();
    let row = INDEX
        .lines()
        .last()
        .unwrap()
        .replace("[abc](a.md)", "[xyz](b.md)");
    fs::write(root.join("reports/b.md"), TRIAL.replace("abc", "xyz")).unwrap();
    fs::write(
        root.join("reports/README.md"),
        INDEX.replace('—', LINK) + &row,
    )
    .unwrap();
    let review = format!("{REVIEW}\n## Findings\n\n- [xyz](../reports/b.md)\n");
    fs::write(root.join("reviews/001-first.md"), review).unwrap();
    assert_eq!(check_archive(root, true).unwrap(), "evals/reports/b.md\n");
    fs::write(root.join("reviews/002-next.md"), REVIEW).unwrap();
    assert!(
        check_archive(root, true)
            .unwrap_err()
            .contains("already processed")
    );
}

#[test]
fn index_must_cover_each_report_once_and_match_its_measurements() {
    let dir = archive();
    let root = dir.path();
    let row = INDEX.lines().last().unwrap();
    for (index, error) in [
        (INDEX.replace(row, ""), "missing row"),
        (INDEX.to_owned() + row, "duplicate row"),
        (INDEX.replace("a.md", "other.md"), "invalid report link"),
        (INDEX.replace("1,200", "12"), "Tokens"),
        (INDEX.replace("4/4", "3/4"), "Gates"),
    ] {
        fs::write(root.join("reports/README.md"), index).unwrap();
        assert!(check_archive(root, true).unwrap_err().contains(error));
    }
}

#[test]
fn malformed_evidence_fails_before_queue_output() {
    let dir = archive();
    for (from, to, error) in [
        ("main_passed: 1", "main_passed: 0", "main verification"),
        (
            "linked_configured: 2",
            "linked_configured: 0",
            "linked verification",
        ),
        (
            "context_uncontaminated: true",
            "context_uncontaminated: null",
            "unaudited",
        ),
        (
            "clean_teardown: true",
            "clean_teardown: false",
            "first_failed_gate",
        ),
        ("  schema_valid: true", "", "missing gates.schema_valid"),
        ("rubric_score: 9", "rubric_score: 7", "rubric"),
        ("turn1_setup: 0.1", "turn1_setup: 0.2", "setup time"),
        (
            "project: sample",
            "project: /home/example/path",
            "redaction",
        ),
    ] {
        fs::write(dir.path().join("reports/a.md"), TRIAL.replace(from, to)).unwrap();
        let message = check_archive(dir.path(), true).unwrap_err();
        assert!(message.contains(error), "{message}");
        assert!(!message.contains("/home/example/path"));
    }
}

#[test]
fn unsafe_configuration_fails_gate_one_even_when_the_schema_is_valid() {
    let dir = archive();
    let trial = TRIAL
        .replace("outcome: pass", "outcome: fail")
        .replace("first_failed_gate: null", "first_failed_gate: 1")
        .replace("gates:\n", "gates:\n  configuration_safe: false\n");
    let index = INDEX.replace("4/4", "3/4").replace("| pass |", "| fail |");
    fs::write(dir.path().join("reports/README.md"), index).unwrap();
    fs::write(dir.path().join("reports/a.md"), &trial).unwrap();
    assert_eq!(
        check_archive(dir.path(), true).unwrap(),
        "evals/reports/a.md\n"
    );

    fs::write(
        dir.path().join("reports/a.md"),
        trial.replace("configuration_safe: false", "configuration_safe: true"),
    )
    .unwrap();
    assert!(
        check_archive(dir.path(), true)
            .unwrap_err()
            .contains("first_failed_gate")
    );
}

#[test]
fn unattempted_gates_do_not_count_as_failures_or_passes() {
    let dir = archive();
    let trial = TRIAL.replace("outcome: pass", "outcome: blocked").replace(
        "concurrent_second_worktree: true",
        "concurrent_second_worktree: null",
    );
    let index = INDEX
        .replace("4/4", "3/4")
        .replace("| pass |", "| blocked |");
    fs::write(dir.path().join("reports/a.md"), trial).unwrap();
    fs::write(dir.path().join("reports/README.md"), index).unwrap();
    assert_eq!(
        check_archive(dir.path(), true).unwrap(),
        "evals/reports/a.md\n"
    );
}

#[test]
fn replay_requires_exact_fixture_inputs_and_the_final_yaml_newline() {
    let template = report::frontmatter(TRIAL).unwrap();
    let yaml = "version: 1\n";
    let digest = format!("{:x}", Sha256::digest(yaml));
    let text = TRIAL.replace("config_sha256: null", &format!("config_sha256: {digest}"))
        + &format!("\n## 6. Authored `runtree.yaml`\n\n```yaml\n{yaml}```\n");
    let source = text.replace("replayable: false", "replayable: true");
    assert!(Report::parse(&source.replace("version: 1", "version: 2"), &template).is_err());
    assert!(Report::parse(&source.replace("```\n", ""), &template).is_err());
    let reports = Reports::from([("a.md".into(), Report::parse(&source, &template).unwrap())]);
    let replay = text
        .replace("fresh", "replay")
        .replace("trial_id: abc", "trial_id: xyz")
        .replace("fixture_report: null", "fixture_report: a.md");
    let check = |text: &str| Report::parse(text, &template)?.check_fixture("b.md", &reports);
    check(&replay).unwrap();
    assert!(check(&replay.replace("a.md", "missing.md")).is_err());
    assert!(check(&replay.replace("app: local", "app: other")).is_err());
}
