use std::path::PathBuf;

use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum};
use clap_complete::Shell;
use runtree_protocol::{ExitCode, RuntreeError, RuntreeResult};

use crate::init;
use crate::logs;
use crate::output::print_error;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

pub(crate) const ROOT_HELP_TEXT: &str = "\
Run development services across Git worktrees.
Choose services from the command line or interactive workspace.
Offline reference & JSON Schema: `runtree docs` (`--section list` | `--schema list`).

Usage: runtree [OPTIONS] [COMMAND]

Getting Started:
  runtree init                   Set up this project or manage your personal settings
  runtree prompt setup --json    Agent setup instructions and configuration paths
  runtree prompt setup --copy    Copy the setup prompt
  runtree inspect config --paths See which files runtree uses
  runtree init --dry-run --json  Preview the editable starter and planned files
  runtree prompt onboard         Get a prompt to help you run this project locally
  runtree prompt operate         Get project-specific operating instructions
  runtree prompt debug --id ID   Investigate a particular run
  runtree                        Open the interactive workspace across Git worktrees

Core Workflow:
  explain [SVC=ENV...]   Inspect a preset or explicit selection and its dependencies offline
  prepare [SVC=ENV...]   Run worktree file setup and `prepare:` tasks without starting services
  start [SVC=ENV...]     Start a preset or explicit selections (-i, -p, --save-preset) [alias: up]
  stop [SERVICES...]     Stop services, a run or all runs (--all)       [alias: down]
  restart [SERVICES...]  Restart services or a run (--compact)          [alias: rs]
  wait                   Block until in-flight watch tasks finish and services settle
  verify [--check ID]    Run smoke checks or retry one exact check (--compact)
  status                 Inspect runs (--compact, --active, --all-repos, --routes, --logs N) [aliases: ps, ls]
  logs [SERVICES...]     Observe, filter, summarize, and checkpoint logs (--summary, --after, --grep, -f)
  traffic [SERVICE]      Inspect or stream reverse-proxy HTTP traffic (--errors, --status, --request-id, -f)
  run [TASK]             Execute a one-shot task under `tasks:` (--set 'KEY=VAL')
  exec [-s SVC] -- CMD   Run an ad-hoc command in a service/worktree env (--capture-logs) [alias: x]
  ci [SVC=ENV...] -- CMD Ephemeral hermetic CI run (start, verify, optional exec, teardown, JUnit/MD)

Interactive & Inspection:
  (no command)           Open the interactive workspace
  attach [SERVICE]       View a service or connect directly to its terminal (--raw)
  shell [SERVICE]        Open a shell in the service directory        [alias: sh]
  open [LINK]            Open configured URL or native app link (interactive picker in TTY)
  url [TARGET]           Print live resolved URL for a service/link (or list all)
  env [SERVICE]          Inspect redacted variables or trace one with --explain KEY
  inspect [design|config|diff] Review design, expanded config, or selection diffs offline

Setup & Worktrees:
  init                   Set up the project or your personal settings
  wt                     Manage git worktrees: list, setup, new, rm, gc [alias: worktree]
  doctor                 Check configuration, prerequisites and binaries (--services, --compact)

System & Agents:
  daemon                 Manage background daemon: status, stop, runs, routes, default-route, tls
  prompt [KIND]          Generate or copy AI prompts (setup | onboard | operate | debug)
  docs                   Offline reference (--section NAME) & schema (--schema DEF --fields-only)
  completion <SHELL>     Generate shell completions (bash, zsh, fish)

Global Options:
  -w, --worktree <WT>    Target worktree slug, branch, path, or \"current\"
  -p, --preset <NAME>    Choose a complete preset
      --id <ID>          Target an existing run from status
      --select <SVC=ENV> Supply explicit choices (repeatable, including for doctor --services)
      --json             Emit machine-readable JSON output
      --text             Emit concise human-readable text output even when piped
  -q, --quiet            Suppress non-essential human output
      --config <PATH>    Use only this YAML file (.yaml or .yml)
      --state-dir <DIR>  Override state/socket directory (equivalent to RUNTREE_HOME)
  -h, --help             Print help (use `runtree <cmd> --help` for subcommand flags)
  -V, --version          Print version

Examples:
  runtree                               Open the workspace or start setup
  runtree start                         Start a default preset if configured
  runtree start -i                      Choose services and environments
  runtree start -i web=local            Complete a partial selection interactively
  runtree start -p ui                   Start a complete preset
  runtree start api=local db=testing    Start a custom combination
  runtree start -i -p ui -w feat-auth   Customize a copy of `ui` in worktree `feat-auth`
  runtree restart api                   Restart `api` in current worktree
  runtree logs api -f                   Follow live logs for `api`
  runtree stop --id 6d2fb7a84c15        Stop one run listed in status
  runtree open                          Pick and open a service URL or native app link
  runtree ci -p local -- ./test.sh      Run services ephemerally, execute tests, and tear down
";

#[derive(Parser, Debug)]
#[command(
    name = "runtree",
    version = VERSION,
    override_help = ROOT_HELP_TEXT,
    about = "Run development services across Git worktrees"
)]
pub(crate) struct Cli {
    /// Target worktree slug, branch, path, or "current" (default: current worktree)
    #[arg(short = 'w', long = "worktree", global = true)]
    pub(crate) worktree: Option<String>,

    #[command(flatten)]
    pub(crate) selectors: Selectors,

    /// Emit machine-readable JSON output
    #[arg(long, global = true, conflicts_with = "text")]
    pub(crate) json: bool,

    /// Emit concise human-readable text output even when stdout is not a TTY
    #[arg(long, global = true, conflicts_with = "json")]
    pub(crate) text: bool,

    /// Suppress non-essential human output
    #[arg(short = 'q', long, global = true)]
    pub(crate) quiet: bool,

    /// Use only this YAML file (.yaml or .yml), excluding saved personal presets
    #[arg(long, global = true)]
    pub(crate) config: Option<PathBuf>,

    /// Override state/socket directory (equivalent to RUNTREE_HOME; useful under sandboxes or CI)
    #[arg(long = "state-dir", global = true, value_name = "DIR")]
    pub(crate) state_dir: Option<PathBuf>,

