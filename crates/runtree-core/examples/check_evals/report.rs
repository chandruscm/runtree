use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_yaml_ng::Value;
use sha2::{Digest, Sha256};

use super::{Check, Reports};

pub(super) struct Report {
    pub id: String,
    pub review: Option<String>,
    data: Value,
    passed: usize,
}

pub(super) fn frontmatter(text: &str) -> Check<Value> {
    static HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?ms)\A---\r?\n(.*?)^---\r?\n").unwrap());
    let header = HEADER.captures(text).ok_or("expected YAML frontmatter")?;
    // Avoid echoing arbitrary report content in CI diagnostics.
    let data: Value =
        serde_yaml_ng::from_str(&header[1]).map_err(|_| "invalid YAML frontmatter")?;
    if !data.is_mapping() {
        return Err("expected a frontmatter mapping".into());
    }
    Ok(data)
}

// The template defines required keys, including those with unobserved (null) values.
fn check_keys(data: &Value, template: &Value, prefix: &str) -> Check {
    let Some(fields) = template.as_mapping() else {
        return Ok(());
    };
    if !data.is_mapping() {
        return Err(format!(
            "expected a mapping for {}",
            prefix.trim_end_matches('.')
        ));
    }
    for (key, value) in fields {
        let name = key.as_str().ok_or("invalid template key")?;
        let field = data
            .get(name)
            .ok_or_else(|| format!("missing {prefix}{name}"))?;
        if value.is_mapping() {
            check_keys(field, value, &format!("{prefix}{name}."))?;
        }
    }
    Ok(())
}

impl Report {
    pub fn parse(text: &str, template: &Value) -> Check<Self> {
        let data = frontmatter(text)?;
        check_keys(&data, template, "")?;
        let id = data["trial_id"].as_str().unwrap_or_default();
        if id.is_empty()
            || !id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        {
            return Err("invalid trial_id".into());
        }
        if !matches!(data["evaluation_mode"].as_str(), Some("fresh" | "replay")) {
            return Err("invalid evaluation_mode".into());
        }
        if !matches!(
            data["outcome"].as_str(),
            Some("pass" | "partial" | "fail" | "blocked" | "invalid")
        ) {
            return Err("invalid outcome".into());
        }
        check_metrics(&data)?;
        check_config(&data, text)?;
        Ok(Self {
            id: id.to_owned(),
            review: None,
            passed: check_gates(&data)?,
            data,
        })
    }

    pub fn check_fixture(&self, file: &str, reports: &Reports) -> Check {
        let data = &self.data;
        // A missing or altered fixture may itself explain the result.
        if matches!(data["outcome"].as_str(), Some("blocked" | "invalid")) {
            return Ok(());
        }
        let source = &data["fixture_report"];
        if data["evaluation_mode"] == "fresh" {
            return if source.is_null() {
                Ok(())
            } else {
                Err("fresh trial specifies a fixture".into())
            };
        }
        let fixture = source
            .as_str()
            .filter(|name| *name != file)
            .and_then(|name| reports.get(name))
            .filter(|report| report.data["replayable"] == true)
            .ok_or("expected a replayable fixture_report")?;
        for field in [
            "project",
            "repo_commit",
            "config_sha256",
            "preset",
            "selections",
        ] {
            if data[field] != fixture.data[field] {
                return Err(format!("{field} differs from fixture"));
            }
        }
        Ok(())
    }

    pub fn check_row(&self, row: &BTreeMap<&str, &str>) -> Check {
        let data = &self.data;
        let rubric = data["rubric_score"].as_u64().map(|n| format!("{n}/12"));
        let gates = format!("{}/4", self.passed);
        for (column, expected) in [
            ("Date", data["date"].as_str()),
            ("Project", data["project"].as_str()),
            ("Mode", data["evaluation_mode"].as_str()),
            ("Outcome", data["outcome"].as_str()),
            ("Gates", Some(gates.as_str())),
            ("Rubric", Some(rubric.as_deref().unwrap_or("—"))),
            ("Processed", Some(self.review.as_deref().unwrap_or("—"))),
        ] {
            let value = expected.ok_or_else(|| format!("invalid {column}"))?;
            if row.get(column).copied() != Some(value) {
                return Err(format!("expected {column}: {value}"));
            }
        }
        for (column, expected) in [
            ("Tokens", &data["tokens"]["total"]),
            ("Setup Time", &data["timings_sec"]["total_agent_setup"]),
            (
                "2nd WT Start",
                &data["timings_sec"]["second_worktree_start"],
            ),
        ] {
            let cell = row.get(column).ok_or_else(|| format!("missing {column}"))?;
            if expected.is_null() && *cell == "—" {
                continue;
            }
            if !expected.is_number()
                || cell.replace(',', "").parse::<f64>().ok() != expected.as_f64()
            {
                return Err(format!("inconsistent {column}"));
            }
        }
        Ok(())
    }
}

