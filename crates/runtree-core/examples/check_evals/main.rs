//! Read-only checks for the evaluation archive. Only frontmatter is deserialized;
//! the configurations and commands in reports are evidence, never executed.

mod report;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::ExitCode;
use std::sync::LazyLock;

use regex::Regex;
use report::Report;

type Check<T = ()> = Result<T, String>;
type Reports = BTreeMap<String, Report>; // Keyed by archive filename, also used by fixture_report.

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let pending_only = match args.as_slice() {
        [] => false,
        [arg] if arg == "--unprocessed" => true,
        _ => {
            eprintln!("Usage: cargo run -p runtree-core --example check_evals [-- --unprocessed]");
            return ExitCode::from(2);
        }
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../evals");
    match check_archive(&root, pending_only) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn document(root: &Path, path: &str) -> Check<String> {
    static SENSITIVE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"/(?:Users|home)/[^/\s]+/|-----BEGIN [\w ]*PRIVATE KEY-----").unwrap()
    });
    let text = fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"))?;
    if SENSITIVE.is_match(&text) {
        return Err(format!(
            "{path}: check redaction (personal path or private key)"
        ));
    }
    Ok(text)
}

fn documents(root: &Path, dir: &str) -> Check<Vec<String>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root.join(dir)).map_err(|e| format!("{dir}: {e}"))? {
        let entry = entry.map_err(|e| format!("{dir}: {e}"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{dir}: invalid filename"))?;
        if name.ends_with(".md")
            && name != "README.md"
            && !(dir == "reports" && name == "TEMPLATE.md")
        {
            files.push(name);
        }
    }
    files.sort();
    Ok(files)
}

fn check_archive(root: &Path, pending_only: bool) -> Check<String> {
    let template = report::frontmatter(&document(root, "reports/TEMPLATE.md")?)
        .map_err(|e| format!("reports/TEMPLATE.md: {e}"))?;
    let mut ids = BTreeSet::new();
    let mut reports = Reports::new();
    for file in documents(root, "reports")? {
        let path = format!("reports/{file}");
        let report = Report::parse(&document(root, &path)?, &template)
            .map_err(|e| format!("{path}: {e}"))?;
        if !ids.insert(report.id.clone()) {
            return Err(format!("{path}: duplicate trial_id {}", report.id));
        }
        reports.insert(file, report);
    }
    for (file, report) in &reports {
        report
            .check_fixture(file, &reports)
            .map_err(|e| format!("reports/{file}: {e}"))?;
    }

    let mut numbers = BTreeSet::new();
    for file in documents(root, "reviews")? {
        let path = format!("reviews/{file}");
        let text = document(root, &path)?;
        check_review(&file, &text, &mut numbers, &mut reports)
            .map_err(|e| format!("{path}: {e}"))?;
    }
    check_index(&document(root, "reports/README.md")?, &reports)
        .map_err(|e| format!("reports/README.md: {e}"))?;

    // Print paths only after validating both sides of every review link.
    let pending: Vec<_> = reports.iter().filter(|(_, r)| r.review.is_none()).collect();
    let mut output = String::new();
    if !pending_only {
        let total = reports.len();
        let count = pending.len();
        let noun = if total == 1 { "report" } else { "reports" };
        output = format!(
            "{total} {noun}: {} processed, {count} unprocessed.\n",
            total - count
        );
    }
    for (file, _) in pending {
        output.push_str(&format!("evals/reports/{file}\n"));
    }
    Ok(output)
}

fn section<'a>(text: &'a str, title: &'static str) -> Check<impl Iterator<Item = &'a str>> {
    if text.lines().filter(|line| line.trim_end() == title).count() != 1 {
        return Err(format!("expected one '{title}' section"));
    }
    Ok(text
        .lines()
        .skip_while(move |line| line.trim_end() != title)
        .skip(1)
        .take_while(|line| !line.starts_with("## ")))
}

fn check_review(
    file: &str,
    text: &str,
    numbers: &mut BTreeSet<String>,
    reports: &mut Reports,
) -> Check {
    static NAME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([0-9]{3,})-[a-z0-9-]+\.md$").unwrap());
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^- \[([a-z0-9]+)\]\(\.\./reports/([^)]+)\)").unwrap());
    let Some((_, [number])) = NAME.captures(file).map(|c| c.extract()) else {
        return Err("expected NNN-short-title.md".into());
    };
    if !numbers.insert(number.trim_start_matches('0').to_owned()) {
        return Err("duplicate review number".into());
    }
    let mut listed = false;
    for line in section(text, "## Reports processed")?.filter(|line| !line.trim().is_empty()) {
        let Some((_, [id, target])) = LINK.captures(line).map(|c| c.extract()) else {
            return Err("invalid report link in 'Reports processed'".into());
        };
        let report = reports
            .get_mut(target)
            .filter(|r| r.id == id)
            .ok_or_else(|| format!("{id}: invalid report link in 'Reports processed'"))?;
        if let Some(previous) = &report.review {
            return Err(format!("{id} already processed by {previous}"));
        }
        report.review = Some(format!("[Review {number}](../reviews/{file})"));
        listed = true;
    }
    if !listed {
        return Err("no reports listed".into());
    }
    Ok(())
}

fn check_index(text: &str, reports: &Reports) -> Check {
    let mut rows = section(text, "## Completed evaluations index")?
        .filter(|line| line.starts_with('|'))
        .map(|line| {
            line.trim_end()
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .collect::<Vec<_>>()
        });
    let header = rows.next().ok_or("missing index table")?;
    if !header.ends_with(&["Report", "Processed"]) {
        return Err("missing Report and Processed columns".into());
    }
    let mut seen = BTreeSet::new();
    for cells in rows.skip(1) {
        if cells.len() != header.len() {
            return Err("wrong column count".into());
        }
        let row: BTreeMap<_, _> = header.iter().copied().zip(cells).collect();
        let (id, file) = row["Report"]
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(')'))
            .and_then(|s| s.split_once("]("))
            .ok_or("invalid report link")?;
        let report = reports
            .get(file)
            .filter(|r| r.id == id)
            .ok_or_else(|| format!("{id}: invalid report link"))?;
        if !seen.insert(id) {
            return Err(format!("duplicate row for {id}"));
        }
        report.check_row(&row).map_err(|e| format!("{id}: {e}"))?;
    }
    for report in reports.values() {
        if !seen.contains(report.id.as_str()) {
            return Err(format!("missing row for {}", report.id));
        }
    }
    Ok(())
}