    #[command(subcommand)]
    pub(crate) command: Option<Commands>,
}

#[derive(Args, Debug)]
pub(crate) struct Selectors {
    /// One named collection of service environments
    #[arg(short = 'p', long)]
    pub(crate) preset: Vec<String>,
    /// Exact running combination from `runtree status`
    #[arg(long)]
    pub(crate) id: Vec<String>,
    /// Explicit service=environment selection (repeatable; exclusive with -p and --id)
    #[arg(long, value_delimiter = ',')]
    pub(crate) select: Vec<String>,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiagnosticsOnArg {
    Failure,
    Always,
}

impl From<DiagnosticsOnArg> for crate::ci::DiagnosticsOn {
    fn from(arg: DiagnosticsOnArg) -> Self {
        match arg {
            DiagnosticsOnArg::Failure => Self::Failure,
            DiagnosticsOnArg::Always => Self::Always,
        }
    }
}

#[derive(Args, Debug, Clone, Default)]
pub(crate) struct CommonCiArgs {
    /// Global timeout covering startup, verify checks, and command execution (e.g. `5m`, `90s`, `1h`, `500ms`)
    #[arg(long, value_name = "DURATION")]
    pub(crate) timeout: Option<String>,
    /// Bounded teardown budget for graceful stop before force cleanup (e.g. `6s`, `15s`)
    #[arg(long = "shutdown-timeout", value_name = "DURATION")]
    pub(crate) shutdown_timeout: Option<String>,
    /// Run `-- <CMD...>` in this service's resolved directory and environment instead of worktree-wide env
    #[arg(short = 's', long = "service", value_name = "SERVICE")]
    pub(crate) service: Option<String>,
    /// Write a redacted JUnit XML report to this path
    #[arg(long, value_name = "PATH")]
    pub(crate) junit: Option<PathBuf>,
    /// Write a redacted Markdown summary to this path
    #[arg(long = "summary-markdown", value_name = "PATH")]
    pub(crate) summary_markdown: Option<PathBuf>,
    /// Collect pre-teardown redacted logs, proxy traffic errors, and summary into this directory
    #[arg(long = "diagnostics-dir", value_name = "PATH")]
    pub(crate) diagnostics_dir: Option<PathBuf>,
    /// When to write `--diagnostics-dir` artifacts: failure (default) or always
    #[arg(long = "diagnostics-on", value_enum, value_name = "WHEN")]
    pub(crate) diagnostics_on: Option<DiagnosticsOnArg>,
}

impl CommonCiArgs {
    pub(crate) fn any_set(&self) -> bool {
        self.timeout.is_some()
            || self.shutdown_timeout.is_some()
            || self.service.is_some()
            || self.junit.is_some()
            || self.summary_markdown.is_some()
            || self.diagnostics_dir.is_some()
            || self.diagnostics_on.is_some()
    }
}

pub(crate) const MAX_TIMEOUT_MS: u64 = 7 * 24 * 60 * 60 * 1_000;

/// Parses a positive duration string supporting `ms`, `s`, `m`, and `h` suffixes (up to 7 days).
pub(crate) fn parse_timeout_ms(raw: &str, flag_name: &str) -> RuntreeResult<u64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("`{flag_name}` cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Pass a positive duration such as `{flag_name} 5m`, `{flag_name} 30s`, `{flag_name} 1h`, or `{flag_name} 500ms`."
        )));
    }
    let (num_str, multiplier): (&str, u64) = if let Some(s) = trimmed.strip_suffix("ms") {
        (s, 1)
    } else if let Some(s) = trimmed.strip_suffix('s') {
        (s, 1_000)
    } else if let Some(s) = trimmed.strip_suffix('m') {
        (s, 60 * 1_000)
    } else if let Some(s) = trimmed.strip_suffix('h') {
        (s, 60 * 60 * 1_000)
    } else {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("Invalid `{flag_name}` duration \"{raw}\": expected suffix `ms`, `s`, `m`, or `h`"),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Pass a positive duration such as `{flag_name} 5m`, `{flag_name} 30s`, `{flag_name} 1h`, or `{flag_name} 500ms`."
        )));
    };
    let n = num_str.trim().parse::<u64>().map_err(|_| {
        RuntreeError::new(
            "INVALID_ARGS",
            format!("Invalid `{flag_name}` duration \"{raw}\""),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Pass a positive duration such as `{flag_name} 5m`, `{flag_name} 30s`, `{flag_name} 1h`, or `{flag_name} 500ms`."
        ))
    })?;
    if n == 0 {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("`{flag_name}` must be greater than 0 (got \"{raw}\")"),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Pass a positive duration such as `{flag_name} 5m` or `{flag_name} 30s`."
        )));
    }
    let ms = n.checked_mul(multiplier).ok_or_else(|| {
        RuntreeError::new(
            "INVALID_ARGS",
            format!("`{flag_name}` duration \"{raw}\" exceeds maximum supported duration of 7d"),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Pass a duration of at most 7 days (e.g. `{flag_name} 30m` or `{flag_name} 24h`)."
        ))
    })?;
    if ms > MAX_TIMEOUT_MS {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            format!("`{flag_name}` duration \"{raw}\" exceeds maximum supported duration of 7d"),
            ExitCode::InvalidArgs,
        )
        .with_hint(format!(
            "Pass a duration of at most 7 days (e.g. `{flag_name} 30m` or `{flag_name} 24h`)."
        )));
    }
    Ok(ms)
}

impl Cli {
    // Clap's global arguments replace earlier occurrences across a subcommand
    // boundary. Collect selectors at each level so no choice is silently lost.
    pub(crate) fn with_selectors() -> clap::Command {
        fn add(cmd: clap::Command) -> clap::Command {
            Selectors::augment_args(cmd).mut_subcommands(add)
        }
        Self::command().mut_subcommands(add)
    }

    pub(crate) fn from_matches_with_selectors(
        matches: &clap::ArgMatches,
    ) -> Result<Self, clap::Error> {
        let mut cli = Self::from_arg_matches(matches)?;
        let mut current = matches;
        while let Some((_, sub)) = current.subcommand() {
            let args = Selectors::from_arg_matches(sub)?;
            cli.selectors.preset.extend(args.preset);
            cli.selectors.id.extend(args.id);
            cli.selectors.select.extend(args.select);
            current = sub;
        }
        Ok(cli)
    }