fn check_metrics(data: &Value) -> Check {
    let scores = data["rubric_scores"]
        .as_mapping()
        .ok_or("invalid rubric_scores")?;
    if !data["rubric_score"].is_null() || !scores.values().all(Value::is_null) {
        let mut sum = 0;
        for score in scores.values() {
            sum += score
                .as_u64()
                .filter(|s| *s <= 2)
                .ok_or("inconsistent rubric")?;
        }
        if data["rubric_score"] != sum {
            return Err("inconsistent rubric".into());
        }
    }
    let times = &data["timings_sec"];
    for time in times.as_mapping().ok_or("invalid timings_sec")?.values() {
        if !time.is_null() && !time.as_f64().is_some_and(|t| t.is_finite() && t >= 0.0) {
            return Err("timings must be nonnegative seconds or null".into());
        }
    }
    let first = times["turn1_setup"].as_f64();
    let second = times["turn2_presets"].as_f64();
    match (first.zip(second), times["total_agent_setup"].as_f64()) {
        (None, None) => Ok(()),
        (Some((a, b)), Some(total)) if (a + b - total).abs() < 1e-6 => Ok(()),
        _ => Err("inconsistent setup time".into()),
    }
}

fn check_gates(data: &Value) -> Check<usize> {
    let gates = &data["gates"];
    if gates
        .as_mapping()
        .ok_or("invalid gates")?
        .values()
        .any(|g| !g.is_null() && !g.is_bool())
    {
        return Err("expected true, false or null gates".into());
    }
    // Unattempted checks reduce the pass count but cannot be the first failure.
    // Protocol 1 always requires a safety review, but earlier reports only
    // recorded source integrity and schema validity as separate flags.
    let configuration: &[&str] = if gates.get("configuration_safe").is_some() {
        &["zero_app_source_diff", "schema_valid", "configuration_safe"]
    } else {
        &["zero_app_source_diff", "schema_valid"]
    };
    let groups: [&[&str]; 4] = [
        configuration,
        &["main_cold_start_and_verify", "independent_oracle_main"],
        &["concurrent_second_worktree"],
        &["clean_teardown"],
    ];
    let passed = groups
        .iter()
        .filter(|group| group.iter().all(|&key| gates[key] == true))
        .count();
    let failed = groups
        .iter()
        .position(|group| group.iter().any(|&key| gates[key] == false));
    let assessment = &data["assessment"];
    if assessment["first_failed_gate"] != failed.map_or(Value::Null, |i| Value::from(i + 1)) {
        return Err("inconsistent first_failed_gate".into());
    }
    if data["outcome"] == "pass" {
        if passed != groups.len() {
            return Err("pass requires all gates".into());
        }
        if data["evaluation_mode"] == "fresh" && gates["context_uncontaminated"] != true {
            return Err("unaudited fresh pass".into());
        }
        if data["scenario"] != "standard" && assessment["scenario_passed"] != true {
            return Err("missing scenario pass".into());
        }
    }
    let checks = &data["verification"];
    for (scope, gate) in [
        ("main", "main_cold_start_and_verify"),
        ("linked", "concurrent_second_worktree"),
    ] {
        if gates[gate] == true {
            let count = &checks[format!("{scope}_configured")];
            if !count.as_u64().is_some_and(|n| n > 0) || *count != checks[format!("{scope}_passed")]
            {
                return Err(format!("incomplete {scope} verification"));
            }
        }
    }
    Ok(passed)
}

fn check_config(data: &Value, text: &str) -> Check {
    static BLOCK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?ms)^```yaml\r?\n(.*?)^```\r?$").unwrap());
    let section = text
        .split_once("\n## 6. Authored ")
        .map_or("", |(_, tail)| tail);
    let count = section
        .lines()
        .filter(|line| line.starts_with("```yaml"))
        .count();
    if data["replayable"] == true && (data["outcome"] != "pass" || count != 1) {
        return Err("replay requires a passing trial with archived YAML".into());
    }
    if count == 0 {
        return Ok(());
    }
    // Hash the original bytes between fences, including the final newline.
    let block = BLOCK
        .captures(section)
        .ok_or("incomplete YAML block in section 6")?;
    let digest = format!("{:x}", Sha256::digest(block[1].as_bytes()));
    if count != 1 || data["config_sha256"] != digest {
        return Err("check section 6 and config_sha256".into());
    }
    Ok(())
}
