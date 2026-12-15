use regex::Regex;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use runtree_protocol::ResolvedService;

static SHELL_META_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[;&|><\n`$()*?\[\]{}~]").expect("valid shell meta regex"));
static LEADING_ENV_ASSIGN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").expect("valid env assign regex"));

fn has_subcommand(tokens: &[String], candidates: &[&str]) -> bool {
    tokens.first().is_some_and(|t| candidates.contains(&t.as_str()))
}

// Consume only documented global options. Never search arbitrary positional
// arguments for a subcommand (e.g. `wrangler deploy dev`).
fn after_global_options<'a>(tool: &str, mut args: &'a [String]) -> Option<&'a [String]> {
    while let Some(arg) = args.first() {
        let (key, inline) = arg.split_once('=').map_or((arg.as_str(), false), |(key, _)| (key, true));
        let takes_value = match (tool, key) {
            ("flask", "--app" | "-A" | "--env-file" | "-e")
            | ("wrangler", "--config" | "-c" | "--cwd" | "--env" | "-e" | "--env-file")
            | ("vite", "--config" | "-c" | "--mode" | "-m" | "--base" | "--logLevel" | "-l")
            | ("hugo", "--config" | "--source" | "-s" | "--environment" | "-e") => true,
            ("flask", "--debug" | "--no-debug")
            | ("vite", "--force" | "--profile" | "--clearScreen" | "--no-clearScreen")
            | ("next", "--turbo" | "--turbopack" | "--webpack") => false,
            _ => break,
        };
        args = args.get(if takes_value && !inline { 2 } else { 1 }..)?;
    }
    Some(args)
}

fn classify_tool_with_tail(base: &str, tail: &[String]) -> Option<String> {
    if tail.iter().any(|t| matches!(t.as_str(), "--help" | "-h" | "--version" | "-V")) {
        return None;
    }
    let tail = after_global_options(base, tail)?;
    let default_server = tail.first().is_none_or(|t| t.starts_with('-'));
    match base {
        // `vite [root]` starts the server; build and optimize are separate commands.
        "vite" if !has_subcommand(tail, &["build", "optimize", "help"]) => Some(base.into()),
        "next" if default_server || has_subcommand(tail, &["dev", "start"]) => Some(base.into()),
        "expo" if default_server || has_subcommand(tail, &["start"]) => Some(base.into()),
        "astro" | "nuxt" | "nuxi" | "svelte-kit"
            if has_subcommand(tail, &["dev", "preview"]) => Some(base.into()),
        "react-router" | "remix" | "storybook" if has_subcommand(tail, &["dev"]) => Some(base.into()),
        "ng" if has_subcommand(tail, &["serve", "s"]) => Some(base.into()),
        "parcel" if default_server || has_subcommand(tail, &["serve"])
            || tail.first().is_some_and(|s| s.ends_with(".html")) => Some(base.into()),
        "uvicorn" | "gunicorn" => Some(base.into()),
        "start-storybook" => Some("storybook".into()),
        "webpack-dev-server" => Some("webpack".into()),
        "wrangler" if has_subcommand(tail, &["dev"]) => Some("wrangler".to_string()),
        "fastapi" if has_subcommand(tail, &["dev", "run"]) => Some("fastapi".to_string()),
        "flask" if has_subcommand(tail, &["run"]) => Some("flask".to_string()),
        "rails" if has_subcommand(tail, &["s", "server"]) => Some("rails".to_string()),
        "webpack" if has_subcommand(tail, &["serve"]) => Some("webpack".to_string()),
        "docusaurus" if has_subcommand(tail, &["start"]) => Some("docusaurus".to_string()),
        "hugo" if has_subcommand(tail, &["server", "serve"]) => Some("hugo".to_string()),
        "eleventy" if tail.iter().any(|t| t == "--serve") => Some("eleventy".to_string()),
        _ => None,
    }
}

/// Returns `true` when a command requires execution via `sh -c` rather than direct `exec`.
pub fn needs_shell_wrapper(command: &str) -> bool {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return true;
    }
    SHELL_META_RE.is_match(trimmed) || LEADING_ENV_ASSIGN_RE.is_match(trimmed)
}

/// Splits a simple command string into argv tokens respecting quotes and escapes.
/// Returns `None` if quotes are unbalanced.
pub fn tokenize_simple_command(command: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut has_token = false;

    for ch in command.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        if let Some(q) = quote {
            if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\\' => {
                escaped = true;
                has_token = true;
            }
            '\'' | '"' => {
                quote = Some(ch);
                has_token = true;
            }
            c if c.is_whitespace() => {
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            _ => {
                current.push(ch);
                has_token = true;
            }
        }
    }

    if quote.is_some() || escaped {
        return None;
    }
    if has_token {
        tokens.push(current);
    }
    Some(tokens)
}

fn basename_lower(s: &str) -> String {
    s.rsplit('/').next().unwrap_or(s).to_ascii_lowercase()
}

/// Recognizes the underlying dev-server binary inside an argv slice, transparently
/// unwrapping common CLI wrappers (`KEY=VAL`, `cross-env`, `env`, `dotenv --`, `dotenvx run --`,
/// `npx`, `bunx`, `pnpm exec`, `yarn`, `uv run`, `python -m`, `./node_modules/.bin/<tool>`).
fn detect_direct_framework_tool(tokens: &[String]) -> Option<String> {
    let mut idx = 0usize;
    while idx < tokens.len() {
        let tok = &tokens[idx];
        // Skip leading POSIX env assignments (e.g. `NODE_ENV=development vite`)
        if LEADING_ENV_ASSIGN_RE.is_match(tok) {
            idx += 1;
            continue;
        }
        let base = basename_lower(tok);
        let tail = &tokens[idx + 1..];
        if let Some(tool) = classify_tool_with_tail(&base, tail) {
            return Some(tool);
        }
        match base.as_str() {
            "cross-env" | "env" => {
                idx += 1;
                while idx < tokens.len()
                    && (LEADING_ENV_ASSIGN_RE.is_match(&tokens[idx]) || tokens[idx].starts_with('-'))
                {
                    idx += 1;
                }
                continue;
            }
            "dotenv" | "dotenv-cli" => {
                // Skip flags (`-e .env`, `-c`, `-o`, etc.) up to `--` (or first bare command)
                idx += 1;
                while idx < tokens.len() {
                    let cur = tokens[idx].as_str();
                    if cur == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(cur, "-e" | "-p" | "-v" | "-f") {
                        idx += 2;
                        continue;
                    }
                    if cur.starts_with('-') {
                        idx += 1;
                        continue;
                    }
                    break;
                }
                continue;
            }
            "dotenvx" => {
                idx += 1;
                if tokens.get(idx).map(String::as_str) == Some("run") {
                    idx += 1;
                }
                while idx < tokens.len() {
                    let cur = tokens[idx].as_str();
                    if cur == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(cur, "-f" | "--env-file") {
                        idx += 2;
                        continue;
                    }
                    if cur.starts_with('-') {
                        idx += 1;
                        continue;
                    }
                    break;
                }
                continue;
            }
            "npx" | "bunx" | "yarn" => {
                idx += 1;
                while idx < tokens.len() && tokens[idx].starts_with('-') {
                    idx += 1;
                }
                continue;
            }
            "bundle" => {
                if tokens.get(idx + 1).map(String::as_str) == Some("exec") {
                    idx += 2;
                    continue;
                }
                return None;
            }
            "uv" | "poetry" | "pipenv" => {
                if tokens.get(idx + 1).map(String::as_str) == Some("run") {
                    idx += 2;
                    while idx < tokens.len() && tokens[idx].starts_with('-') {
                        idx += 1;
                    }
                    continue;
                }
                return None;
            }
            "pnpm" => {
                let mut cur = idx + 1;
                while cur < tokens.len() {
                    let t = tokens[cur].as_str();
                    if matches!(t, "--filter" | "-F" | "--dir" | "-C") {
                        cur += 2;
                        continue;
                    }
                    if t.starts_with("--filter=") || t.starts_with("--dir=") || t.starts_with('-') {
                        cur += 1;
                        continue;
                    }
                    break;
                }
                if let Some(second) = tokens.get(cur).map(String::as_str) {
                    if second == "exec" || second == "dlx" {
                        idx = cur + 1;
                        continue;
                    }
                    let b = basename_lower(second);
                    if let Some(tool) = classify_tool_with_tail(&b, &tokens[cur + 1..]) {
                        return Some(tool);
                    }
                }
                return None;
            }
            "python" | "python3" => {
                if tokens.get(idx + 1).map(String::as_str) == Some("-m") {
                    if let Some(module) = tokens.get(idx + 2) {
                        let m = basename_lower(module);
                        if let Some(tool) = classify_tool_with_tail(&m, &tokens[idx + 3..]) {
                            return Some(tool);
                        }
                    }
                }
                if let Some(script) = tokens.get(idx + 1) {
                    if basename_lower(script) == "manage.py"
                        && has_subcommand(&tokens[idx + 2..], &["runserver"])
                    {
                        return Some("django".to_string());
                    }
                }
                return None;
            }
            "php" => {
                if let Some(script) = tokens.get(idx + 1) {
                    if basename_lower(script) == "artisan"
                        && has_subcommand(&tokens[idx + 2..], &["serve"])
                    {
                        return Some("artisan".to_string());
                    }
                }
                return None;
            }
            _ => return None,
        }
    }

    None
}

/// Extracts `(package_manager, optional_workspace_selector, script_name)` when `tokens`
/// invokes a `package.json` script — including monorepo workspace filters such as
/// `pnpm --filter ./apps/client run dev`, `pnpm -F @app/web dev`, `pnpm --dir apps/client dev`,
/// `npm -w apps/client run dev`, `npm --prefix apps/client run dev`, `yarn --cwd apps/client dev`,
/// `yarn workspace @app/web dev`, and `bun --cwd apps/client run dev`.
fn detect_package_script_call(tokens: &[String]) -> Option<(&'static str, Option<String>, String)> {
    if tokens.is_empty() {
        return None;
    }
    let pm = basename_lower(&tokens[0]);
    match pm.as_str() {
        "npm" => {
            let mut idx = 1usize;
            let mut selector: Option<String> = None;
            while idx < tokens.len() {
                let t = tokens[idx].as_str();
                if matches!(t, "-w" | "--workspace" | "--prefix") {
                    if let Some(v) = tokens.get(idx + 1) {
                        selector = Some(v.clone());
                    }
                    idx += 2;
                    continue;
                }
                if let Some(v) = t
                    .strip_prefix("--workspace=")
                    .or_else(|| t.strip_prefix("--prefix="))
                {
                    selector = Some(v.to_string());
                    idx += 1;
                    continue;
                }
                if t.starts_with('-') {
                    idx += 1;
                    continue;
                }
                break;
            }
            match tokens.get(idx).map(String::as_str) {
                Some("run") | Some("run-script") => {
                    let script = tokens.get(idx + 1)?;
                    if !script.starts_with('-') {
                        return Some(("npm", selector, script.clone()));
                    }
                    None
                }
                Some("start") => Some(("npm", selector, "start".to_string())),
                _ => None,
            }
        }
        "pnpm" => {
            let mut idx = 1usize;
            let mut selector: Option<String> = None;
            while idx < tokens.len() {
                let t = tokens[idx].as_str();
                if matches!(t, "--filter" | "-F" | "--dir" | "-C") {
                    if let Some(v) = tokens.get(idx + 1) {
                        selector = Some(v.clone());
                    }
                    idx += 2;
                    continue;
                }
                if let Some(v) = t
                    .strip_prefix("--filter=")
                    .or_else(|| t.strip_prefix("--dir="))
                {
                    selector = Some(v.to_string());
                    idx += 1;
                    continue;
                }
                if t.starts_with('-') {
                    idx += 1;
                    continue;
                }
                break;
            }
            match tokens.get(idx).map(String::as_str) {
                Some("run") => {
                    let script = tokens.get(idx + 1)?;
                    if !script.starts_with('-') {
                        return Some(("pnpm", selector, script.clone()));
                    }
                    None
                }
                Some(s)
                    if !s.starts_with('-')
                        && !matches!(
                            s,
                            "exec" | "dlx" | "add" | "install" | "i" | "remove" | "test"
                        ) =>
                {
                    Some(("pnpm", selector, s.to_string()))
                }
                _ => None,
            }
        }
        "yarn" => {
            let mut idx = 1usize;
            let mut selector: Option<String> = None;
            while idx < tokens.len() {
                let t = tokens[idx].as_str();
                if t == "--cwd" {
                    if let Some(v) = tokens.get(idx + 1) {
                        selector = Some(v.clone());
                    }
                    idx += 2;
                    continue;
                }
                if let Some(v) = t.strip_prefix("--cwd=") {
                    selector = Some(v.to_string());
                    idx += 1;
                    continue;
                }
                if t.starts_with('-') {
                    idx += 1;
                    continue;
                }
                break;
            }
            if tokens.get(idx).map(String::as_str) == Some("workspace") {
                if let Some(ws) = tokens.get(idx + 1) {
                    selector = Some(ws.clone());
                    idx += 2;
                }
            }
            match tokens.get(idx).map(String::as_str) {
                Some("run") => {
                    let script = tokens.get(idx + 1)?;
                    if !script.starts_with('-') {
                        return Some(("yarn", selector, script.clone()));
                    }
                    None
                }
                Some(s)
                    if !s.starts_with('-')
                        && !matches!(s, "add" | "install" | "remove" | "dlx" | "exec") =>
                {
                    Some(("yarn", selector, s.to_string()))
                }
                _ => None,
            }
        }
        "bun" => {
            let mut idx = 1usize;
            let mut selector: Option<String> = None;
            while idx < tokens.len() {
                let t = tokens[idx].as_str();
                if matches!(t, "--cwd" | "--filter") {
                    if let Some(v) = tokens.get(idx + 1) {
                        selector = Some(v.clone());
                    }
                    idx += 2;
                    continue;
                }
                if let Some(v) = t
                    .strip_prefix("--cwd=")
                    .or_else(|| t.strip_prefix("--filter="))
                {
                    selector = Some(v.to_string());
                    idx += 1;
                    continue;
                }
                if t.starts_with('-') {
                    idx += 1;
                    continue;
                }
                break;
            }
            match tokens.get(idx).map(String::as_str) {
                Some("run") => {
                    let script = tokens.get(idx + 1)?;
                    if !script.starts_with('-') {
                        return Some(("bun", selector, script.clone()));
                    }
                    None
                }
                Some(s)
                    if !s.starts_with('-')
                        && !matches!(s, "add" | "install" | "i" | "remove" | "x" | "test") =>
                {
                    Some(("bun", selector, s.to_string()))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Resolves a workspace selector (`./apps/client`, `apps/client`, or package name `@docmost/client`)
/// relative to `cwd` to the directory containing its `package.json`.
fn resolve_workspace_pkg_dir(cwd: &Path, selector: &str) -> Option<std::path::PathBuf> {
    let clean = selector
        .trim()
        .trim_end_matches("...")
        .trim_start_matches("...")
        .trim_end_matches('^')
        .trim_start_matches('^')
        .trim();
    if clean.is_empty() {
        return None;
    }

    // 1. Direct relative directory path (`./apps/client`, `apps/client`, `packages/web`)
    let direct = cwd.join(clean);
    if direct.join("package.json").is_file() {
        return Some(direct);
    }

    // 2. Workspace package name lookup (`@org/client` or `client`) across common monorepo containers
    for container in ["apps", "packages", "services", "libs", "web", "frontend", "backend"] {
        let parent = cwd.join(container);
        let Ok(entries) = fs::read_dir(&parent) else {
            continue;
        };
        for entry in entries.flatten() {
            let sub = entry.path();
            if !sub.is_dir() {
                continue;
            }
            let pkg_path = sub.join("package.json");
            if !pkg_path.is_file() {
                continue;
            }
            if let Ok(raw) = fs::read_to_string(&pkg_path) {
                if let Ok(pkg) = serde_json::from_str::<Value>(&raw) {
                    if pkg.get("name").and_then(Value::as_str) == Some(clean) {
                        return Some(sub);
                    }
                }
            }
            if sub.file_name().and_then(|n| n.to_str()) == Some(clean) {
                return Some(sub);
            }
        }
    }

    None
}

/// Peeks at `<cwd>/package.json` `scripts.<script_name>` and tokenizes it if it contains
/// no shell chaining operators (`&&`, `;`, `|`, redirects). Leading `KEY=VAL` assignments are allowed.
fn resolve_package_json_script_tokens(cwd: &Path, script_name: &str) -> Option<Vec<String>> {
    let raw = fs::read_to_string(cwd.join("package.json")).ok()?;
    let pkg: Value = serde_json::from_str(&raw).ok()?;
    let script_cmd = pkg.get("scripts")?.get(script_name)?.as_str()?.trim();
    if script_cmd.is_empty() || SHELL_META_RE.is_match(script_cmd) {
        return None;
    }
    tokenize_simple_command(script_cmd)
}

fn has_flag(tokens: &[String], flags: &[&str]) -> bool {
    tokens
        .iter()
        .any(|t| flags.iter().any(|f| t == f || t.starts_with(&format!("{f}="))
            || (f.len() == 2 && t.strip_prefix(f).is_some_and(|v| {
                !v.is_empty() && (*f != "-p" || v.bytes().all(|b| b.is_ascii_digit()))
            }))))
}

fn compute_framework_flags(
    tool: &str,
    port_str: &str,
    bind_host: Option<&str>,
    outer_tokens: &[String],
    inner_tokens: Option<&[String]>,
) -> Vec<String> {
    let flag_present = |flags: &[&str]| -> bool {
        has_flag(outer_tokens, flags) || inner_tokens.map(|t| has_flag(t, flags)).unwrap_or(false)
    };

    let port_already_set = flag_present(&["--port", "-p"]);
    let host_already_set = flag_present(&["--host", "-H", "--hostname"]);
    let mut added = Vec::new();

    match tool {
        "vite" => {
            if !port_already_set {
                added.push("--port".into());
                added.push(port_str.to_string());
            }
            if !flag_present(&["--strictPort", "--strict-port", "--no-strictPort", "--no-strict-port"]) {
                added.push("--strictPort".into());
            }
            if let Some(h) = bind_host {
                if !host_already_set {
                    added.push("--host".into());
                    added.push(h.to_string());
                }
            }
        }
        "next" => {
            if !port_already_set {
                added.push("-p".into());
                added.push(port_str.to_string());
            }
            if let Some(h) = bind_host {
                if !host_already_set {
                    added.push("-H".into());
                    added.push(h.to_string());
                }
            }
        }
        "expo" => {
            if !port_already_set {
                added.push("--port".into());
                added.push(port_str.to_string());
            }
        }
        "wrangler" => {
            if !port_already_set {
                added.push("--port".into());
                added.push(port_str.to_string());
            }
            if let Some(h) = bind_host {
                if !flag_present(&["--ip", "--host"]) {
                    added.push("--ip".into());
                    added.push(h.to_string());
                }
            }
        }
        "rails" => {
            if !port_already_set {
                added.push("-p".into());
                added.push(port_str.to_string());
            }
            if let Some(h) = bind_host {
                if !flag_present(&["-b", "--binding"]) {
                    added.push("-b".into());
                    added.push(h.to_string());
                }
            }
        }
        "gunicorn" => {
            if !flag_present(&["-b", "--bind"]) {
                added.push("-b".into());
                match bind_host {
                    Some(h) => added.push(format!("{h}:{port_str}")),
                    None => added.push(format!(":{port_str}")),
                }
            }
        }
        "django" => {
            let has_addr_arg = |toks: &[String]| -> bool {
                if let Some(pos) = toks.iter().position(|t| t == "runserver") {
                    toks[pos + 1..].iter().any(|t| {
                        !t.starts_with('-')
                            && (t.chars().all(|c| c.is_ascii_digit()) || t.contains(':'))
                    })
                } else {
                    false
                }
            };
            let already_has_addr = has_addr_arg(outer_tokens)
                || inner_tokens.map(has_addr_arg).unwrap_or(false);
            if !already_has_addr {
                match bind_host {
                    Some(h) => added.push(format!("{h}:{port_str}")),
                    None => added.push(port_str.to_string()),
                }
            }
        }
        "storybook" => {
            if !port_already_set {
                added.push("-p".into());
                added.push(port_str.to_string());
            }
            if let Some(h) = bind_host {
                if !host_already_set {
                    added.push("--host".into());
                    added.push(h.to_string());
                }
            }
        }
        "hugo" => {
            if !port_already_set {
                added.push("--port".into());
                added.push(port_str.to_string());
            }
            if let Some(h) = bind_host {
                if !flag_present(&["--bind"]) {
                    added.push("--bind".into());
                    added.push(h.to_string());
                }
            }
        }
        "artisan" => {
            if !port_already_set {
                added.push(format!("--port={port_str}"));
            }
            if let Some(h) = bind_host {
                if !host_already_set {
                    added.push(format!("--host={h}"));
                }
            }
        }
        "eleventy" => {
            if !port_already_set {
                added.push(format!("--port={port_str}"));
            }
        }
        "astro" | "nuxt" | "nuxi" | "react-router" | "remix" | "svelte-kit" | "ng" | "uvicorn"
        | "fastapi" | "flask" | "webpack" | "parcel" | "docusaurus" => {
            if !port_already_set {
                added.push("--port".into());
                added.push(port_str.to_string());
            }
            if let Some(h) = bind_host {
                if !host_already_set {
                    added.push("--host".into());
                    added.push(h.to_string());
                }
            }
        }
        _ => {}
    }

    added
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchCommand {
    /// Execute directly with argv (no intermediate shell process).
    Direct(Vec<String>),
    /// Execute via `/bin/sh -c <script>`.
    Shell(String),
}

impl LaunchCommand {
    pub fn display_string(&self) -> String {
        match self {
            Self::Direct(argv) => argv.join(" "),
            Self::Shell(s) => s.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchPlan {
    pub launch: LaunchCommand,
    pub framework: Option<String>,
    pub injected_flags: Vec<String>,
}

/// Prepares the final launch command for a service, optionally inspecting `<cwd>/package.json`
/// scripts and injecting `--port` (and optional `--host` when `bind_host` is `Some`) CLI flags
/// for well-known dev frameworks when not already present.
pub fn build_launch_plan_with_host(
    command: &str,
    cwd: Option<&Path>,
    allocated_port: Option<&str>,
    bind_host: Option<&str>,
    inject_flags: bool,
) -> LaunchPlan {
    if needs_shell_wrapper(command) {
        return LaunchPlan {
            launch: LaunchCommand::Shell(command.trim().to_string()),
            framework: None,
            injected_flags: vec![],
        };
    }
    let Some(mut tokens) = tokenize_simple_command(command) else {
        return LaunchPlan {
            launch: LaunchCommand::Shell(command.trim().to_string()),
            framework: None,
            injected_flags: vec![],
        };
    };
    if tokens.is_empty() {
        return LaunchPlan {
            launch: LaunchCommand::Shell(command.trim().to_string()),
            framework: None,
            injected_flags: vec![],
        };
    }

    let mut detected_framework = detect_direct_framework_tool(&tokens);
    let mut inner_script_tokens: Option<Vec<String>> = None;
    let mut needs_npm_separator = false;

    if detected_framework.is_none() {
        if let (Some(dir), Some((pm, workspace_sel, script_name))) =
            (cwd, detect_package_script_call(&tokens))
        {
            let pkg_dir_opt = match workspace_sel.as_deref() {
                Some(sel) => resolve_workspace_pkg_dir(dir, sel),
                None => Some(dir.to_path_buf()),
            };
            if let Some(pkg_dir) = pkg_dir_opt {
                if let Some(script_tokens) =
                    resolve_package_json_script_tokens(&pkg_dir, &script_name)
                {
                    if let Some(tool) = detect_direct_framework_tool(&script_tokens) {
                        detected_framework = Some(tool);
                        inner_script_tokens = Some(script_tokens);
                        needs_npm_separator = pm == "npm";
                    }
                }
            }
        }
    }

    let mut injected = Vec::new();
    if inject_flags {
        if let (Some(port_str), Some(tool)) = (allocated_port, &detected_framework) {
            injected = compute_framework_flags(
                tool,
                port_str,
                bind_host,
                &tokens,
                inner_script_tokens.as_deref(),
            );
            if !injected.is_empty() {
                if needs_npm_separator && !tokens.iter().any(|t| t == "--") {
                    tokens.push("--".into());
                }
                tokens.extend(injected.iter().cloned());
            }
        }
    }

    LaunchPlan {
        launch: LaunchCommand::Direct(tokens),
        framework: detected_framework,
        injected_flags: injected,
    }
}

/// Convenience wrapper for proxy-mode callers passing an explicit `bind_host`.
pub fn build_launch_plan(
    command: &str,
    cwd: Option<&Path>,
    allocated_port: Option<&str>,
    bind_host: &str,
    inject_flags: bool,
) -> LaunchPlan {
    build_launch_plan_with_host(command, cwd, allocated_port, Some(bind_host), inject_flags)
}

/// Runtime launch wrapper accepting optional `bind_host` (`None` in `route.mode: direct` injects port flags only).
pub fn build_launch_command_with_host(
    command: &str,
    cwd: Option<&Path>,
    allocated_port: Option<u16>,
    bind_host: Option<&str>,
    inject_flags: bool,
) -> LaunchCommand {
    let port_str = allocated_port.map(|p| p.to_string());
    build_launch_plan_with_host(command, cwd, port_str.as_deref(), bind_host, inject_flags).launch
}

/// Convenience wrapper for runtime launches where `bind_host` is always set.
pub fn build_launch_command(
    command: &str,
    cwd: Option<&Path>,
    allocated_port: Option<u16>,
    bind_host: &str,
    inject_flags: bool,
) -> LaunchCommand {
    build_launch_command_with_host(command, cwd, allocated_port, Some(bind_host), inject_flags)
}

/// Computes the dry-run preview of `effectiveCommand`, `frameworkDetected`, and `injectedFlags`
/// using a service-specific symbol until the routed port is known.
pub fn preview_dry_run_command(
    service: &ResolvedService,
) -> (String, Option<String>, Vec<String>) {
    let (port_placeholder, bind_host, inject) = match &service.route {
        Some(r) => {
            let p = r
                .allocated_port
                .or(r.app_port)
                .map(|ap| ap.to_string())
                .unwrap_or_else(|| crate::resolver::port_preview(&service.id, None));
            (Some(p), r.bind_host.as_deref(), r.inject_flags)
        }
        None => (None, None, false),
    };
    let plan = build_launch_plan_with_host(
        &service.command,
        Some(Path::new(service.splits.iter().find(|s| s.run)
            .map(|s| &s.cwd).unwrap_or(&service.cwd))),
        port_placeholder.as_deref(),
        bind_host,
        inject,
    );
    (
        plan.launch.display_string(),
        plan.framework,
        plan.injected_flags,
    )
}

const VERSION_PROBED_RUNTIMES: &[&str] = &[
    "pnpm", "npm", "yarn", "bun", "node", "python", "python3", "uv", "cargo", "go", "ruby",
    "bundle", "php", "docker", "podman",
];

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicePreflightResult {
    pub service: String,
    pub binary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    /// Machine-readable status: `"ok"` | `"reused_external"` | `"daemon_stopped"` | `"sandbox_restricted"` | `"missing"` | `"broken"`.
    pub status: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandbox_restricted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

pub fn looks_like_sandbox_permission_error(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    if lower.contains("operation not permitted")
        || lower.contains("permission denied")
        || lower.contains("eperm")
        || lower.contains("eacces")
        || lower.contains("read-only file system")
        || lower.contains("erofs")
        || lower.contains("sandbox")
    {
        return true;
    }
    // Corepack / nvm / volta shim failures when sandbox blocks ~/.cache, ~/.nvm, ~/.volta, or outbound network
    let is_shim_cache = lower.contains("corepack")
        || lower.contains(".cache/node/corepack")
        || lower.contains("/.nvm/")
        || lower.contains("/.volta/");
    is_shim_cache
        && (lower.contains("enotfound")
            || lower.contains("eai_again")
            || lower.contains("fetch failed")
            || lower.contains("unable to download")
            || lower.contains("cannot find matching keyid")
            || lower.contains("cannot access")
            || lower.contains("cannot find module")
            || lower.contains("module_not_found")
            || lower.contains("enoent")
            || lower.contains("network"))
}

/// Returns the first command segment before any unquoted `;`, `|`, or `&&` shell separator.
fn first_unquoted_command_segment(command: &str) -> &str {
    let bytes = command.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && !in_single && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
            i += 1;
            continue;
        }
        if b == b'"' && !in_single {
            in_double = !in_double;
            i += 1;
            continue;
        }
        if !in_single && !in_double {
            if b == b';' || b == b'|' {
                return command[..i].trim();
            }
            if b == b'&' && i + 1 < bytes.len() && bytes[i + 1] == b'&' {
                return command[..i].trim();
            }
        }
        i += 1;
    }
    command.trim()
}

/// Extracts the primary executable token from a service command string (skipping leading `KEY=VAL`,
/// `env`, `cross-env`, `dotenv --`, `dotenvx run --`, and taking the first command before unquoted shell chaining).
pub fn extract_primary_executable(command: &str) -> Option<String> {
    let first_segment = first_unquoted_command_segment(command);
    let tokens = tokenize_simple_command(first_segment)?;
    let mut idx = 0usize;
    while idx < tokens.len() {
        let tok = &tokens[idx];
        if LEADING_ENV_ASSIGN_RE.is_match(tok) {
            idx += 1;
            continue;
        }
        let base = basename_lower(tok);
        match base.as_str() {
            "env" | "cross-env" => {
                idx += 1;
                while idx < tokens.len()
                    && (LEADING_ENV_ASSIGN_RE.is_match(&tokens[idx]) || tokens[idx].starts_with('-'))
                {
                    idx += 1;
                }
            }
            "dotenv" | "dotenv-cli" => {
                idx += 1;
                while idx < tokens.len() {
                    let cur = tokens[idx].as_str();
                    if cur == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(cur, "-e" | "-p" | "-v" | "-f") {
                        idx += 2;
                        continue;
                    }
                    if cur.starts_with('-') {
                        idx += 1;
                        continue;
                    }
                    break;
                }
            }
            "dotenvx" => {
                idx += 1;
                if tokens.get(idx).map(String::as_str) == Some("run") {
                    idx += 1;
                }
                while idx < tokens.len() {
                    let cur = tokens[idx].as_str();
                    if cur == "--" {
                        idx += 1;
                        break;
                    }
                    if matches!(cur, "-f" | "--env-file") {
                        idx += 2;
                        continue;
                    }
                    if cur.starts_with('-') {
                        idx += 1;
                        continue;
                    }
                    break;
                }
            }
            "exec" => {
                idx += 1;
            }
            _ => return Some(tok.clone()),
        }
    }
    None
}

fn is_executable_file(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.is_file() && (m.permissions().mode() & 0o111) != 0)
        .unwrap_or(false)
}

enum ResolveBinError {
    PermissionDenied { path: std::path::PathBuf, message: String },
    Missing(String),
    Broken(String),
}

fn check_candidate_binary(bin: &str, candidate: &Path) -> Option<Result<std::path::PathBuf, ResolveBinError>> {
    match fs::symlink_metadata(candidate) {
        Ok(sym) => {
            if sym.file_type().is_symlink() {
                match fs::metadata(candidate) {
                    Ok(meta) if meta.is_file() => {
                        use std::os::unix::fs::PermissionsExt;
                        if (meta.permissions().mode() & 0o111) != 0 {
                            return Some(Ok(candidate.to_path_buf()));
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                        return Some(Err(ResolveBinError::PermissionDenied {
                            path: candidate.to_path_buf(),
                            message: format!(
                                "Permission denied resolving symlink target for `{bin}` at {} ({e}) — re-run unsandboxed to verify",
                                candidate.display()
                            ),
                        }));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return Some(Err(ResolveBinError::Broken(format!(
                            "Broken symlink for `{bin}` at {} (dangling target)",
                            candidate.display()
                        ))));
                    }
                    _ => {}
                }
            } else if is_executable_file(candidate) {
                return Some(Ok(candidate.to_path_buf()));
            }
            None
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            Some(Err(ResolveBinError::PermissionDenied {
                path: candidate.to_path_buf(),
                message: format!(
                    "Permission denied inspecting `{bin}` at {} ({e}) — re-run unsandboxed to verify",
                    candidate.display()
                ),
            }))
        }
        Err(_) => None,
    }
}

fn resolve_executable_in_path(
    bin: &str,
    cwd: &Path,
    effective_path: Option<&str>,
) -> Result<std::path::PathBuf, ResolveBinError> {
    if bin.contains('/') {
        let candidate = if Path::new(bin).is_absolute() {
            std::path::PathBuf::from(bin)
        } else {
            cwd.join(bin)
        };
        if let Some(res) = check_candidate_binary(bin, &candidate) {
            return res;
        }
        return Err(ResolveBinError::Missing(format!(
            "Executable not found or not executable: {}",
            candidate.display()
        )));
    }

    let mut first_perm_denied: Option<ResolveBinError> = None;
    if let Some(path_str) = effective_path {
        for dir in std::env::split_paths(path_str) {
            let candidate = dir.join(bin);
            match check_candidate_binary(bin, &candidate) {
                Some(Ok(found)) => return Ok(found),
                Some(Err(err @ ResolveBinError::PermissionDenied { .. })) => {
                    if first_perm_denied.is_none() {
                        first_perm_denied = Some(err);
                    }
                }
                Some(Err(err)) => return Err(err),
                None => {}
            }
        }
    }

    if let Some(perm_err) = first_perm_denied {
        return Err(perm_err);
    }

    Err(ResolveBinError::Missing(format!(
        "Binary `{bin}` not found on service PATH"
    )))
}

/// Runs a fast preflight check (`runtree doctor --services`) for a service command:
/// verifies the primary executable exists in the service's effective `PATH`, catches dangling
/// symlinks, probes `--version` on known runtimes/package managers, and verifies Docker/Podman
/// daemon reachability when the service runs a container CLI.
pub fn check_service_binary_preflight(
    service: &str,
    command: &str,
    cwd: &Path,
    env: &std::collections::BTreeMap<String, String>,
    caller_path: Option<&str>,
) -> ServicePreflightResult {
    check_service_binary_preflight_with_external(service, command, cwd, env, caller_path, None)
}

/// Same as `check_service_binary_preflight`, but if a `scope: shared` service is already satisfied
/// by an externally running process/port (`externally_satisfied = Some(...)`), avoids flagging a
/// missing or stopped Docker/container runtime as a failure.
pub fn check_service_binary_preflight_with_external(
    service: &str,
    command: &str,
    cwd: &Path,
    env: &std::collections::BTreeMap<String, String>,
    caller_path: Option<&str>,
    externally_satisfied: Option<&str>,
) -> ServicePreflightResult {
    let Some(bin) = extract_primary_executable(command) else {
        return ServicePreflightResult {
            service: service.to_string(),
            binary: command.to_string(),
            resolved_path: None,
            status: "broken".to_string(),
            ok: false,
            sandbox_restricted: false,
            version: None,
            error: Some("Unable to parse primary executable from service command".to_string()),
        };
    };

    let effective_path = env.get("PATH").map(String::as_str).or(caller_path);
    let resolved = match resolve_executable_in_path(&bin, cwd, effective_path) {
        Ok(p) => p,
        Err(ResolveBinError::PermissionDenied { path, message }) => {
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: Some(path.to_string_lossy().to_string()),
                status: "sandbox_restricted".to_string(),
                ok: false,
                sandbox_restricted: true,
                version: None,
                error: Some(message),
            };
        }
        Err(ResolveBinError::Broken(msg)) => {
            if let Some(ext) = externally_satisfied {
                return ServicePreflightResult {
                    service: service.to_string(),
                    binary: bin,
                    resolved_path: None,
                    status: "reused_external".to_string(),
                    ok: true,
                    sandbox_restricted: false,
                    version: Some(format!("reusing {ext} ({msg})")),
                    error: None,
                };
            }
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: None,
                status: "broken".to_string(),
                ok: false,
                sandbox_restricted: false,
                version: None,
                error: Some(msg),
            };
        }
        Err(ResolveBinError::Missing(msg)) => {
            if let Some(ext) = externally_satisfied {
                return ServicePreflightResult {
                    service: service.to_string(),
                    binary: bin,
                    resolved_path: None,
                    status: "reused_external".to_string(),
                    ok: true,
                    sandbox_restricted: false,
                    version: Some(format!("reusing {ext} (configured command not needed)")),
                    error: None,
                };
            }
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: None,
                status: "missing".to_string(),
                ok: false,
                sandbox_restricted: false,
                version: None,
                error: Some(msg),
            };
        }
    };

    let resolved_str = resolved.to_string_lossy().to_string();
    let base = basename_lower(&bin);
    let mut version: Option<String> = None;

    if VERSION_PROBED_RUNTIMES.contains(&base.as_str()) {
        use std::os::unix::process::CommandExt;
        let mut cmd = std::process::Command::new(&resolved);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .process_group(0);
        if cwd.is_dir() {
            cmd.current_dir(cwd);
        }
        if let Some(p) = effective_path {
            cmd.env("PATH", p);
        }
        for (k, v) in env {
            cmd.env(k, v);
        }

        match cmd.spawn() {
            Ok(mut child) => {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
                let mut timed_out = false;
                loop {
                    match child.try_wait() {
                        Ok(Some(_)) => break,
                        Ok(None) => {
                            if std::time::Instant::now() >= deadline {
                                let _ = nix::sys::signal::killpg(
                                    nix::unistd::Pid::from_raw(child.id() as i32),
                                    nix::sys::signal::Signal::SIGKILL,
                                );
                                let _ = child.kill();
                                let _ = child.wait();
                                timed_out = true;
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        Err(_) => break,
                    }
                }
                if timed_out {
                    return ServicePreflightResult {
                        service: service.to_string(),
                        binary: bin,
                        resolved_path: Some(resolved_str),
                        status: "broken".to_string(),
                        ok: false,
                        sandbox_restricted: false,
                        version: None,
                        error: Some(format!("`{base} --version` timed out after 2s")),
                    };
                }
                if let Ok(out) = child.wait_with_output() {
                    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    if !out.status.success() {
                        let snippet = if !stderr.is_empty() {
                            stderr.lines().take(3).collect::<Vec<_>>().join(" | ")
                        } else {
                            format!("exited with code {}", out.status.code().unwrap_or(1))
                        };
                        let is_sandbox = looks_like_sandbox_permission_error(&stderr)
                            || looks_like_sandbox_permission_error(&stdout);
                        let err_msg = if is_sandbox {
                            format!(
                                "Blocked by sandbox/OS permissions while probing `{base} --version`: {snippet} (run unsandboxed or verify filesystem/cache access)"
                            )
                        } else {
                            format!(
                                "Broken `{base}` runtime/shim: {snippet} (if running inside a sandbox, re-run unsandboxed or check filesystem/cache access)"
                            )
                        };
                        return ServicePreflightResult {
                            service: service.to_string(),
                            binary: bin,
                            resolved_path: Some(resolved_str),
                            status: if is_sandbox {
                                "sandbox_restricted".to_string()
                            } else {
                                "broken".to_string()
                            },
                            ok: false,
                            sandbox_restricted: is_sandbox,
                            version: None,
                            error: Some(err_msg),
                        };
                    }
                    let first_line = stdout
                        .lines()
                        .next()
                        .or_else(|| stderr.lines().next())
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    version = first_line;
                }
            }
            Err(e) => {
                let is_sandbox = e.kind() == std::io::ErrorKind::PermissionDenied
                    || looks_like_sandbox_permission_error(&e.to_string());
                let err_msg = if is_sandbox {
                    format!(
                        "Blocked by sandbox/OS permissions spawning `{base} --version`: {e} (re-run unsandboxed to verify)"
                    )
                } else {
                    format!("Failed spawning `{base} --version`: {e}")
                };
                return ServicePreflightResult {
                    service: service.to_string(),
                    binary: bin,
                    resolved_path: Some(resolved_str),
                    status: if is_sandbox {
                        "sandbox_restricted".to_string()
                    } else {
                        "broken".to_string()
                    },
                    ok: false,
                    sandbox_restricted: is_sandbox,
                    version: None,
                    error: Some(err_msg),
                };
            }
        }
    }

    // For Docker / Podman commands, verify the container daemon is actually reachable unless
    // the service is already satisfied externally (e.g. native Homebrew/systemd Postgres).
    if matches!(base.as_str(), "docker" | "podman") {
        if let Some(ext) = externally_satisfied {
            return ServicePreflightResult {
                service: service.to_string(),
                binary: bin,
                resolved_path: Some(resolved_str),
                status: "reused_external".to_string(),
                ok: true,
                sandbox_restricted: false,
                version: Some(match version {
                    Some(v) => format!("{v}; reusing {ext}"),
                    None => format!("reusing {ext}"),
                }),
                error: None,
            };
        }
        use std::os::unix::process::CommandExt;
        let mut info_cmd = std::process::Command::new(&resolved);
        let fmt_arg = if base == "docker" {
            "{{.ServerVersion}}"
        } else {
            "{{.Version.Version}}"
        };
        info_cmd
            .args(["info", "--format", fmt_arg])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .process_group(0);
        if let Some(p) = effective_path {
            info_cmd.env("PATH", p);
        }
        for (k, v) in env {
            info_cmd.env(k, v);
        }
        if let Ok(mut child) = info_cmd.spawn() {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            let mut timed_out = false;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) => {
                        if std::time::Instant::now() >= deadline {
                            let _ = nix::sys::signal::killpg(
                                nix::unistd::Pid::from_raw(child.id() as i32),
                                nix::sys::signal::Signal::SIGKILL,
                            );
                            let _ = child.kill();
                            let _ = child.wait();
                            timed_out = true;
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    Err(_) => break,
                }
            }
            if timed_out {
                return ServicePreflightResult {
                    service: service.to_string(),
                    binary: bin,
                    resolved_path: Some(resolved_str),
                    status: "daemon_stopped".to_string(),
                    ok: false,
                    sandbox_restricted: false,
                    version,
                    error: Some(format!(
                        "`{base} info` timed out after 2s — ensure Docker Desktop / OrbStack / Colima (or {base}) is running"
                    )),
                };
            }
            if let Ok(out) = child.wait_with_output() {
                if !out.status.success() {
                    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    let lower = stderr.to_ascii_lowercase();
                    let is_sandbox = looks_like_sandbox_permission_error(&stderr)
                        && !lower.contains("is the docker daemon running")
                        && !lower.contains("cannot connect to the docker daemon");
                    if is_sandbox {
                        return ServicePreflightResult {
                            service: service.to_string(),
                            binary: bin,
                            resolved_path: Some(resolved_str),
                            status: "sandbox_restricted".to_string(),
                            ok: false,
                            sandbox_restricted: true,
                            version,
                            error: Some(format!(
                                "Blocked by sandbox/OS permissions checking `{base}` daemon socket — re-run unsandboxed to verify"
                            )),
                        };
                    }
                    let hint = if base == "docker" {
                        "Docker CLI is installed, but the Docker daemon is not running — start Docker Desktop, OrbStack, or Colima (or run the service natively)"
                    } else {
                        "Podman CLI is installed, but the Podman machine/daemon is not running — run `podman machine start` (or run the service natively)"
                    };
                    return ServicePreflightResult {
                        service: service.to_string(),
                        binary: bin,
                        resolved_path: Some(resolved_str),
                        status: "daemon_stopped".to_string(),
                        ok: false,
                        sandbox_restricted: false,
                        version,
                        error: Some(hint.to_string()),
                    };
                }
                let server_ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !server_ver.is_empty() {
                    version = Some(match version {
                        Some(v) => format!("{v}, daemon {server_ver}"),
                        None => format!("daemon {server_ver}"),
                    });
                }
            }
        }
    }

    ServicePreflightResult {
        service: service.to_string(),
        binary: bin,
        resolved_path: Some(resolved_str),
        status: "ok".to_string(),
        ok: true,
        sandbox_restricted: false,
        version,
        error: None,
    }
}