    #[cfg(test)]
    pub(crate) fn try_parse_from_iter<I, T>(itr: I) -> Result<Self, clap::Error>
    where
        I: IntoIterator<Item = T>,
        T: Into<std::ffi::OsString> + Clone,
    {
        let matches = Self::with_selectors().try_get_matches_from(itr)?;
        Self::from_matches_with_selectors(&matches)
    }

    pub(crate) fn parse_command() -> Self {
        let matches = match Self::with_selectors().try_get_matches() {
            Ok(m) => m,
            Err(err) => {
                if err.kind() == clap::error::ErrorKind::UnknownArgument {
                    let raw_args: Vec<String> =
                        std::env::args().skip(1).take_while(|a| a != "--").collect();
                    let passed_schema = raw_args
                        .iter()
                        .any(|a| a == "--schema" || a.starts_with("--schema="));
                    let has_docs = raw_args.iter().any(|a| a == "docs");
                    if passed_schema && !has_docs {
                        let json_mode = raw_args.iter().any(|a| a == "--json")
                            && !raw_args.iter().any(|a| a == "--text");
                        let rerr = RuntreeError::new(
                            "INVALID_ARGS",
                            "`--schema` is a flag on `runtree docs`, not a top-level flag.",
                            ExitCode::InvalidArgs,
                        )
                        .with_hint(
                            "Run `runtree docs --schema` for the full JSON Schema, or `runtree docs --schema list` to browse definitions.",
                        );
                        let code = print_error(&rerr, json_mode);
                        std::process::exit(code & 0xff);
                    }
                }
                err.exit();
            }
        };
        Self::from_matches_with_selectors(&matches).unwrap_or_else(|e| e.exit())
    }
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
pub(crate) enum Commands {
    /// Show which services need each other, the settings they share and their startup order
    Explain {
        /// Explicit service=environment pairs, including all providers (exclusive with -p)
        #[arg(value_name = "SERVICE=ENV")]
        services: Vec<String>,
        /// Emit concise single-line JSON omitting empty fields and per-field reference paths
        #[arg(long)]
        compact: bool,
        /// Include exhaustive per-field YAML requirement paths in text output
        #[arg(long)]
        verbose: bool,
        /// Disable local reverse-proxy HTTPS termination (equivalent to RUNTREE_TLS=off)
        #[arg(long = "no-tls")]
        no_tls: bool,
    },
    /// Inspect whole-configuration design (`design`, default), expanded YAML/JSON (`config`), or side-by-side input diffs (`diff`)
    Inspect {
        #[command(subcommand)]
        action: Option<InspectAction>,
        /// Emit concise single-line JSON output (for default `design` review)
        #[arg(long)]
        compact: bool,
    },
    /// Run worktree file setup and `prepare:` tasks without starting services or the daemon
    Prepare {
        /// Explicit service=environment pairs (exclusive with -p and --all)
        #[arg(value_name = "SERVICE=ENV")]
        services: Vec<String>,
        /// Prepare every service environment declared in the active config
        #[arg(long, conflicts_with = "services")]
        all: bool,
        /// Preview planned file setup and preparation tasks without running them
        #[arg(long)]
        dry_run: bool,
        /// Seed missing `.env` files from sibling `.env.example` / `.env.sample` templates
        #[arg(long)]
        from_example: bool,
        /// Approve environments, shared settings and preparation tasks that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Emit concise single-line JSON
        #[arg(long)]
        compact: bool,
    },
    /// Start the default preset, a named preset, or a complete explicit selection
    #[command(alias = "up")]
    Start {
        /// Explicit service=environment pairs, including all providers (exclusive with -p)
        #[arg(value_name = "SERVICE=ENV")]
        services: Vec<String>,
        /// Pick a preset or choose environments with ↑/↓ and Enter, e.g. start -i web=local
        #[arg(short = 'i', long)]
        interactive: bool,
        /// Save this selection as a personal preset outside the checkout
        #[arg(long, conflicts_with = "dry_run", value_name = "NAME")]
        save_preset: Option<String>,
        /// Preview resolution without starting services or running tasks. May evaluate envCommand. No --yes required.
        #[arg(long)]
        dry_run: bool,
        /// With `--dry-run`, inspect pre-override configured service inputs instead of effective launch values
        #[arg(long, requires = "dry_run")]
        configured: bool,
        /// With `--dry-run`, tolerate missing `required: true` envFiles and unset `${VAR:?}` guards to inspect remote env structure
        #[arg(long)]
        allow_missing_env: bool,
        /// Summarize services, endpoints, checks and warnings; omit commands, env values and setup details
        #[arg(long)]
        compact: bool,
        /// Ignore reuseExternal rules; compatible managed services are always reused
        #[arg(long = "no-external-reuse")]
        no_reuse: bool,
        /// Approve environments, shared settings and tasks that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Skip readiness, verification and the final process check
        #[arg(long)]
        no_wait: bool,
        /// Skip prepare, beforeStart, afterReady and new task subscriptions
        #[arg(long)]
        no_tasks: bool,
        /// Skip automatic file setup in this worktree (copy, clone, symlink)
        #[arg(long)]
        no_setup: bool,
        /// Skip post-start `verify:` smoke checks
        #[arg(long)]
        no_verify: bool,
        /// Disable local reverse-proxy HTTPS termination (equivalent to RUNTREE_TLS=off)
        #[arg(long = "no-tls")]
        no_tls: bool,
        /// Set outbound HTTP proxy environment variables
        #[arg(long)]
        proxy: bool,
        /// Stream `[service]` logs in the foreground and stop on SIGINT/SIGTERM
        #[arg(short = 'f', long)]
        foreground: bool,
        /// Forward additional environment variable(s) from the invoking shell into services (repeatable)
        #[arg(long = "env-passthrough", value_name = "VAR")]
        env_passthrough: Vec<String>,
        /// Bypass daemon RAM cache and re-evaluate `envCommand:` dynamic secret/config fetchers
        #[arg(long)]
        refresh_env: bool,
        /// Run in a short-lived hermetic state directory and tear everything down on exit
        #[arg(long)]
        ephemeral: bool,
        /// With `--ephemeral`, execute a command after `--` once services are ready and verified
        #[arg(long)]
        exec: bool,
        /// With `--ephemeral`, disable interactive confirmation prompts
        #[arg(long = "non-interactive")]
        non_interactive: bool,
        #[command(flatten)]
        ci: CommonCiArgs,
        /// Optional command and arguments to run after `--` in `--ephemeral` mode
        #[arg(last = true, value_name = "CMD")]
        exec_cmd: Vec<String>,
    },

    /// Run services ephemerally in a hermetic non-interactive CI lifecycle (start, verify, optional exec, teardown, JUnit/MD)
    Ci {
        /// Explicit service=environment pairs, including all providers (exclusive with -p)
        #[arg(value_name = "SERVICE=ENV")]
        selections: Vec<String>,
        /// Emit concise single-line JSON
        #[arg(long)]
        compact: bool,
        /// Skip post-start `verify:` smoke checks
        #[arg(long)]
        no_verify: bool,
        /// Skip automatic file setup in this worktree (copy, clone, symlink)
        #[arg(long)]
        no_setup: bool,
        /// Disable local reverse-proxy HTTPS termination (equivalent to RUNTREE_TLS=off)
        #[arg(long = "no-tls")]
        no_tls: bool,
        /// Approve environments, shared settings and tasks that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Set outbound HTTP proxy environment variables
        #[arg(long)]
        proxy: bool,
        /// Forward additional environment variable(s) from the invoking shell into services (repeatable)
        #[arg(long = "env-passthrough", value_name = "VAR")]
        env_passthrough: Vec<String>,
        /// Hidden compatibility alias (`runtree ci` is always non-interactive)
        #[arg(long = "non-interactive", hide = true)]
        non_interactive: bool,
        #[command(flatten)]
        ci: CommonCiArgs,
        /// Optional command and arguments to execute after `--` once services are ready and verified
        #[arg(last = true, value_name = "CMD")]
        command: Vec<String>,
    },

    /// Stop a running worktree deployment, specific service(s), or all deployments (--all)
    #[command(alias = "down")]
    Stop {
        /// Optional specific service ID(s) to stop (omit to stop the full deployment)
        services: Vec<String>,
        /// Stop all active deployments across every worktree
        #[arg(long)]
        all: bool,
        /// Send SIGKILL immediately instead of graceful stopSignal
        #[arg(long)]
        force: bool,
        /// Emit concise minified JSON omitting empty fields
        #[arg(long)]
        compact: bool,
    },

    /// Re-evaluate preparation, then restart a run or named managed services (named restarts skip launch hooks and verification)
    #[command(alias = "rs")]
    Restart {
        /// Optional specific service ID(s) to hot-restart (omit to restart full deployment including tasks/verify)
        services: Vec<String>,
        /// Summarize successful JSON results without task logs
        #[arg(long)]
        compact: bool,
        /// Do not wait for `ready` probes
        #[arg(long)]
        no_wait: bool,
        /// Approve environments, shared settings and tasks that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Disable local reverse-proxy HTTPS termination (equivalent to RUNTREE_TLS=off)
        #[arg(long = "no-tls")]
        no_tls: bool,
        /// Bypass daemon RAM cache and re-evaluate `envCommand:` dynamic secret/config fetchers
        #[arg(long)]
        refresh_env: bool,
    },

    /// Block until in-flight watch tasks finish and managed services are settled
    Wait {
        /// Maximum duration to wait before failing with exit code 6 (`WAIT_TIMEOUT`)
        #[arg(long, default_value = "30s", value_name = "DUR")]
        timeout: String,
        /// Emit concise single-line JSON
        #[arg(long)]
        compact: bool,
    },

    /// Show observed service state, ports and routes across worktrees and runs
    #[command(aliases = ["ps", "ls"])]
    Status {
        /// Also print the active reverse-proxy routing table
        #[arg(long)]
        routes: bool,
        /// Emit concise agent-friendly JSON omitting pane metadata (`services: { <id>: { state, environment, ownership, scope, port, url, startupReadiness } }`, where `startupReadiness` corresponds to `readiness` in `start --json`, plus `lastVerify` when active)
        #[arg(long)]
        compact: bool,
        /// Show active runs, including runs made up entirely of configured providers
        #[arg(long)]
        active: bool,
        /// List active runs across every repository registered with the running daemon
        #[arg(long)]
        all_repos: bool,
        /// Include up to N recent redacted lines per managed runner (8 KiB maximum)
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..), conflicts_with = "all_repos")]
        logs: Option<u32>,
    },

    /// Run configured post-start `verify:` smoke checks against the active deployment
    Verify {
        /// Run only this exact project check ID or service.check ID
        #[arg(long)]
        check: Option<String>,
        /// Approve environments and shared settings that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Emit concise minified JSON omitting verbose timing on passing checks
        #[arg(long)]
        compact: bool,
    },

    /// Observe, filter, summarize, and checkpoint redacted service logs
    #[command(
        subcommand_precedence_over_arg = true,
        after_help = "\
Quick Workflows:
  runtree logs --summary --text                          Service states, log rates, and proxy error summary
  runtree traffic --errors --text                        Inspect failing proxy requests and X-Request-Id / traceId
  runtree logs --request-id ID --text                    Correlate service logs around a proxy request ID
  runtree exec --capture-logs all --settle 250ms -- CMD  Run a repro command and capture bounded logs"
    )]
    Logs {
        #[command(subcommand)]
        action: Option<logs::LogsAction>,
        /// Service ID(s) (defaults to all managed services in non-TTY; omit in a TTY to choose; explicitly naming a `url:` service runs its on-demand `logs:` hook)
        services: Vec<String>,
        /// Compact factual overview of all services and reverse-proxy traffic
        #[arg(long, conflicts_with = "follow")]
        summary: bool,
        /// Include all managed services in the run
        #[arg(long, conflicts_with = "services")]
        all: bool,
        /// Return events strictly after this sequence cursor
        #[arg(long, value_name = "CURSOR")]
        after: Option<u64>,
        /// Return events strictly before this sequence cursor
        #[arg(long, value_name = "CURSOR", conflicts_with = "follow")]
        before: Option<u64>,
        /// Start at a checkpoint mark name or numeric sequence cursor
        #[arg(long, value_name = "NAME")]
        since_mark: Option<String>,
        /// End at a checkpoint mark name or numeric sequence cursor
        #[arg(long, value_name = "NAME", conflicts_with = "follow")]
        until_mark: Option<String>,
        /// Bounded window between two marks or sequence cursors (`A..B`)
        #[arg(long, value_name = "A..B", conflicts_with = "follow")]
        between: Option<String>,
        /// Center output around a sequence number
        #[arg(long, value_name = "SEQ", conflicts_with = "follow")]
        around_seq: Option<u64>,
        /// Center output around an RFC3339 timestamp or Unix epoch ms
        #[arg(long, value_name = "TS", conflicts_with = "follow")]
        around_time: Option<String>,
        /// Half-window duration for --around-seq, --around-time, or --request-id (e.g. `2s`, `500ms`)
        #[arg(long, value_name = "DUR", conflicts_with = "follow")]
        window: Option<String>,
        /// Show only output from the latest process generation per service
        #[arg(long, conflicts_with = "follow")]
        since_restart: bool,
        /// Show output from the last duration (e.g. `30s`, `2m`)
        #[arg(long, value_name = "DUR")]
        since: Option<String>,
        /// Correlate logs matching a proxy X-Request-Id, W3C traceId, or traceparent (plus factual time window)
        #[arg(long, value_name = "ID")]
        request_id: Option<String>,
        /// Maximum lines to return (default 80; pass `-n 0` with `-f` for live-only with no backfill)
        #[arg(short = 'n', long, alias = "tail")]
        lines: Option<usize>,
        /// Maximum output byte budget (default 16 KiB in non-TTY)
        #[arg(long, value_name = "BYTES")]
        max_bytes: Option<usize>,
        /// Disable per-line 2 KiB length cap
        #[arg(long)]
        no_truncate_lines: bool,
        /// Keep lines matching regex or `/pattern/i` (repeatable, OR semantics)
        #[arg(long, value_name = "PATTERN")]
        grep: Vec<String>,
        /// Exclude lines matching regex or `/pattern/i` before `-n` tail cap (repeatable)
        #[arg(long, value_name = "PATTERN")]
        exclude: Vec<String>,
        /// Lines of context before each --grep match
        #[arg(
            short = 'B',
            long = "before-context",
            value_name = "N",
            conflicts_with = "follow"
        )]
        before_context: Option<u32>,
        /// Lines of context after each --grep match
        #[arg(
            short = 'A',
            long = "after-context",
            value_name = "N",
            conflicts_with = "follow"
        )]
        after_context: Option<u32>,
        /// Lines of context before and after each --grep match
        #[arg(
            short = 'C',
            long = "context",
            value_name = "N",
            conflicts_with = "follow"
        )]
        context: Option<u32>,
        /// Return per-service match counts and sequence bounds instead of lines
        #[arg(long, conflicts_with = "follow")]
        count: bool,
        /// Collapse consecutive identical lines (default on, except under --plain)
        #[arg(long, overrides_with = "no_collapse")]
        collapse: bool,
        /// Disable collapsing consecutive identical lines
        #[arg(long, overrides_with = "collapse")]
        no_collapse: bool,
        /// Interleave reverse-proxy HTTP records in sequence order
        #[arg(long)]
        include_proxy: bool,
        /// Interleave lifecycle and checkpoint mark events in sequence order
        #[arg(long)]
        include_lifecycle: bool,
        /// Wait until a matching log line appears (bounded by --timeout)
        #[arg(long, value_name = "PATTERN", conflicts_with = "follow")]
        wait_for: Option<String>,
        /// Wait until log output is quiet for duration (bounded by --timeout)
        #[arg(long, value_name = "DUR", conflicts_with = "follow")]
        wait_quiet: Option<String>,
        /// Maximum wait duration for --wait-for or --wait-quiet (default `10s`)
        #[arg(long, value_name = "DUR", conflicts_with = "follow")]
        timeout: Option<String>,
        /// Stream live output (NDJSON in --json, compact lines in --text, raw lines in --plain)
        #[arg(short = 'f', long)]
        follow: bool,
        /// Raw ANSI-stripped, redacted logical lines with no headers or prefixes
        #[arg(long, conflicts_with_all = ["count", "summary"])]
        plain: bool,
        /// Specific split pane name (defaults to runner pane)
        #[arg(long)]
        pane: Option<String>,
        /// Approve on-demand remote log hooks in environments that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Emit concise minified single-line JSON
        #[arg(long, global = true)]
        compact: bool,
    },

    /// Inspect or stream reverse-proxy HTTP traffic, errors, and request IDs
    Traffic {
        /// Optional service ID filter
        service: Option<String>,
        /// Filter by HTTP status spec (e.g. `5xx`, `4xx,5xx`, `404`, `500-504`, `>=400`)
        #[arg(long, value_name = "SPEC")]
        status: Option<String>,
        /// Show only error responses (`>=400` or upstream errors)
        #[arg(long)]
        errors: bool,
        /// Filter by exact X-Request-Id
        #[arg(long, value_name = "ID")]
        request_id: Option<String>,
        /// Filter by exact W3C traceId
        #[arg(long, value_name = "ID")]
        trace_id: Option<String>,
        /// Return traffic strictly after this sequence cursor
        #[arg(long, value_name = "CURSOR")]
        after: Option<u64>,
        /// Start at a checkpoint mark name or numeric sequence cursor
        #[arg(long, value_name = "NAME")]
        since_mark: Option<String>,
        /// Show traffic from the last duration (e.g. `30s`, `2m`)
        #[arg(long, value_name = "DUR")]
        since: Option<String>,
        /// Include background ready/health probe requests (excluded by default)
        #[arg(long)]
        include_probes: bool,
        /// Maximum records to return
        #[arg(short = 'n', long, default_value_t = 100)]
        limit: u32,
        /// Stream live proxy traffic (NDJSON in --json, compact lines in --text)
        #[arg(short = 'f', long)]
        follow: bool,
        /// Emit concise minified single-line JSON
        #[arg(long)]
        compact: bool,
    },

    /// Execute a one-shot lifecycle task defined under `tasks:`
    Run {
        /// Task ID defined under `tasks:` (omit in a TTY to choose interactively)
        task: Option<String>,
        /// Preview resolved command & env without running (exit 0)
        #[arg(long)]
        dry_run: bool,
        /// Approve tasks, environments and shared settings that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Override or add environment variable(s) for this task run (`KEY=VAL`, repeatable)
        #[arg(long = "set", value_name = "KEY=VAL")]
        set_env: Vec<String>,
        /// Bypass daemon RAM cache and re-evaluate `envCommand:` dynamic secret/config fetchers
        #[arg(long)]
        refresh_env: bool,
    },

    /// Run an ad-hoc command inside a service's or worktree's resolved CWD, live ports, and env
    #[command(alias = "x")]
    Exec {
        /// Target service ID (inherits service CWD & env; omit for worktree root and shared run env)
        #[arg(short = 's', long = "service")]
        service: Option<String>,
        /// With --service, use configured values before live route port/host injection
        #[arg(long)]
        configured: bool,
        /// Override working directory (relative to worktree root, or absolute path)
        #[arg(long, value_name = "DIR")]
        cwd: Option<String>,
        /// Interpreter and all arguments, e.g. --shell "sh -c"; script is appended as one argument
        #[arg(long, value_name = "INTERPRETER")]
        shell: Option<String>,
        /// Override or add environment variable(s) for this execution (`KEY=VAL`, repeatable)
        #[arg(long = "set", value_name = "KEY=VAL")]
        set_env: Vec<String>,
        /// Bypass daemon RAM cache and re-evaluate `envCommand:` dynamic secret/config fetchers
        #[arg(long)]
        refresh_env: bool,
        /// Optional execution timeout (e.g. `30s`, `2m`; defaults to unlimited in passthrough mode, `5m` in --json mode)
        #[arg(long, value_name = "DURATION")]
        timeout: Option<String>,
        /// Capture redacted daemon log & proxy delta bracketed around this command (`all` or comma-separated services)
        #[arg(
            long = "capture-logs",
            value_name = "SVCS|all",
            num_args = 0..=1,
            default_missing_value = "all"
        )]
        capture_logs: Option<String>,
        /// Wait for captured service logs to stay quiet for duration after command exits (e.g. `250ms`)
        #[arg(long, value_name = "DUR", requires = "capture_logs")]
        settle: Option<String>,
        /// Maximum wait duration for --settle (default `2s`)
        #[arg(long, value_name = "DUR", requires = "settle")]
        max_settle: Option<String>,
        /// Omit stdout from piped exec output (show only stderr)
        #[arg(long)]
        only_stderr: bool,
        /// Preview resolved directory, command and redacted env without running the command
        #[arg(long)]
        dry_run: bool,
        /// Approve execution when an environment or shared setting has `confirm: true`
        #[arg(short = 'y', long)]
        yes: bool,
        /// Command and arguments to execute (place after `--` when passing flags to the command)
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        command: Vec<String>,
    },

    /// Focus a service in the TUI or attach directly via raw PTY passthrough (--raw)
    Attach {
        /// Service ID (omit in a TTY to choose interactively)
        service: Option<String>,
        /// Specific split pane name (defaults to runner)
        #[arg(long)]
        pane: Option<String>,
        /// Direct full-terminal raw PTY passthrough (Ctrl+\ detaches)
        #[arg(long)]
        raw: bool,
    },

    /// Open a direct interactive $SHELL in a service's directory with resolved env vars pre-loaded
    #[command(alias = "sh")]
    Shell {
        /// Service ID (omit in a TTY to choose interactively)
        service: Option<String>,
        /// Use configured values before live route port/host injection
        #[arg(long)]
        configured: bool,
        /// Approve opening a shell in environments that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Open a configured browser URL or native app link
    Open {
        /// Link ID (omit in a TTY to pick interactively, or pass --list)
        target: Option<String>,
        /// List available links without opening
        #[arg(long)]
        list: bool,
    },

    /// Print a live resolved URL for a service or link (or list all live URLs)
    #[command(alias = "urls")]
    Url {
        /// Optional service or link ID (prints bare URL to stdout unless `--json` is passed)
        target: Option<String>,
    },

    /// Inspect resolved environment variables (secrets redacted by default)
    Env {
        /// Specific service ID (defaults to first service)
        service: Option<String>,
        /// Explain one redacted variable from current configuration with available live bindings
        #[arg(long, value_name = "VARIABLE", conflicts_with = "reveal")]
        explain: Option<String>,
        /// Show configured values before live route port/host injection
        #[arg(long)]
        configured: bool,
        /// Output format: dotenv | json | shell
        #[arg(long, default_value = "dotenv")]
        format: String,
        /// Reveal secret values unredacted
        #[arg(long)]
        reveal: bool,
        /// Approve revealing secrets or inspecting protected environments that require confirmation
        #[arg(short = 'y', long)]
        yes: bool,
        /// Bypass daemon RAM cache and re-evaluate `envCommand:` dynamic secret/config fetchers
        #[arg(long)]
        refresh_env: bool,
    },

    /// Set up a project, manage personal settings or update agent guides
    Init(init::InitArgs),

    /// List, set up, create, remove or clean up Git worktrees
    #[command(alias = "worktree")]
    Wt {
        #[command(subcommand)]
        action: WtCommands,
    },

    /// Check for setup issues. Use -p PRESET or repeat --select SERVICE=ENV to check specific services.
    Doctor {
        /// Inspect current executables and run configured prerequisite checks. Preparation is skipped.
        #[arg(long)]
        services: bool,
        /// Summarize failures, warnings and recovery hints for the selected composition
        #[arg(long)]
        compact: bool,
    },

    /// Manage the persistent background PTY & reverse-proxy daemon (status, stop, routes, tls)
    Daemon {
        #[command(subcommand)]
        action: DaemonCommands,
    },

    /// Generate ready-to-paste AI coding agent prompts (setup, onboard, operate, or debug)
    Prompt {
        /// Prompt kind: setup | onboard | operate | debug (default: setup)
        #[arg(default_value = "setup")]
        kind: String,
        /// Optional service ID focus for `debug`
        #[arg(short = 's', long = "service")]
        service: Option<String>,
        /// Copy generated prompt directly to clipboard
        #[arg(short = 'c', long)]
        copy: bool,
        /// Emit compact prompt context (smaller status and log window for `debug`) and minified JSON
        #[arg(long)]
        compact: bool,
    },

    /// Print the compact self-contained runtree reference (or JSON Schema with --schema)
    Docs {
        /// Read one section (try `authoring` or `walkthrough`) or `list`
        #[arg(long, value_name = "SECTION")]
        section: Option<String>,
        /// Emit the full JSON Schema (or a single `$defs` entry when DEF is given)
        #[arg(long)]
        schema: bool,
        /// Emit minified single-line JSON (reduces tokens for coding agents)
        #[arg(long)]
        compact: bool,
        /// Emit a shallow summary of the definition's own properties (omits recursive `$defs`)
        #[arg(long)]
        props: bool,
        /// List types, template support, resolution phases, required flags and defaults (table, or --json / --compact)
        #[arg(long)]
        fields_only: bool,
        /// Extract a single field from the definition (with only that field's referenced `$defs`)
        #[arg(long, value_name = "FIELD")]
        field: Option<String>,
        /// Definition name (e.g. `EnvironmentConfig`), `personal` for personal YAML, `machine` for machine-wide YAML, or `list`
        #[arg(value_name = "DEF")]
        def: Option<String>,
    },

    /// Generate shell completion scripts (bash, zsh, fish)
    Completion { shell: Shell },

    /// Hidden compatibility alias for `runtree docs --schema`
    #[command(hide = true)]
    Schema,

    /// Internal hidden entry point for the detached background daemon
    #[command(name = "__daemon", hide = true)]
    InternalDaemon,
}

#[derive(Subcommand, Debug)]
pub(crate) enum WtCommands {
    /// List all git worktrees with agent-origin classification
    List {
        /// Compute apparent and actual CoW-allocated disk usage per worktree (slower on large repos)
        #[arg(long)]
        disk: bool,
    },
    /// Prepare missing files. Include service=environment pairs or a preset to run preparation tasks without starting services.
    Setup {
        /// Prepare selected service=environment pairs without starting services
        #[arg(value_name = "SERVICE=ENVIRONMENT")]
        services: Vec<String>,
        /// Approve environments, shared settings and preparation tasks that require confirmation
        #[arg(long)]
        yes: bool,
        /// Replace existing filesystem destinations
        #[arg(short = 'f', long)]
        force: bool,
        /// Initialize missing `.env` files from sibling `.env.example` / `.env.sample` / `.env.template` (never overwrites existing files)
        #[arg(long)]
        from_example: bool,
        /// Run only a single phase: copy | clone | symlink
        #[arg(long, value_name = "STEP")]
        only: Option<String>,
        /// Preview file operations, Git visibility and selected preparation without running them
        #[arg(long)]
        dry_run: bool,
        /// Emit concise single-line JSON output
        #[arg(long)]
        compact: bool,
    },
    /// Create a new git worktree and run copy, CoW clone, symlink
    New {
        branch: String,
        /// Optional base git ref
        #[arg(long)]
        from: Option<String>,
        /// Optional parent directory override
        #[arg(long)]
        base_dir: Option<String>,
    },
    /// Stop managed services in a worktree and remove it
    Rm {
        worktree: String,
        /// Force Git worktree removal even with modified or untracked files (managed services still stop gracefully)
        #[arg(long)]
        force: bool,
    },
    /// Clean up orphaned panes, proxy routes, slots, cleanup records, `postRemove` hooks, and optional stale linked worktrees
    Gc {
        /// Preview orphaned/stale worktrees and cleanup actions without modifying state (exit 0)
        #[arg(long)]
        dry_run: bool,
        /// Also run `git worktree prune` after cleaning up orphaned state
        #[arg(long)]
        prune_git: bool,
        /// Also remove clean, inactive linked worktrees older than AGE (e.g. `24h`, `7d`, `2w`; skips active/dirty/unpushed unless --force)
        #[arg(long, value_name = "AGE")]
        stale: Option<String>,
        /// Force removal of dirty, unpushed, mounted, or active stale worktrees when used with --stale
        #[arg(short = 'f', long)]
        force: bool,
    },
}

#[derive(Subcommand, Debug)]
pub(crate) enum InspectAction {
    /// Review contexts, coupling, reachability, protection symmetry and sharing hazards
    Design {
        /// Emit concise single-line JSON output
        #[arg(long)]
        compact: bool,
    },
    /// Show the anchor-expanded, layer-merged effective configuration (redacted)
    Config {
        /// Show config paths, precedence and errors, even before setup
        #[arg(long, conflicts_with_all=["service", "env"])]
        paths: bool,
        /// Limit output to one service
        #[arg(long, value_name = "SERVICE")]
        service: Option<String>,
        /// Limit output to one environment (requires `--service`)
        #[arg(long, requires = "service", value_name = "ENV")]
        env: Option<String>,
        /// Emit concise single-line JSON output
        #[arg(long)]
        compact: bool,
    },
    /// Compare resolved endpoints, exports and process inputs between two selections
    #[command(after_help = "\
Examples:
  runtree inspect diff api=local --vs api=local db=local --text
  runtree inspect diff --preset-left dev --preset-right staging --text")]
    Diff {
        /// Left selection as explicit service=environment pairs (exclusive with --preset-left)
        #[arg(value_name = "SERVICE=ENV")]
        left: Vec<String>,
        /// Right selection as explicit service=environment pairs (exclusive with --preset-right)
        #[arg(long = "vs", num_args = 1.., value_name = "SERVICE=ENV")]
        right: Vec<String>,
        /// Preset name for the left selection
        #[arg(long = "preset-left", conflicts_with = "left", value_name = "NAME")]
        preset_left: Option<String>,
        /// Preset name for the right selection
        #[arg(long = "preset-right", conflicts_with = "right", value_name = "NAME")]
        preset_right: Option<String>,
        /// Limit comparison to one service
        #[arg(long, value_name = "SERVICE")]
        service: Option<String>,
        /// Include unchanged variable values (still redacted) alongside changed inputs
        #[arg(long)]
        all: bool,
        /// Compare pre-override configured inputs instead of effective launch values
        #[arg(long)]
        configured: bool,
        /// Tolerate missing required envFiles and unset ${VAR:?} guards
        #[arg(long)]
        allow_missing_env: bool,
        /// Emit concise single-line JSON output
        #[arg(long)]
        compact: bool,
    },
}

#[derive(Subcommand, Debug)]
pub(crate) enum DaemonCommands {
    /// Show background daemon PID, socket, active panes, and proxy listener status
    Status,
    /// Gracefully stop all managed PTYs, close reverse proxy, and shut down daemon
    Stop,
    /// List active runs across every repository registered with the background daemon
    Runs {
        /// Include active runs across all repositories (default behavior; kept as an explicit alias)
        #[arg(long)]
        all_repos: bool,
        /// Emit concise minified JSON
        #[arg(long)]
        compact: bool,
    },
    /// List all live routes registered in runtree's built-in reverse proxy across repos
    Routes,
    /// Set, inspect, or clear the dynamic fallback target run for reverse-proxy external requests
    DefaultRoute {
        /// Clear the dynamic default-route override and return to normal fallback selection
        #[arg(long)]
        clear: bool,
    },
    /// Trust or inspect runtree's built-in local HTTPS Root CA
    Tls {
        #[command(subcommand)]
        action: TlsCommands,
    },
}

#[derive(Subcommand, Debug)]
pub(crate) enum TlsCommands {
    /// Generate and trust runtree's local Root CA in the OS trust store
    Trust,
    /// Check whether runtree's local Root CA exists and is trusted
    Status,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_start_ephemeral_exec_with_preset_and_command_flags() {
        let cli = Cli::try_parse_from_iter([
            "runtree",
            "start",
            "-p",
            "local",
            "--ephemeral",
            "--exec",
            "--",
            "./test.sh",
            "-v",
        ])
        .expect("should parse start -p local --ephemeral --exec -- ./test.sh -v");
        assert_eq!(cli.selectors.preset, vec!["local"]);
        match cli.command {
            Some(Commands::Start {
                services,
                ephemeral,
                exec,
                exec_cmd,
                ..
            }) => {
                assert!(services.is_empty());
                assert!(ephemeral);
                assert!(exec);
                assert_eq!(exec_cmd, vec!["./test.sh", "-v"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_start_ephemeral_exec_with_explicit_selections() {
        let cli = Cli::try_parse_from_iter([
            "runtree",
            "start",
            "api=local",
            "db=local",
            "--ephemeral",
            "--exec",
            "--",
            "./test.sh",
            "--flag",
        ])
        .expect("should parse start api=local db=local --ephemeral --exec -- ./test.sh --flag");
        match cli.command {
            Some(Commands::Start {
                services,
                ephemeral,
                exec,
                exec_cmd,
                ..
            }) => {
                assert_eq!(services, vec!["api=local", "db=local"]);
                assert!(ephemeral);
                assert!(exec);
                assert_eq!(exec_cmd, vec!["./test.sh", "--flag"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_start_ephemeral_verify_only() {
        let cli = Cli::try_parse_from_iter(["runtree", "start", "api=local", "--ephemeral"])
            .expect("should parse start api=local --ephemeral");
        match cli.command {
            Some(Commands::Start {
                services,
                ephemeral,
                exec,
                exec_cmd,
                ..
            }) => {
                assert_eq!(services, vec!["api=local"]);
                assert!(ephemeral);
                assert!(!exec);
                assert!(exec_cmd.is_empty());
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_ci_with_preset_and_command() {
        let cli =
            Cli::try_parse_from_iter(["runtree", "ci", "-p", "local", "--", "./test.sh", "--flag"])
                .expect("should parse ci -p local -- ./test.sh --flag");
        assert_eq!(cli.selectors.preset, vec!["local"]);
        match cli.command {
            Some(Commands::Ci {
                selections,
                command,
                ..
            }) => {
                assert!(selections.is_empty());
                assert_eq!(command, vec!["./test.sh", "--flag"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_ci_with_selections_and_report_flags() {
        let cli = Cli::try_parse_from_iter([
            "runtree",
            "ci",
            "api=local",
            "--junit",
            "out.xml",
            "--summary-markdown",
            "summary.md",
            "--diagnostics-dir",
            "diag",
            "--diagnostics-on",
            "always",
            "--timeout",
            "10m",
            "--shutdown-timeout",
            "15s",
            "-s",
            "api",
        ])
        .expect("should parse ci api=local with CI flags");
        match cli.command {
            Some(Commands::Ci {
                selections,
                ci,
                command,
                ..
            }) => {
                assert_eq!(selections, vec!["api=local"]);
                assert_eq!(ci.junit, Some(PathBuf::from("out.xml")));
                assert_eq!(ci.summary_markdown, Some(PathBuf::from("summary.md")));
                assert_eq!(ci.diagnostics_dir, Some(PathBuf::from("diag")));
                assert_eq!(ci.diagnostics_on, Some(DiagnosticsOnArg::Always));
                assert_eq!(ci.timeout.as_deref(), Some("10m"));
                assert_eq!(ci.shutdown_timeout.as_deref(), Some("15s"));
                assert_eq!(ci.service.as_deref(), Some("api"));
                assert!(command.is_empty());
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parse_timeout_ms_supports_ms_s_m_h_and_rejects_invalid() {
        assert_eq!(parse_timeout_ms("250ms", "--timeout").unwrap(), 250);
        assert_eq!(parse_timeout_ms("6s", "--shutdown-timeout").unwrap(), 6_000);
        assert_eq!(parse_timeout_ms("5m", "--timeout").unwrap(), 300_000);
        assert_eq!(parse_timeout_ms("1h", "--timeout").unwrap(), 3_600_000);
        assert_eq!(
            parse_timeout_ms("168h", "--timeout").unwrap(),
            MAX_TIMEOUT_MS
        );
        assert!(parse_timeout_ms("169h", "--timeout").is_err());
        assert!(parse_timeout_ms("999999999999999h", "--timeout").is_err());
        assert!(parse_timeout_ms("0s", "--timeout").is_err());
        assert!(parse_timeout_ms("", "--timeout").is_err());
        assert!(parse_timeout_ms("10d", "--timeout").is_err());
        assert!(parse_timeout_ms("abc", "--timeout").is_err());
    }
}
