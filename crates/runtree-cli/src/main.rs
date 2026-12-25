mod attach_raw;
mod init;
mod logs;
mod output;
mod prompts;
mod remote_logs;
mod target;
mod traffic;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use clap::{Args, CommandFactory, FromArgMatches, Parser, Subcommand};
use clap_complete::{Shell, generate};
use runtree_protocol::strip_ansi_escapes;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, IsTerminal, Write};
use std::net::{TcpListener, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode as StdExitCode};

use runtree_core::clipboard::copy_to_clipboard_with_options;
use runtree_core::command::{
    ServicePreflightResult, inspect_service_executable, runner_command, shell_arg, worktree_arg,
};
use runtree_core::config::{ConfigPaths, find_config_file, load_config};
use runtree_core::cow::disk_usage_bytes;
use runtree_core::detector::{RuntimeSnapshot, StatusSnapshotFilter, build_workspace_snapshot};
use runtree_core::docs::{list_doc_sections, render_built_in_docs, render_doc_section};
use runtree_core::opener::{OpenOutcome, format_clickable_url, open_link_with_preferences};
use runtree_core::paths::expand_tilde_path;
use runtree_core::process_probe::SystemProcessSnapshot;
use runtree_core::prompt::{
    build_debug_prompt, build_onboard_prompt_with_runtime, build_operate_prompt, build_setup_prompt,
};
use runtree_core::resolver::{
    EnvFilePreview, ResolveOptions, contains_unallocated_port, extract_live_allocated_ports,
    get_default_env_name, resolve_deployment, resolve_exec_target, resolve_task_with_overrides,
};
use runtree_core::runtime::{default_interactive_shell, detect_runtime_environment};

use runtree_core::skill::check_skill_sync;
use runtree_core::state::{
    list_worktree_slots_for_repo, release_all_shared_owners_for_worktree, release_worktree_slot,
};
use runtree_core::worktree_state::{list_worktree_states_for_repo, remove_worktree_state};
use runtree_core::worktrees::{
    HydrateOptions, HydrateStepFilter, create_worktree, discover_repo_context,
    find_missing_env_template_pairs, hydrate_worktree, inspect_worktree_activity_age_secs,
    inspect_worktree_git_cleanliness, prune_git_worktrees, register_worktree_metadata,
    remove_worktree, resolve_worktree, run_post_remove_hooks,
};
use runtree_daemon::client::{DaemonClient, DaemonConnectProbe};
use runtree_daemon::live::{
    resolve_service_context, resolve_verify_context, validate_verify_targets,
};
use runtree_daemon::orchestrator::{
    StartOptions, StopOptions, check_managed_reuse, execute_adhoc_captured_raw,
    execute_adhoc_passthrough, execute_task, resolve_env_commands_for_config,
    restart_service_or_deployment_with_refresh, start_deployment, stop_all_deployments,
    stop_deployment, stop_selection,
};
use runtree_daemon::probes::{run_prerequisite_command, run_verify_checks};
use runtree_daemon::server::run_daemon_server;
use runtree_daemon::tls::{get_tls_status, trust_local_ca};
use runtree_protocol::{
    DeploymentKey, DeploymentStatus, ExitCode, LogQueryRequest, PaneKind, RepoContext,
    ResolvedDeployment, RouteMode, RpcPushEvent, RunRecord, RuntreeConfig, RuntreeError,
    RuntreeResult, ServiceOrigin, ServiceScope, ServiceState, WorktreeInfo,
    build_runtree_json_schema, is_valid_env_key, parse_age_duration_secs, parse_duration_ms,
};
use runtree_tui::{TuiLaunchOptions, run_tui};

use crate::attach_raw::attach_pane_raw;
use crate::output::{
    lifecycle_json, outln, print_error, print_json_ok, print_json_status, should_emit_json,
};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const ROOT_HELP_TEXT: &str = "\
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
  start [SVC=ENV...]     Start a preset or explicit selections (-i, -p, --save-preset) [alias: up]
  stop [SERVICES...]     Stop services, a run or all runs (--all)       [alias: down]
  restart [SERVICES...]  Restart services or a run (--compact)          [alias: rs]
  verify [--check ID]    Run smoke checks or retry one exact check (--compact)
  status                 Inspect runs (--compact, --active, --routes, --logs N) [aliases: ps, ls]
  logs [SERVICES...]     Observe, filter, summarize, and checkpoint logs (--summary, --after, --grep, -f)
  traffic [SERVICE]      Inspect or stream reverse-proxy HTTP traffic (--errors, --status, --request-id, -f)
  run [TASK]             Execute a one-shot task under `tasks:` (--set 'KEY=VAL')
  exec [-s SVC] -- CMD   Run an ad-hoc command in a service/worktree env [alias: x]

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
  daemon                 Manage background daemon: status, stop, routes, tls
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
";

#[derive(Parser, Debug)]
#[command(
    name = "runtree",
    version = VERSION,
    override_help = ROOT_HELP_TEXT,
    about = "Run development services across Git worktrees"
)]
struct Cli {
    /// Target worktree slug, branch, path, or "current" (default: current worktree)
    #[arg(short = 'w', long = "worktree", global = true)]
    worktree: Option<String>,

    #[command(flatten)]
    selectors: Selectors,

    /// Emit machine-readable JSON output
    #[arg(long, global = true, conflicts_with = "text")]
    json: bool,

    /// Emit concise human-readable text output even when stdout is not a TTY
    #[arg(long, global = true, conflicts_with = "json")]
    text: bool,

    /// Suppress non-essential human output
    #[arg(short = 'q', long, global = true)]
    quiet: bool,

    /// Use only this YAML file (.yaml or .yml), excluding saved personal presets
    #[arg(long, global = true)]
    config: Option<PathBuf>,

    /// Override state/socket directory (equivalent to RUNTREE_HOME; useful under sandboxes or CI)
    #[arg(long = "state-dir", global = true, value_name = "DIR")]
    state_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Args, Debug)]
struct Selectors {
    /// One named collection of service environments
    #[arg(short = 'p', long)]
    preset: Vec<String>,
    /// Exact running combination from `runtree status`
    #[arg(long)]
    id: Vec<String>,
    /// Explicit service=environment selection (repeatable; exclusive with -p and --id)
    #[arg(long, value_delimiter = ',')]
    select: Vec<String>,
}

impl Cli {
    // Clap's global arguments replace earlier occurrences across a subcommand
    // boundary. Collect selectors at each level so no choice is silently lost.
    fn with_selectors() -> clap::Command {
        fn add(cmd: clap::Command) -> clap::Command {
            Selectors::augment_args(cmd).mut_subcommands(add)
        }
        Self::command().mut_subcommands(add)
    }

    fn parse_command() -> Self {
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
        let mut cli = Self::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());
        let mut current = &matches;
        while let Some((_, sub)) = current.subcommand() {
            let args = Selectors::from_arg_matches(sub).unwrap_or_else(|e| e.exit());
            cli.selectors.preset.extend(args.preset);
            cli.selectors.id.extend(args.id);
            cli.selectors.select.extend(args.select);
            current = sub;
        }
        cli
    }
}

#[derive(Subcommand, Debug)]
#[allow(clippy::large_enum_variant)]
enum Commands {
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
    },
    /// Inspect whole-configuration design (`design`, default), expanded YAML/JSON (`config`), or side-by-side input diffs (`diff`)
    Inspect {
        #[command(subcommand)]
        action: Option<InspectAction>,
        /// Emit concise single-line JSON output (for default `design` review)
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
        /// Bypass daemon RAM cache and re-evaluate `envCommand:` dynamic secret/config fetchers
        #[arg(long)]
        refresh_env: bool,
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
        /// Include up to N recent redacted lines per managed runner (8 KiB maximum)
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
        logs: Option<u32>,
    },

    /// Run configured post-start `verify:` smoke checks against the active deployment
    Verify {
        /// Run only this exact project check ID or service.check ID
        #[arg(long)]
        check: Option<String>,
        /// Emit concise minified JSON omitting verbose timing on passing checks
        #[arg(long)]
        compact: bool,
    },

    /// Observe, filter, summarize, and checkpoint redacted service logs
    #[command(subcommand_precedence_over_arg = true)]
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
        /// Definition name (e.g. `EnvironmentConfig`), `personal` for personal YAML, or `list`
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
enum WtCommands {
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
enum InspectAction {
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
enum DaemonCommands {
    /// Show background daemon PID, socket, active panes, and proxy listener status
    Status,
    /// Gracefully stop all managed PTYs, close reverse proxy, and shut down daemon
    Stop,
    /// List all live routes registered in runtree's built-in reverse proxy across repos
    Routes,
    /// Trust or inspect runtree's built-in local HTTPS Root CA
    Tls {
        #[command(subcommand)]
        action: TlsCommands,
    },
}

#[derive(Subcommand, Debug)]
enum TlsCommands {
    /// Generate and trust runtree's local Root CA in the OS trust store
    Trust,
    /// Check whether runtree's local Root CA exists and is trusted
    Status,
}

fn main() -> StdExitCode {
    let cli = Cli::parse_command();
    if cli.json && cli.text {
        let err = RuntreeError::new(
            "INVALID_ARGS",
            "Cannot combine `--json` and `--text`",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Pass either `--json` for structured output or `--text` for human-readable output.",
        );
        return StdExitCode::from((print_error(&err, false) & 0xff) as u8);
    }
    if let Some(ref dir) = cli.state_dir {
        // SAFETY: runs synchronously on the main thread before Tokio spawns any worker threads.
        unsafe {
            std::env::set_var("RUNTREE_HOME", dir);
        }
    }
    let json_flag = cli.json;
    output::set_force_text(cli.text);

    // Static musl Linux builds default pthread stacks to 128 KiB; give Tokio workers 2 MiB stacks.
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(2 * 1024 * 1024)
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            let err = RuntreeError::new(
                "RUNTIME_INIT_ERROR",
                format!("Failed to initialize async runtime: {e}"),
                ExitCode::GeneralError,
            )
            .with_hint("Check available system thread limits and retry.");
            return StdExitCode::from(
                (print_error(&err, should_emit_json(json_flag)) & 0xff) as u8,
            );
        }
    };
    let code = rt.block_on(async move {
        match Box::pin(run_cli(cli)).await {
            Ok(exit_code) => exit_code,
            Err(err) => print_error(&err, should_emit_json(json_flag)),
        }
    });

    StdExitCode::from((code & 0xff) as u8)
}

fn collect_transitive_refs(
    val: &serde_json::Value,
    all_defs: &serde_json::Map<String, serde_json::Value>,
    out: &mut serde_json::Map<String, serde_json::Value>,
) {
    match val {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(ref_str)) = map.get("$ref")
                && let Some(target) = ref_str.strip_prefix("#/$defs/")
                && !out.contains_key(target)
                && let Some(def_val) = all_defs.get(target)
            {
                out.insert(target.to_string(), def_val.clone());
                collect_transitive_refs(def_val, all_defs, out);
            }
            for v in map.values() {
                collect_transitive_refs(v, all_defs, out);
            }
        }
        serde_json::Value::Array(arr) => {
            for v in arr {
                collect_transitive_refs(v, all_defs, out);
            }
        }
        _ => {}
    }
}

fn resolve_schema_alias(raw: &str) -> &str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "worktree" | "worktreeconfig" | "worktrees" => "WorktreeHooksConfig",
        "routing" | "routingconfig" => "RoutingGlobalConfig",
        "reuseexternal" | "detect" | "detectconfig" => "DetectRuleConfig",
        "route" | "routeconfig" => "ServiceRouteConfig",
        "service" | "services" => "ServiceConfig",
        "context" | "contexts" => "ContextRecord",
        "task" | "tasks" => "TaskConfig",
        "check" | "taskcheck" | "task.check" => "TaskCheck",
        "watch" | "taskwatch" | "task.watch" => "TaskWatch",
        "open" => "OpenPreferencesConfig",
        "ports" => "ServicePortsConfig",
        "env" | "envconfig" | "environment" | "environments" | "secrets" | "redaction" => {
            "EnvironmentConfig"
        }
        "ready" | "readyconfig" | "readycheck" => "ReadyCheckConfig",
        "health" | "healthconfig" | "healthcheck" | "servicehealthconfig" => "ServiceHealthConfig",
        "verify" | "verifyconfig" | "verifycheck" => "VerifyCheckConfig",
        "link" | "linkconfig" | "links" => "LinkTarget",
        "logs" | "servicelogs" | "servicelogsconfig" | "servicelogsobject" => "ServiceLogsConfig",
        "envfile" | "envfiles" | "envfileconfig" => "EnvFileEntry",
        "envcommand" | "envcommandconfig" => "EnvCommandConfig",
        "proxy" => "ProxyConfig",
        "split" | "splits" => "SplitConfig",
        "prerequisite" | "prerequisites" | "prereq" | "prereqs" => "PrerequisiteCheckConfig",
        "routemode" => "RouteMode",
        "routeprotocol" => "RouteProtocol",
        _ => raw.trim(),
    }
}

fn split_camel_tokens(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for ch in s.chars() {
        if !ch.is_ascii_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        if ch.is_ascii_uppercase() && !current.is_empty() {
            tokens.push(std::mem::take(&mut current));
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn suggest_schema_defs<'a>(query: &str, names: &[&'a str]) -> Vec<&'a str> {
    let q = query.trim().to_ascii_lowercase();
    let q_stem = q.strip_suffix("config").unwrap_or(&q);
    let q_tokens: Vec<String> = split_camel_tokens(query.trim())
        .into_iter()
        .filter(|t| t.len() >= 4 && !matches!(t.as_str(), "config" | "confg" | "object"))
        .collect();
    let prioritize_root = matches!(
        q_stem,
        "project" | "preset" | "presets" | "root" | "runtree" | "config" | "defaultpreset"
    ) || matches!(
        q.as_str(),
        "projectconfig" | "presetconfig" | "presetsconfig" | "rootconfig"
    );
    let mut scored: Vec<(usize, &'a str)> = Vec::new();
    for &name in names {
        let lower = name.to_ascii_lowercase();
        if lower.contains(&q) || (!q_stem.is_empty() && lower.contains(q_stem)) {
            scored.push((0, name));
            continue;
        }
        if !q_tokens.is_empty() && q_tokens.iter().any(|t| lower.contains(t.as_str())) {
            scored.push((1, name));
            continue;
        }
        let dist = runtree_core::config::edit_distance(&q, &lower);
        if dist <= 5 {
            scored.push((dist + 1, name));
        }
    }
    scored.sort_by_key(|(d, n)| (*d, *n));
    let mut out: Vec<&'a str> = Vec::with_capacity(3);
    if prioritize_root {
        out.push("RuntreeConfig");
    }
    for (_, name) in scored {
        if out.len() >= 3 {
            break;
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

fn suggest_doc_section<'a>(
    query: &str,
    sections: &[&'a str],
) -> Option<(&'a str, Option<&'static str>)> {
    let q = query.trim().to_ascii_lowercase();
    let mapped = match q.as_str() {
        "preset" | "presets" | "selection" | "selections" | "context" | "contexts"
        | "dependencies" | "dependson" | "requires" => Some((
            "composition",
            Some("Presets, selections and contexts are documented in `composition`."),
        )),
        "prerequisite" | "prerequisites" | "prereq" | "prereqs" | "doctor" | "checks"
        | "verification" => Some((
            "verify",
            Some("Machine prerequisites and application checks are documented in `verify`."),
        )),
        "port" | "ports" | "proxy" | "route" | "routes" | "tls" | "https" => Some((
            "routing",
            Some("HTTP routes, named TCP ports and TLS are documented in `routing`."),
        )),
        "dotenv" | "envfiles" | "secrets" | "redaction" | "exports" => Some((
            "env",
            Some("Environment files, exports and provenance redaction are documented in `env`."),
        )),
        "logs" | "log" | "traffic" | "marks" | "mark" | "cursors" | "cursor" | "checkpoints" => {
            Some((
                "agents",
                Some(
                    "Log summaries, cursors, marks, request correlation and proxy traffic are documented in `agents`.",
                ),
            ))
        }
        "readiness" | "health" | "probes" => Some((
            "ready",
            Some("Readiness and health probes are documented in `ready`."),
        )),
        "hooks" | "watch" | "prepare" | "task" => Some((
            "tasks",
            Some("Lifecycle tasks, watch triggers and timeouts are documented in `tasks`."),
        )),
        "worktree" | "personal" | "cleanup" => Some((
            "worktrees",
            Some("Worktree setup, personal configs and cleanup are documented in `worktrees`."),
        )),
        "exit" | "exitcode" | "exitcodes" | "codes" => Some((
            "exit-codes",
            Some("Semantic exit codes are documented in `exit-codes`."),
        )),
        _ => None,
    };
    if let Some((target, note)) = mapped
        && let Some(&exact) = sections.iter().find(|&&s| s == target)
    {
        return Some((exact, note));
    }
    let mut best: Option<(usize, &'a str)> = None;
    for &sec in sections {
        let dist = runtree_core::config::edit_distance(&q, sec);
        if dist <= 3 && best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, sec));
        }
    }
    best.map(|(_, s)| (s, None))
}

fn summarize_schema_prop(val: &serde_json::Value) -> serde_json::Value {
    let Some(map) = val.as_object() else {
        return val.clone();
    };
    let mut out = serde_json::Map::new();
    for key in ["type", "$ref", "enum", "const", "default", "description"] {
        if let Some(v) = map.get(key) {
            out.insert(key.to_string(), v.clone());
        }
    }
    if let Some(items) = map.get("items") {
        out.insert("items".into(), summarize_schema_prop(items));
    }
    if let Some(ap) = map.get("additionalProperties") {
        if ap.is_object() {
            out.insert("additionalProperties".into(), summarize_schema_prop(ap));
        } else {
            out.insert("additionalProperties".into(), ap.clone());
        }
    }
    for union_key in ["anyOf", "oneOf"] {
        if let Some(serde_json::Value::Array(arr)) = map.get(union_key) {
            let summarized: Vec<serde_json::Value> =
                arr.iter().map(summarize_schema_prop).collect();
            out.insert(union_key.to_string(), serde_json::Value::Array(summarized));
        }
    }
    if out.is_empty() {
        val.clone()
    } else {
        serde_json::Value::Object(out)
    }
}

fn build_shallow_props_summary(
    def_name: &str,
    schema_val: &serde_json::Value,
    defs_map: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let mut obj = serde_json::Map::new();
    obj.insert("definition".into(), json!(def_name));
    if let Some(desc) = schema_val.get("description") {
        obj.insert("description".into(), desc.clone());
    }
    if let Some(req) = schema_val.get("required") {
        obj.insert("required".into(), req.clone());
    }
    if let Some(props) = schema_val.get("properties").and_then(|v| v.as_object()) {
        let mut summary_props = serde_json::Map::new();
        for (k, v) in props {
            summary_props.insert(k.clone(), summarize_schema_prop(v));
        }
        obj.insert(
            "properties".into(),
            serde_json::Value::Object(summary_props),
        );
        obj.insert(
            "hint".into(),
            json!(format!(
                "Run `runtree docs --schema {def_name} --field <name> --compact` to inspect a single field and its referenced types."
            )),
        );
    } else {
        // Union / enum schema (e.g. ServiceRouteConfig, LinkTarget): include shallow variants
        let mut shallow = schema_val.clone();
        if let Some(map) = shallow.as_object_mut() {
            map.remove("$defs");
        }
        obj.insert("schema".into(), summarize_schema_prop(&shallow));
        // Also list any referenced object variant definitions for convenience
        let mut variant_defs = Vec::new();
        for union_key in ["anyOf", "oneOf"] {
            if let Some(arr) = schema_val.get(union_key).and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(r) = item.get("$ref").and_then(|v| v.as_str())
                        && let Some(name) = r.strip_prefix("#/$defs/")
                        && defs_map.contains_key(name)
                    {
                        variant_defs.push(name.to_string());
                    }
                }
            }
        }
        if !variant_defs.is_empty() {
            obj.insert("variantDefs".into(), json!(variant_defs));
        }
    }
    serde_json::Value::Object(obj)
}

fn find_property_on_schema<'a>(
    schema_val: &'a serde_json::Value,
    defs_map: &'a serde_json::Map<String, serde_json::Value>,
    field_name: &str,
) -> (Option<(String, &'a serde_json::Value, bool)>, Vec<String>) {
    let mut available = Vec::new();
    let collect_from_obj = |obj: &'a serde_json::Value,
                            avail: &mut Vec<String>|
     -> Option<(String, &'a serde_json::Value, bool)> {
        let props = obj.get("properties").and_then(|v| v.as_object())?;
        let req_list: Vec<&str> = obj
            .get("required")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
            .unwrap_or_default();
        for (k, v) in props {
            if !avail.iter().any(|x| x == k) {
                avail.push(k.clone());
            }
            if k.eq_ignore_ascii_case(field_name) {
                let is_req = req_list.iter().any(|r| r == k);
                return Some((k.clone(), v, is_req));
            }
        }
        None
    };

    if let Some(found) = collect_from_obj(schema_val, &mut available) {
        available.sort_unstable();
        return (Some(found), available);
    }

    // Check union variants (e.g. ServiceRouteConfig -> ServiceRouteObject)
    for union_key in ["anyOf", "oneOf"] {
        if let Some(arr) = schema_val.get(union_key).and_then(|v| v.as_array()) {
            for branch in arr {
                let resolved = branch
                    .get("$ref")
                    .and_then(|v| v.as_str())
                    .and_then(|r| r.strip_prefix("#/$defs/"))
                    .and_then(|n| defs_map.get(n))
                    .unwrap_or(branch);
                if let Some(found) = collect_from_obj(resolved, &mut available) {
                    available.sort_unstable();
                    return (Some(found), available);
                }
            }
        }
    }

    available.sort_unstable();
    (None, available)
}

fn schema_type_label(schema: &serde_json::Value) -> String {
    if let Some(name) = schema["$ref"].as_str() {
        return name.trim_start_matches("#/$defs/").to_string();
    }
    if let Some(value) = schema.get("const") {
        return value.to_string();
    }
    if let Some(values) = schema["enum"].as_array() {
        return values
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" | ");
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(variants) = schema[key].as_array() {
            return variants
                .iter()
                .filter(|v| v["type"] != "null")
                .map(schema_type_label)
                .collect::<Vec<_>>()
                .join(" | ");
        }
    }
    let ty = &schema["type"];
    let kind = ty.as_str().or_else(|| {
        ty.as_array()?
            .iter()
            .filter_map(|v| v.as_str())
            .find(|t| *t != "null")
    });
    match kind {
        Some("array") => format!("{}[]", schema_type_label(&schema["items"])),
        Some("object") if schema["additionalProperties"].is_object() => {
            format!(
                "map<{}>",
                schema_type_label(&schema["additionalProperties"])
            )
        }
        Some("object") if schema["additionalProperties"] == serde_json::Value::Bool(true) => {
            "map<any>".into()
        }
        Some(t) => t.to_string(),
        None => "any".into(),
    }
}

fn render_schema_fields(
    name: &str,
    schema: &serde_json::Value,
    defs: &serde_json::Map<String, serde_json::Value>,
    as_json: bool,
    compact: bool,
) -> String {
    // Definitions like `route` also accept a boolean; show their object
    // variant's own fields without expanding referenced types recursively.
    let object = schema["anyOf"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["$ref"].as_str()?.strip_prefix("#/$defs/"))
        .filter_map(|name| defs.get(name))
        .find(|v| v["properties"].is_object())
        .unwrap_or(schema);
    let required = object["required"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut fields = BTreeMap::new();
    if let Some(properties) = object["properties"].as_object() {
        for (field, prop) in properties {
            let mut entry = json!({
                "type": schema_type_label(prop),
                "required": required.iter().any(|r| r == field),
            });
            if let Some(default) = prop.get("default") {
                entry["default"] = default.clone();
            }
            if let Some(meta) = prop.get("x-runtree") {
                entry["templates"] = meta["templates"].clone();
                entry["phase"] = meta["phase"].clone();
                if let Some(keys) = meta.get("nestedKeys") {
                    entry["nestedKeys"] = keys.clone();
                    entry["collisions"] = meta["collisions"].clone();
                }
            }
            fields.insert(field, entry);
        }
    }
    let ty = schema_type_label(schema);
    if as_json || compact {
        let result = json!({"ok": true, "definition": name, "type": ty, "fields": fields});
        return if compact {
            result.to_string()
        } else {
            serde_json::to_string_pretty(&result).unwrap_or_default()
        };
    }
    let mut text = if ty == "object" {
        String::new()
    } else {
        format!("{name}: {ty}\n")
    };
    if !fields.is_empty() {
        let width = fields.keys().map(|k| k.len()).max().unwrap_or(0).max(5);
        let type_width = fields
            .values()
            .filter_map(|v| v["type"].as_str())
            .map(str::len)
            .max()
            .unwrap_or(0)
            .max(4);
        text.push_str(&format!(
            "{:<width$}  {:<type_width$}  TEMPLATES    PHASE        REQUIRED  DEFAULT\n",
            "FIELD", "TYPE"
        ));
        for (field, info) in fields {
            let kind = info["type"].as_str().unwrap_or("any");
            let req = if info["required"] == true {
                "yes"
            } else {
                "no"
            };
            let default = info
                .get("default")
                .map(ToString::to_string)
                .unwrap_or_default();
            let templates = if info.get("nestedKeys").is_some() {
                "keys+values"
            } else {
                info["templates"].as_str().unwrap_or("-")
            };
            let phase = info["phase"].as_str().unwrap_or("-");
            text.push_str(&format!("{field:<width$}  {kind:<type_width$}  {templates:<11}  {phase:<11}  {req:<8}  {default}\n"));
        }
    }
    text.trim_end().to_string()
}

fn render_schema_output(
    def: Option<&str>,
    compact: bool,
    props_only: bool,
    field: Option<&str>,
    fields_only: bool,
    as_json: bool,
) -> RuntreeResult<String> {
    let personal = def.is_some_and(|s| s.eq_ignore_ascii_case("personal"));
    let val = if personal {
        runtree_protocol::build_personal_json_schema()
    } else {
        build_runtree_json_schema()
    };
    let empty_map = serde_json::Map::new();
    let defs_map = val
        .get("$defs")
        .and_then(|v| v.as_object())
        .unwrap_or(&empty_map);
    let mut names: Vec<&str> = defs_map.keys().map(String::as_str).collect();
    names.sort_unstable();

    let effective_def = match def {
        _ if personal && !fields_only && !props_only && field.is_none() => None,
        Some(d) => Some(d),
        None if fields_only || props_only || field.is_some() => Some("RuntreeConfig"),
        None => None,
    };

    let output_val = match effective_def {
        None => val,
        Some(raw_name) => {
            let lookup_name = resolve_schema_alias(raw_name);

            if lookup_name.eq_ignore_ascii_case("list") {
                json!({
                    "root": "RuntreeConfig",
                    "personal": "runtree docs --schema personal",
                    "definitions": names,
                    "hint": "Run `runtree docs --schema <Name> --fields-only` for types and defaults, `--props --compact` for descriptions, or `--field <prop> --compact` for a single property."
                })
            } else {
                let (resolved_name, target_schema): (String, serde_json::Value) = if lookup_name
                    .eq_ignore_ascii_case("root")
                    || lookup_name.eq_ignore_ascii_case("RuntreeConfig")
                    || personal
                {
                    let mut root_obj = val.as_object().cloned().unwrap_or_default();
                    root_obj.remove("$defs");
                    (
                        if personal {
                            "personal"
                        } else {
                            "RuntreeConfig"
                        }
                        .to_string(),
                        serde_json::Value::Object(root_obj),
                    )
                } else if let Some((matched_key, matched_val)) = defs_map
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(lookup_name))
                {
                    (matched_key.clone(), matched_val.clone())
                } else {
                    let suggestions = suggest_schema_defs(raw_name, &names);
                    let hint = if suggestions.is_empty() {
                        format!(
                            "Available definitions (or `RuntreeConfig`, `list`): {}",
                            names.join(", ")
                        )
                    } else {
                        format!(
                            "Did you mean: {}? Available definitions (or `RuntreeConfig`, `list`): {}",
                            suggestions.join(", "),
                            names.join(", ")
                        )
                    };
                    return Err(RuntreeError::new(
                        "DEF_NOT_FOUND",
                        format!("Schema definition \"{raw_name}\" not found"),
                        ExitCode::NotFound,
                    )
                    .with_hint(hint));
                };

                if fields_only {
                    return Ok(render_schema_fields(
                        &resolved_name,
                        &target_schema,
                        defs_map,
                        as_json,
                        compact,
                    ));
                }
                if let Some(field_name) = field {
                    let (found, available) =
                        find_property_on_schema(&target_schema, defs_map, field_name);
                    let Some((matched_field, prop_val, is_req)) = found else {
                        let suggestions = runtree_core::config::suggest_fields(
                            field_name,
                            available.iter().map(|name| name.as_str()),
                        );
                        let hint = if !suggestions.is_empty() {
                            format!(
                                "Did you mean `{}`? Run `runtree docs --schema {resolved_name} --fields-only`.",
                                suggestions.join("` or `")
                            )
                        } else if available.is_empty() {
                            format!("Definition \"{resolved_name}\" has no object properties.")
                        } else {
                            format!(
                                "Available fields on {resolved_name}: {}",
                                available.join(", ")
                            )
                        };
                        return Err(RuntreeError::new(
                            "FIELD_NOT_FOUND",
                            format!(
                                "Field \"{field_name}\" not found on schema definition \"{resolved_name}\""
                            ),
                            ExitCode::NotFound,
                        )
                        .with_hint(hint));
                    };
                    let mut obj = serde_json::Map::new();
                    obj.insert("definition".into(), json!(resolved_name));
                    obj.insert("field".into(), json!(matched_field));
                    obj.insert("required".into(), json!(is_req));
                    if props_only {
                        obj.insert("schema".into(), summarize_schema_prop(prop_val));
                    } else {
                        obj.insert("schema".into(), prop_val.clone());
                        let mut referenced = serde_json::Map::new();
                        collect_transitive_refs(prop_val, defs_map, &mut referenced);
                        // Compact inspection describes interpolation on the requested
                        // field only. Keep the referenced types and descriptions.
                        if compact {
                            for def in referenced.values_mut() {
                                for (_, child) in def
                                    .get_mut("properties")
                                    .and_then(serde_json::Value::as_object_mut)
                                    .into_iter()
                                    .flatten()
                                {
                                    if let Some(map) = child.as_object_mut() {
                                        map.remove("x-runtree");
                                    }
                                }
                            }
                        }
                        if !referenced.is_empty() {
                            obj.insert("$defs".into(), serde_json::Value::Object(referenced));
                        }
                    }
                    serde_json::Value::Object(obj)
                } else if props_only {
                    build_shallow_props_summary(&resolved_name, &target_schema, defs_map)
                } else if resolved_name == "RuntreeConfig" {
                    json!({
                        "definition": "RuntreeConfig",
                        "schema": target_schema,
                        "availableDefs": names,
                    })
                } else {
                    let mut referenced = serde_json::Map::new();
                    collect_transitive_refs(&target_schema, defs_map, &mut referenced);
                    referenced.remove(&resolved_name);
                    let mut obj = serde_json::Map::new();
                    obj.insert("definition".into(), json!(resolved_name));
                    obj.insert("schema".into(), target_schema);
                    if !referenced.is_empty() {
                        obj.insert("$defs".into(), serde_json::Value::Object(referenced));
                    }
                    serde_json::Value::Object(obj)
                }
            }
        }
    };

    let serialized = if compact {
        serde_json::to_string(&output_val)
    } else {
        serde_json::to_string_pretty(&output_val)
    }
    .unwrap_or_default();
    Ok(serialized)
}

// Schema and reference output is commonly piped to `head`. A reader that
// already has enough data may close the pipe before the final write.
fn write_document(text: &str) -> RuntreeResult<ExitCode> {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|_| out.flush()) {
        Ok(()) => Ok(ExitCode::Ok),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => Ok(ExitCode::Ok),
        Err(e) => Err(RuntreeError::new(
            "OUTPUT_WRITE_FAILED",
            format!("Could not write documentation: {e}"),
            ExitCode::GeneralError,
        )
        .with_hint("Check the output destination and available space.")),
    }
}

pub(crate) fn is_tty_interactive(json_flag: bool) -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal() && !should_emit_json(json_flag)
}

async fn eval_env_commands_cli(
    config: &RuntreeConfig,
    repo_root: &str,
    wt: &WorktreeInfo,
    env: &str,
    refresh: bool,
    allow_missing: bool,
) -> RuntreeResult<(BTreeMap<String, BTreeMap<String, String>>, Vec<String>)> {
    let mut daemon_opt = DaemonClient::try_connect().await.ok().flatten();
    resolve_env_commands_for_config(
        config,
        repo_root,
        wt,
        env,
        refresh,
        allow_missing,
        daemon_opt.as_mut(),
    )
    .await
}

fn pick_service_interactively(
    resolved: &ResolvedDeployment,
    prompt_msg: &str,
    explicit: Option<&str>,
    json_flag: bool,
) -> RuntreeResult<Option<String>> {
    if let Some(id) = explicit {
        return Ok(Some(id.to_string()));
    }
    if resolved.services.len() == 1 {
        return Ok(Some(resolved.services[0].id.clone()));
    }
    if is_tty_interactive(json_flag) && !resolved.services.is_empty() {
        let hints: Vec<String> = resolved
            .services
            .iter()
            .map(|s| {
                s.route
                    .as_ref()
                    .map(|r| r.url.clone())
                    .unwrap_or_else(|| resolved.sensitive.redact(&s.command))
            })
            .collect();
        let options: Vec<prompts::SelectOption<'_>> = resolved
            .services
            .iter()
            .zip(hints.iter())
            .map(|(s, h)| prompts::SelectOption::new(&s.id, &s.id, h.as_str()))
            .collect();
        return prompts::select(prompt_msg, &options)
            .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError));
    }
    Ok(resolved.services.first().map(|s| s.id.clone()))
}

fn selector_arg(value: &str) -> String {
    if value.contains('=') {
        format!("--select {value}")
    } else {
        format!("-p {value}")
    }
}

async fn run_cli(mut cli: Cli) -> RuntreeResult<i32> {
    let selector = target::resolve(&mut cli).await?;
    if let Some(Commands::Exec {
        service,
        configured,
        cwd,
        shell,
        set_env,
        refresh_env,
        timeout,
        capture_logs,
        settle,
        max_settle,
        only_stderr,
        dry_run,
        yes,
        command,
    }) = cli.command
    {
        return handle_exec_cmd(
            cli.config.as_deref(),
            cli.worktree.as_deref(),
            selector.as_deref(),
            cli.json,
            cli.quiet,
            service.as_deref(),
            configured,
            cwd.as_deref(),
            shell,
            &set_env,
            refresh_env,
            timeout.as_deref(),
            capture_logs.as_deref(),
            settle.as_deref(),
            max_settle.as_deref(),
            only_stderr,
            dry_run,
            yes,
            command,
        )
        .await;
    }
    Box::pin(run_cli_semantic(cli, selector.as_deref()))
        .await
        .map(ExitCode::as_i32)
}

#[allow(clippy::too_many_arguments)]
async fn handle_exec_cmd(
    g_cfg: Option<&Path>,
    g_wt: Option<&str>,
    g_env: Option<&str>,
    g_json: bool,
    g_quiet: bool,
    service: Option<&str>,
    configured: bool,
    cwd_override: Option<&str>,
    shell: Option<String>,
    set_env: &[String],
    refresh_env: bool,
    timeout: Option<&str>,
    capture_logs: Option<&str>,
    settle: Option<&str>,
    max_settle: Option<&str>,
    only_stderr: bool,
    dry_run: bool,
    yes: bool,
    command: Vec<String>,
) -> RuntreeResult<i32> {
    if configured && service.is_none() {
        return Err(RuntreeError::new(
            "INVALID_ARGS",
            "`exec --configured` requires a service.",
            ExitCode::InvalidArgs,
        )
        .with_hint(
            "Use `runtree exec -s <service> --configured -- <command>` or omit `--configured`.",
        ));
    }
    let mut env_overrides: BTreeMap<String, String> = BTreeMap::new();
    for pair in set_env {
        let Some((k, v)) = pair.split_once('=') else {
            return Err(RuntreeError::new(
                "INVALID_ENV_OVERRIDE",
                format!("Invalid --set \"{pair}\": expected KEY=VAL"),
                ExitCode::InvalidArgs,
            ));
        };
        if !is_valid_env_key(k) {
            return Err(RuntreeError::new(
                "INVALID_ENV_OVERRIDE",
                format!("Invalid env key \"{k}\" in --set \"{pair}\""),
                ExitCode::InvalidArgs,
            ));
        }
        env_overrides.insert(k.to_string(), v.to_string());
    }

    let timeout_ms = match timeout {
        Some(raw) => {
            let ms = parse_duration_ms(raw)?;
            if ms == 0 {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--timeout` must be greater than 0 (e.g. `30s`, `2m`)",
                    ExitCode::InvalidArgs,
                ));
            }
            Some(ms)
        }
        None => None,
    };

    let proc_cwd = std::env::current_dir()
        .map_err(|e| RuntreeError::new("CWD_ERROR", e.to_string(), ExitCode::GeneralError))?;
    let ctx = discover_repo_context(&proc_cwd)?;
    let wt = resolve_worktree(&ctx, g_wt)?;
    let loaded = load_config(Path::new(&wt.path), Path::new(&ctx.repo_root), g_cfg)?;
    let env = g_env
        .map(str::to_string)
        .unwrap_or_else(|| get_default_env_name(&loaded.config));

    let resolved_dep = resolve_service_context(
        &loaded.config,
        &ctx.repo_root,
        &wt,
        &env,
        refresh_env,
        configured,
    )
    .await?;

    let resolved_exec = resolve_exec_target(
        &loaded.config,
        &resolved_dep,
        service,
        cwd_override,
        shell,
        command,
        &env_overrides,
    )?;

    let settle_ms = settle.map(parse_duration_ms).transpose()?;
    let max_settle_ms = max_settle.map(parse_duration_ms).transpose()?;
    let capture_services: Option<Vec<String>> = capture_logs
        .map(|raw| -> RuntreeResult<Vec<String>> {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
                return Ok(Vec::new());
            }
            let svcs: Vec<String> = trimmed
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if svcs.is_empty() {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--capture-logs` value cannot contain only commas",
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Pass `--capture-logs all` or comma-separated service IDs from this selection.",
                ));
            }
            for s in &svcs {
                if !resolved_dep.services.iter().any(|rs| rs.id == *s) {
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Service \"{s}\" in `--capture-logs` is not part of this selection"),
                        ExitCode::NotFound,
                    )
                    .with_hint(
                        "Pass `--capture-logs all` or comma-separated service IDs from this selection.",
                    ));
                }
            }
            Ok(svcs)
        })
        .transpose()?;

    if dry_run {
        if should_emit_json(g_json) {
            print_json_ok(
                json!({
                    "dryRun": true,
                    "worktree": wt.slug,
                    "env": env,
                    "service": resolved_exec.service_id,
                    "cwd": resolved_exec.cwd,
                    "command": resolved_exec.sensitive.redact_argv(&resolved_exec.command),
                    "shell": resolved_exec.shell,
                    "confirmRequired": resolved_exec.confirm,
                    "variables": resolved_exec.sensitive.redact_env(&resolved_exec.env, &resolved_exec.tainted_env_keys, false),
                }),
                &[],
            );
        } else if !g_quiet {
            let scope_label = resolved_exec
                .service_id
                .as_deref()
                .map(|s| format!("service `{s}`"))
                .unwrap_or_else(|| "worktree root".to_string());
            let shell_note = resolved_exec
                .shell
                .as_deref()
                .map(|s| format!(" via `{s}`"))
                .unwrap_or_default();
            outln!(
                "Dry run exec ({scope_label}) in {} ({env}){shell_note}: `{}`",
                resolved_exec.cwd,
                resolved_exec
                    .sensitive
                    .redact_argv(&resolved_exec.command)
                    .join(" ")
            );
        }
        return Ok(ExitCode::Ok.as_i32());
    }

    if resolved_exec.confirm && !yes {
        let protected = runtree_core::composition::catalog(&loaded.config)
            .resolve(&env)
            .map(|p| p.protected)
            .unwrap_or_default();
        return Err(RuntreeError::new(
            "CONFIRMATION_REQUIRED",
            format!(
                "Environment \"{env}\" requires confirmation. Pass --yes to confirm executing an ad-hoc command against this target."
            ),
            ExitCode::ConfirmationRequired,
        )
        .with_detail("protected", json!(protected))
        .with_hint(format!(
            "If authorized, re-run with `runtree exec {} {} --yes -- ...`.",
            worktree_arg(&wt.path),
            selector_arg(&env)
        )));
    }

    // Snapshot daemon cursor before spawning command when `--capture-logs` is requested.
    let run_key = resolved_dep.run_record().key;
    let mut start_cursor: Option<u64> = None;
    if capture_services.is_some() {
        let mut client = DaemonClient::try_connect().await?.ok_or_else(|| {
            RuntreeError::new(
                "DAEMON_NOT_RUNNING",
                "Cannot capture logs because runtree daemon is not running",
                ExitCode::NotFound,
            )
            .with_hint("Start the target run first with `runtree start` or omit `--capture-logs`.")
        })?;
        let ping_info = client.ping().await?;
        let is_active = ping_info.runs.iter().any(|r| r.key == run_key);
        if is_active {
            if let Ok(mark) = client
                .create_log_mark(
                    run_key.clone(),
                    resolved_dep.deployment_id.clone(),
                    "last-exec".into(),
                    None,
                    true,
                )
                .await
            {
                start_cursor = Some(mark.cursor);
            } else {
                start_cursor = client.current_cursor().await.ok();
            }
        } else {
            return Err(RuntreeError::new(
                "RUN_NOT_FOUND",
                "Cannot capture logs because no active run matches this selection",
                ExitCode::NotFound,
            )
            .with_hint(
                "Start the target run first with `runtree start`, or target an active run with `--id <ID>`.",
            ));
        }
    }

    let json_mode = g_json;
    if json_mode || capture_services.is_some() || only_stderr {
        let effective_timeout = timeout_ms.unwrap_or(5 * 60 * 1_000);
        let exec_result = execute_adhoc_captured_raw(&resolved_exec, effective_timeout).await;

        let mut captured_logs = None;
        let mut end_cursor = None;
        if let Ok(Some(mut client)) = DaemonClient::try_connect().await {
            if let Some(svcs) = capture_services {
                let q = LogQueryRequest {
                    key: run_key,
                    run_id: Some(resolved_dep.deployment_id.clone()),
                    services: svcs,
                    after_cursor: start_cursor,
                    include_proxy: true,
                    collapse: true,
                    wait_quiet_ms: settle_ms,
                    timeout_ms: max_settle_ms.or_else(|| settle_ms.map(|s| s.max(2_000))),
                    ..Default::default()
                };
                if let Ok(resp) = client.query_logs(q).await {
                    end_cursor = Some(resp.next_cursor);
                    captured_logs = Some(resp);
                }
            }
            if end_cursor.is_none() {
                end_cursor = client.current_cursor().await.ok();
            }
        }

        let res = match exec_result {
            Ok(res) => res,
            Err(mut err) => {
                if let Some(c) = end_cursor {
                    err = err.with_detail("cursor", json!(c));
                }
                if let Some(ref logs) = captured_logs {
                    err = err.with_detail(
                        "capturedLogs",
                        serde_json::to_value(logs).unwrap_or_else(|_| json!({})),
                    );
                }
                return Err(err);
            }
        };

        if json_mode {
            if res.exit_code != 0 {
                let display_cmd = res.command.join(" ");
                let mut err = RuntreeError::new(
                    "EXEC_FAILED",
                    format!("Command `{display_cmd}` exited with code {}", res.exit_code),
                    ExitCode::ServiceExited,
                )
                .with_detail("service", json!(res.service))
                .with_detail("cwd", json!(res.cwd))
                .with_detail("command", json!(res.command))
                .with_detail("shell", json!(res.shell))
                .with_detail("processExitCode", json!(res.exit_code))
                .with_detail("durationMs", json!(res.duration_ms))
                .with_detail("stderr", json!(res.stderr));
                if !only_stderr {
                    err = err.with_detail("stdout", json!(res.stdout));
                }
                if let Some(c) = end_cursor {
                    err = err.with_detail("cursor", json!(c));
                }
                if let Some(ref logs) = captured_logs {
                    err = err.with_detail(
                        "capturedLogs",
                        serde_json::to_value(logs).unwrap_or_else(|_| json!({})),
                    );
                }
                return Err(err);
            }
            let mut payload = json!({
                "worktree": wt.slug,
                "env": env,
                "service": res.service,
                "cwd": res.cwd,
                "command": res.command,
                "shell": res.shell,
                "exitCode": res.exit_code,
                "durationMs": res.duration_ms,
                "stderr": res.stderr,
            });
            if !only_stderr {
                payload["stdout"] = json!(res.stdout);
            }
            if let Some(c) = end_cursor {
                payload["cursor"] = json!(c);
            }
            if let Some(ref logs) = captured_logs {
                payload["capturedLogs"] = serde_json::to_value(logs).unwrap_or_else(|_| json!({}));
            }
            print_json_ok(payload, &[]);
            Ok(ExitCode::Ok.as_i32())
        } else {
            if !only_stderr && !res.stdout.is_empty() {
                let _ = output::write_stdout(&res.stdout);
                if !res.stdout.ends_with('\n') {
                    outln!();
                }
            }
            if !res.stderr.is_empty() {
                let _ = output::write_stderr(&res.stderr);
                if !res.stderr.ends_with('\n') {
                    output::err_outln!();
                }
            }
            if let Some(ref logs) = captured_logs {
                output::print_log_query_stderr(logs);
            }
            Ok(res.exit_code)
        }
    } else {
        execute_adhoc_passthrough(&resolved_exec, timeout_ms).await
    }
}

async fn run_cli_semantic(cli: Cli, g_env: Option<&str>) -> RuntreeResult<ExitCode> {
    let cwd = std::env::current_dir()
        .map_err(|e| RuntreeError::new("CWD_ERROR", e.to_string(), ExitCode::GeneralError))?;

    let g_wt = cli.worktree.as_deref();
    let g_json = cli.json;
    let g_quiet = cli.quiet;
    let g_cfg = cli.config.as_deref();
    let g_id = cli.selectors.id.first().cloned();

    match cli.command {
        Some(Commands::InternalDaemon) => {
            run_daemon_server(VERSION.to_string()).await?;
            return Ok(ExitCode::Ok);
        }
        Some(Commands::Docs {
            fields_only: true,
            section,
            field,
            def,
            ..
        }) if section.is_some()
            || field.is_some()
            || def
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case("list")) =>
        {
            return Err(RuntreeError::new(
                "INVALID_ARGS",
                "`--fields-only` expects a schema definition, not a section, list or single field.",
                ExitCode::InvalidArgs,
            )
            .with_hint("Run `runtree docs --schema EnvironmentConfig --fields-only --json`."));
        }
        Some(Commands::Docs {
            section: Some(sec), ..
        }) => {
            let sections = list_doc_sections();
            if sec.eq_ignore_ascii_case("list") {
                if g_json {
                    print_json_ok(
                        json!({
                            "sections": sections,
                            "hint": "Run `runtree docs --section <name>` to read a single section without truncation."
                        }),
                        &[],
                    );
                } else {
                    outln!("Available documentation sections (`runtree docs --section <name>`):");
                    for s in &sections {
                        outln!("  - {s}");
                    }
                }
                return Ok(ExitCode::Ok);
            }
            let Some(body) = render_doc_section(&sec) else {
                let mut err = RuntreeError::new(
                    "SECTION_NOT_FOUND",
                    format!("Documentation section \"{sec}\" not found"),
                    ExitCode::NotFound,
                );
                let hint = if let Some((suggested, note)) = suggest_doc_section(&sec, &sections) {
                    err = err.with_detail("suggestedSection", json!(suggested));
                    if let Some(note) = note {
                        format!(
                            "{note} Run `runtree docs --section {suggested}`. Available sections: {}",
                            sections.join(", ")
                        )
                    } else {
                        format!(
                            "Did you mean `{suggested}`? Run `runtree docs --section {suggested}`. Available sections: {}",
                            sections.join(", ")
                        )
                    }
                } else {
                    format!("Available sections: {}", sections.join(", "))
                };
                return Err(err.with_hint(hint));
            };
            if g_json {
                print_json_ok(
                    json!({
                        "version": VERSION,
                        "section": sec.to_ascii_lowercase(),
                        "docs": body,
                    }),
                    &[],
                );
            } else {
                return write_document(&format!("{body}\n"));
            }
            return Ok(ExitCode::Ok);
        }
        Some(Commands::Docs {
            schema,
            compact,
            props,
            fields_only,
            field,
            def,
            ..
        }) if schema || props || fields_only || field.is_some() || def.is_some() => {
            let text = render_schema_output(
                def.as_deref(),
                compact,
                props,
                field.as_deref(),
                fields_only,
                g_json,
            )?;
            return write_document(&format!("{text}\n"));
        }
        Some(Commands::Schema) => {
            let text = render_schema_output(None, false, false, None, false, false)?;
            return write_document(&format!("{text}\n"));
        }
        Some(Commands::Docs { .. }) => {
            if g_json {
                print_json_ok(
                    json!({ "version": VERSION, "docs": render_built_in_docs() }),
                    &[],
                );
            } else {
                return write_document(render_built_in_docs());
            }
            return Ok(ExitCode::Ok);
        }
        Some(Commands::Completion { shell }) => {
            let mut cmd = Cli::with_selectors();
            let mut buf = Vec::new();
            generate(shell, &mut cmd, "runtree", &mut buf);
            let _ = output::write_stdout(&String::from_utf8_lossy(&buf));
            return Ok(ExitCode::Ok);
        }
        Some(Commands::Daemon { action }) => {
            return handle_daemon_cmd(action, g_json, g_quiet).await;
        }
        _ => {}
    }

    let ctx = discover_repo_context(&cwd)?;
    // Resolve the target before discovering configuration sources.
    // Keep ctx.current_worktree as the actual caller (e.g. for wt rm/gc guards).
    let wt = resolve_worktree(&ctx, g_wt)?;
    let wt_path = PathBuf::from(&wt.path);
    let repo_root = PathBuf::from(&ctx.repo_root);
    let commands = || {
        CommandContext::new(
            &cwd,
            g_wt.map(|_| wt_path.as_path()),
            cli.state_dir.as_deref(),
            g_cfg,
        )
    };

    match cli.command {
        None => {
            if !io::stdout().is_terminal() || g_json || cli.text {
                return handle_status_cmd(
                    &ctx,
                    g_cfg,
                    g_wt.map(|_| wt.path.as_str()),
                    g_env,
                    false,
                    false,
                    false,
                    None,
                    g_json,
                )
                .await;
            }
            // Zero-config bare `runtree` in a TTY: offer interactive `init` wizard if no config exists yet!
            if g_cfg.is_none()
                && !ConfigPaths::discover(&wt_path, &repo_root)?
                    .personal
                    .is_file()
                && !ctx
                    .worktrees
                    .iter()
                    .any(|w| find_config_file(Path::new(&w.path)).is_some())
                && io::stdin().is_terminal()
            {
                let mut ctx = ctx;
                ctx.current_worktree_path = wt.path.clone();
                ctx.current_worktree = wt;
                return init::run(&ctx, &commands(), &init::InitArgs::default(), false).await;
            }

            run_tui(
                ctx,
                g_cfg.map(Path::to_path_buf),
                TuiLaunchOptions {
                    initial_worktree_path: g_wt.map(|_| wt.path),
                    initial_env_name: g_env.map(str::to_string),
                    initial_service_id: None,
                },
            )
            .await?;
            Ok(ExitCode::Ok)
        }
        Some(Commands::Init(args)) => {
            let mut ctx = ctx;
            ctx.current_worktree_path = wt.path.clone();
            ctx.current_worktree = wt;
            init::run(&ctx, &commands(), &args, g_json).await
        }
        Some(Commands::Prompt {
            kind,
            service,
            copy,
        }) => {
            handle_prompt_cmd(
                &ctx,
                &commands(),
                &kind,
                service.as_deref(),
                &wt,
                g_env,
                g_id.as_deref(),
                copy,
                g_json,
            )
            .await
        }
        Some(Commands::Doctor { services, compact }) => {
            handle_doctor_cmd(&ctx, &commands(), &wt, g_env, services, compact, g_json).await
        }
        Some(Commands::Explain {
            services,
            compact,
            verbose,
        }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let catalog = runtree_core::composition::catalog(&loaded.config);
            let request =
                target::composition_request(&catalog, g_env, services, cli.selectors.select)?;
            let plan = catalog.compose(&request)?;
            let id = runtree_core::composition::run_id(&ctx.repo_root, &wt.path, &plan.key());
            if should_emit_json(g_json) {
                if compact {
                    let mut services_map = serde_json::Map::new();
                    for svc_id in &plan.startup_order {
                        let s = &plan.services[svc_id];
                        let env = plan.environment(&loaded.config.services, svc_id);
                        let mut entry = serde_json::Map::new();
                        entry.insert("environment".into(), json!(plan.selections[svc_id]));
                        entry.insert("ownership".into(), json!(s.ownership));
                        entry.insert("scope".into(), json!(s.scope));
                        if let Some(url) = plan.resolved_endpoint(svc_id).or(env.url.as_deref()) {
                            entry.insert("url".into(), json!(url));
                        }
                        if s.reuse_external_declared {
                            entry.insert("reuseExternalDeclared".into(), json!(true));
                        }
                        if !s.waits_for.is_empty() {
                            entry.insert("waitsFor".into(), json!(s.waits_for));
                        }
                        if !s.requires.is_empty() {
                            entry.insert("requires".into(), json!(s.requires));
                        }
                        if !s.reads_from.is_empty() {
                            entry.insert("readsFrom".into(), json!(s.reads_from));
                        }
                        if !s.optional_reads.is_empty() {
                            entry.insert("optionalReads".into(), json!(s.optional_reads));
                        }
                        if !s.export_inputs.is_empty() {
                            entry.insert("exportInputs".into(), json!(s.export_inputs));
                        }
                        let reads_contexts: BTreeSet<&str> = s
                            .context_reads
                            .keys()
                            .filter_map(|r| r.split('.').nth(1))
                            .collect();
                        if !reads_contexts.is_empty() {
                            entry.insert("readsContexts".into(), json!(reads_contexts));
                        }
                        if !s.task_requires.is_empty() {
                            entry.insert("taskRequires".into(), json!(s.task_requires));
                        }
                        let binds: BTreeMap<&str, &str> = env
                            .bind
                            .iter()
                            .filter_map(|(k, v)| Some((k.as_str(), v.as_deref()?)))
                            .collect();
                        if !binds.is_empty() {
                            entry.insert("binds".into(), json!(binds));
                        }
                        for (phase, tasks) in task_phases(env) {
                            if !tasks.is_empty() {
                                entry.insert(phase.into(), json!(tasks));
                            }
                        }
                        if catalog.protected(env) {
                            entry.insert("protected".into(), json!(true));
                        }
                        services_map.insert(svc_id.clone(), serde_json::Value::Object(entry));
                    }
                    let mut payload = json!({
                        "compact": true,
                        "id": id,
                        "worktree": wt.slug,
                        "selections": plan.selections,
                        "services": services_map,
                        "startupOrder": plan.startup_order,
                        "launchWaves": plan.launch_waves(),
                        "confirmRequired": !plan.protected.is_empty(),
                    });
                    if let Some(preset) = &plan.preset {
                        payload["preset"] = json!(preset);
                    }
                    if !plan.contexts.is_empty() {
                        payload["contexts"] = json!(plan.contexts);
                    }
                    if plan.services.values().any(|s| !s.export_inputs.is_empty()) {
                        payload["valueOrder"] = json!(plan.value_order);
                    }
                    let prep = plan.preparation(&loaded.config);
                    if !prep.is_empty() {
                        payload["prepare"] = json!(prep);
                    }
                    let prereq_count = runtree_core::composition::applicable_prerequisite_count(
                        &loaded.config,
                        &plan,
                    );
                    if prereq_count > 0 {
                        payload["prerequisitesCount"] = json!(prereq_count);
                    }
                    let verify_count =
                        runtree_core::composition::applicable_verify_count(&loaded.config, &plan);
                    if verify_count > 0 {
                        payload["verifyCount"] = json!(verify_count);
                    }
                    if !plan.protected.is_empty() {
                        payload["protected"] = json!(plan.protected);
                    }
                    if !loaded.user_config_warnings.is_empty() {
                        payload["userConfigWarnings"] = json!(loaded.user_config_warnings);
                    }
                    print_json_ok(payload, &[]);
                } else {
                    let prereq_count = runtree_core::composition::applicable_prerequisite_count(
                        &loaded.config,
                        &plan,
                    );
                    let verify_count =
                        runtree_core::composition::applicable_verify_count(&loaded.config, &plan);
                    let mut payload = json!({
                        "id": id, "worktree": wt.slug, "preset": plan.preset,
                        "selections": plan.selections, "services": plan.services,
                        "startupOrder": plan.startup_order, "launchWaves": plan.launch_waves(),
                        "valueOrder": plan.value_order,
                        "prepare": task_preview(&loaded.config,&plan.preparation(&loaded.config)),
                        "prerequisitesCount": prereq_count,
                        "verifyCount": verify_count,
                        "confirmRequired": !plan.protected.is_empty(), "protected": plan.protected,
                        "userConfigWarnings": loaded.user_config_warnings,
                    });
                    if !plan.contexts.is_empty() {
                        payload["contexts"] = json!(plan.contexts);
                    }
                    for (id, name) in &plan.selections {
                        let env = plan.environment(&loaded.config.services, id);
                        payload["services"][id]["environment"] = json!(name);
                        for (phase, tasks) in task_phases(env) {
                            if !tasks.is_empty() {
                                let ids = tasks.iter().map(String::as_str).collect::<Vec<_>>();
                                payload["services"][id][phase] =
                                    json!(task_preview(&loaded.config, &ids));
                            }
                        }
                    }
                    print_json_ok(payload, &[]);
                }
            } else if !g_quiet {
                output::print_explanation(&wt.slug, &id, &loaded.config, &plan, verbose);
                for id in &plan.startup_order {
                    let env = plan.environment(&loaded.config.services, id);
                    for (phase, tasks) in task_phases(env) {
                        for task in tasks {
                            let t = &loaded.config.tasks[task];
                            let watch = if t.watch.is_some() { ", watch" } else { "" };
                            let interval = t
                                .interval
                                .as_ref()
                                .map(|value| format!(", every {value}"))
                                .unwrap_or_default();
                            let scope = format!("{:?}", t.scope).to_lowercase();
                            outln!("{id} {phase}: {task} ({scope}{watch}{interval})");
                        }
                    }
                }
                let prereq_count =
                    runtree_core::composition::applicable_prerequisite_count(&loaded.config, &plan);
                if prereq_count > 0 {
                    let select_flags = plan
                        .selections
                        .iter()
                        .map(|(k, v)| format!("--select {k}={v}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    outln!(
                        "Checks (prerequisites): {prereq_count} configured — run `runtree doctor --services {select_flags}`"
                    );
                }
                let verify_count =
                    runtree_core::composition::applicable_verify_count(&loaded.config, &plan);
                if verify_count > 0 {
                    outln!(
                        "Checks (verify): {verify_count} configured — runs after startup readiness (or via `runtree verify --id {id}`)"
                    );
                }
                for warning in loaded.user_config_warnings {
                    output::err_outln!("Warning: {warning}");
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Inspect { action, compact }) => {
            if let Some(InspectAction::Config {
                paths: true,
                compact: sub_compact,
                ..
            }) = &action
            {
                return init::inspect_paths(
                    &wt_path,
                    &repo_root,
                    g_cfg,
                    g_json,
                    g_quiet,
                    compact || *sub_compact,
                );
            }
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            match action {
                Some(InspectAction::Config {
                    paths: _,
                    service,
                    env,
                    compact: sub_compact,
                }) => {
                    let compact = compact || sub_compact;
                    let effective =
                        loaded.effective_config_view(service.as_deref(), env.as_deref())?;
                    let layers = loaded.layer_paths();
                    if should_emit_json(g_json) {
                        let scope = match (service.as_deref(), env.as_deref()) {
                            (Some(_), Some(_)) => "environment",
                            (Some(_), None) => "service",
                            _ => "config",
                        };
                        let mut payload = json!({
                            "mode": "config",
                            "scope": scope,
                            "layers": layers,
                            "sources": loaded.selection.paths.report(Some(&loaded.selection)),
                            "config": effective,
                        });
                        if compact {
                            payload["compact"] = json!(true);
                        }
                        if !loaded.user_config_warnings.is_empty() {
                            payload["userConfigWarnings"] = json!(loaded.user_config_warnings);
                        }
                        if let Some(svc) = &service {
                            payload["service"] = json!(svc);
                        }
                        if let Some(env_name) = &env {
                            payload["environment"] = json!(env_name);
                        }
                        print_json_ok(payload, &[]);
                    } else if !g_quiet {
                        for warning in &loaded.user_config_warnings {
                            output::err_outln!("Warning: {warning}");
                        }
                        output::writeln_stdout(&format!(
                            "# Effective configuration (layers: {})",
                            layers.join(" -> ")
                        ));
                        let yaml =
                            loaded.effective_config_yaml(service.as_deref(), env.as_deref())?;
                        output::write_stdout(&yaml);
                    }
                }
                Some(InspectAction::Diff {
                    left,
                    right,
                    preset_left,
                    preset_right,
                    service,
                    all,
                    configured,
                    allow_missing_env,
                    compact: sub_compact,
                }) => {
                    let compact = compact || sub_compact;
                    let catalog = runtree_core::composition::catalog(&loaded.config);
                    let build_req = |pairs: Vec<String>,
                                     preset: Option<String>,
                                     side: &str|
                     -> RuntreeResult<runtree_core::composition::Request> {
                        if let Some(name) = preset {
                            Ok(runtree_core::composition::Request::Preset(name))
                        } else if !pairs.is_empty() {
                            runtree_core::composition::Request::explicit(
                                pairs.iter().map(String::as_str),
                            )
                        } else {
                            Err(RuntreeError::new(
                                "INVALID_SELECTION",
                                format!("Missing {side} selection for `runtree inspect diff`"),
                                ExitCode::InvalidArgs,
                            )
                            .with_hint(
                                "Specify both sides: `runtree inspect diff <A_PAIRS...> --vs <B_PAIRS...> --text` (or `--preset-left` / `--preset-right`).",
                            ))
                        }
                    };
                    let left_req = build_req(left, preset_left, "left")?;
                    let right_req = build_req(right, preset_right, "right")?;
                    let left_plan = catalog.compose(&left_req)?;
                    let right_plan = catalog.compose(&right_req)?;

                    let wt_setup_preview = if loaded.config.worktree.auto_hydrate {
                        Some(hydrate_worktree(
                            &ctx,
                            &loaded.config,
                            Some(&loaded.config_path),
                            &wt,
                            &HydrateOptions {
                                force: false,
                                only: None,
                                dry_run: true,
                                progress: Default::default(),
                                allow_main: false,
                                from_example: false,
                            },
                        )?)
                        .filter(|r| r.status != "skipped-main")
                    } else {
                        None
                    };

                    let resolve_side =
                        |plan: &runtree_core::composition::Composition,
                         env_cmd_values: BTreeMap<String, BTreeMap<String, String>>,
                         missing_env_cmds: Vec<String>|
                         -> RuntreeResult<(
                            ResolvedDeployment,
                            runtree_core::resolver::EnvironmentTrace,
                        )> {
                            let key = plan.key();
                            let mut preview = EnvFilePreview {
                                setup: wt_setup_preview.as_ref(),
                                ..Default::default()
                            };
                            let inputs = ResolveOptions {
                                allow_missing_required_env: allow_missing_env,
                                env_command_values: env_cmd_values,
                                missing_env_commands: missing_env_cmds,
                                ..Default::default()
                            };
                            let mut trace = runtree_core::resolver::EnvironmentTrace::default();
                            let resolved = runtree_core::resolver::resolve_inputs(
                                &loaded.config,
                                &wt,
                                &key,
                                &ctx.repo_root,
                                &inputs,
                                Some(&mut preview),
                                Some(&mut trace),
                            )?;
                            if !configured {
                                for s in &resolved.services {
                                    for (k, ov) in &s.launch_overrides {
                                        let prop = match ov.source.as_str() {
                                            "route.bindHost" => "bindHost",
                                            "route.hostVar" => "hostname",
                                            _ => "port",
                                        };
                                        trace.planned_route_override(&s.id, k, prop);
                                    }
                                }
                            }
                            Ok((resolved, trace))
                        };

                    let (l_cmd_vals, l_cmd_missing) = eval_env_commands_cli(
                        &loaded.config,
                        &ctx.repo_root,
                        &wt,
                        &left_plan.key(),
                        false,
                        allow_missing_env,
                    )
                    .await?;
                    let (r_cmd_vals, r_cmd_missing) = eval_env_commands_cli(
                        &loaded.config,
                        &ctx.repo_root,
                        &wt,
                        &right_plan.key(),
                        false,
                        allow_missing_env,
                    )
                    .await?;
                    let (l_resolved, l_trace) =
                        resolve_side(&left_plan, l_cmd_vals, l_cmd_missing)?;
                    let (r_resolved, r_trace) =
                        resolve_side(&right_plan, r_cmd_vals, r_cmd_missing)?;

                    let include_unchanged_vals = all || (should_emit_json(g_json) && !compact);
                    let diff = runtree_core::diff::compare_resolutions(
                        &runtree_core::diff::DiffSide {
                            plan: &left_plan,
                            resolved: &l_resolved,
                            trace: &l_trace,
                        },
                        &runtree_core::diff::DiffSide {
                            plan: &right_plan,
                            resolved: &r_resolved,
                            trace: &r_trace,
                        },
                        &loaded.config,
                        service.as_deref(),
                        configured,
                        include_unchanged_vals,
                    )?;
                    if should_emit_json(g_json) {
                        let mut payload = json!(diff);
                        payload["mode"] = json!("diff");
                        if compact {
                            payload["compact"] = json!(true);
                        }
                        print_json_ok(payload, &[]);
                    } else if !g_quiet {
                        output::print_selection_diff(&diff, all);
                    }
                }
                None | Some(InspectAction::Design { .. }) => {
                    let compact =
                        compact || matches!(action, Some(InspectAction::Design { compact: true }));
                    let report = runtree_core::inspect::inspect_design(&loaded.config);
                    if should_emit_json(g_json) {
                        if compact {
                            let mut coverage = json!({
                                "serviceCount": report.coverage.service_count,
                                "environmentCount": report.coverage.environment_count,
                                "presetCount": report.coverage.preset_count,
                                "exhaustive": report.coverage.exhaustive,
                                "bounded": report.coverage.bounded,
                                "validCompositions": report.coverage.valid_compositions,
                                "protectedCompositions": report.coverage.protected_compositions,
                                "representativeCommands": report
                                    .coverage
                                    .representative_compositions
                                    .iter()
                                    .map(|r| r.command.as_str())
                                    .collect::<Vec<_>>(),
                            });
                            if report.coverage.process_free_compositions > 0 {
                                coverage["processRunningCompositions"] =
                                    json!(report.coverage.process_running_compositions);
                                coverage["processFreeCompositions"] =
                                    json!(report.coverage.process_free_compositions);
                            }
                            if let Some(space) = report.coverage.search_space {
                                coverage["searchSpace"] = json!(space);
                            }
                            if !report.coverage.unreachable_environments.is_empty() {
                                coverage["unreachableEnvironments"] =
                                    json!(report.coverage.unreachable_environments);
                            }
                            let mut payload = json!({
                                "compact": true,
                                "mode": "design",
                                "project": report.project,
                                "coverage": coverage,
                            });
                            if !report.observations.is_empty() {
                                payload["observations"] = json!(report.observations);
                            }
                            if !report.contexts.is_empty() {
                                let ctx_summary: BTreeMap<_, _> = report
                                    .contexts
                                    .iter()
                                    .map(|(id, c)| {
                                        let recs: BTreeMap<_, _> = c
                                            .records
                                            .iter()
                                            .map(|(r, d)| {
                                                (
                                                    r.as_str(),
                                                    json!({
                                                        "confirm": d.confirm,
                                                        "boundBy": d.bound_by,
                                                        "mixedProtection": d.mixed_protection,
                                                    }),
                                                )
                                            })
                                            .collect();
                                        let mut ctx_obj = json!({
                                            "records": recs,
                                            "readers": c.readers,
                                        });
                                        if !c.unbound_siblings.is_empty() {
                                            ctx_obj["unboundSiblings"] = json!(c.unbound_siblings);
                                        }
                                        if !c.consumers_only.is_empty() {
                                            ctx_obj["consumersOnly"] = json!(c.consumers_only);
                                        }
                                        (id.as_str(), ctx_obj)
                                    })
                                    .collect();
                                payload["contexts"] = json!(ctx_summary);
                            }
                            if !report.deferred_issues.is_empty() {
                                payload["deferredIssues"] = json!(report.deferred_issues);
                            }
                            print_json_ok(payload, &[]);
                        } else {
                            let mut payload = json!(report);
                            payload["mode"] = json!("design");
                            print_json_ok(payload, &[]);
                        }
                    } else if !g_quiet {
                        output::print_design_inspection(&report);
                    }
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Start {
            services,
            interactive,
            save_preset,
            dry_run,
            configured,
            allow_missing_env,
            compact,
            no_reuse,
            mut yes,
            no_wait,
            no_tasks,
            no_setup,
            no_verify,
            proxy,
            foreground,
            env_passthrough,
            refresh_env,
        }) => {
            if allow_missing_env && !dry_run {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    "`--allow-missing-env` can only be used together with `--dry-run`.",
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Pass `--dry-run --allow-missing-env` to preview an environment's structure without local secrets.",
                ));
            }
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let catalog = runtree_core::composition::catalog(&loaded.config);
            let supplied =
                g_env.is_some() || !services.is_empty() || !cli.selectors.select.is_empty();
            let request =
                target::composition_request(&catalog, g_env, services, cli.selectors.select)?;
            let commands = commands();
            let prefix = commands.for_worktree(&wt_path);
            let launch_flags = || {
                let mut flags = String::new();
                for (enabled, flag) in [
                    (no_reuse, " --no-external-reuse"),
                    (no_setup, " --no-setup"),
                    (no_tasks, " --no-tasks"),
                    (no_wait, " --no-wait"),
                    (no_verify, " --no-verify"),
                    (proxy, " --proxy"),
                    (refresh_env, " --refresh-env"),
                ] {
                    if enabled {
                        flags.push_str(flag);
                    }
                }
                for key in env_passthrough.iter().filter(|key| is_valid_env_key(key)) {
                    flags.push_str(&format!(" --env-passthrough {}", shell_arg(key)));
                }
                flags
            };
            let plan = if interactive {
                let mut flags = launch_flags();
                for (enabled, flag) in [
                    (dry_run, " --dry-run"),
                    (allow_missing_env, " --allow-missing-env"),
                    (configured, " --configured"),
                    (foreground, " --foreground"),
                    (yes, " --yes"),
                ] {
                    if enabled {
                        flags.push_str(flag);
                    }
                }
                if let Some(name) = &save_preset {
                    flags.push_str(&format!(" --save-preset {}", shell_arg(name)));
                }
                let Some(plan) = runtree_tui::composer::interactive(
                    &loaded.config,
                    &repo_root,
                    &wt.slug,
                    supplied.then_some(request),
                    runtree_tui::composer::StartCommand {
                        prefix: commands.prefix.clone(),
                        flags,
                        dry_run,
                    },
                    yes,
                )?
                else {
                    if should_emit_json(g_json) {
                        let mut payload = json!({"cancelled": true});
                        if compact {
                            payload["compact"] = json!(true);
                        }
                        print_json_ok(payload, &[]);
                    }
                    return Ok(ExitCode::Ok);
                };
                if !dry_run && !yes && !plan.protected.is_empty() {
                    // The editor only returns protected live selections after confirmation.
                    yes = true;
                }
                plan
            } else {
                catalog.compose(&request)?
            };
            let env = plan.key();

            let selection = env.replace(',', " ");
            // Confirm before setup can change files.
            let env_requires_confirm = !plan.protected.is_empty();
            if !dry_run && env_requires_confirm && !yes {
                return Err(RuntreeError::new(
                    "CONFIRMATION_REQUIRED",
                    format!("Selection \"{env}\" requires confirmation."),
                    ExitCode::ConfirmationRequired,
                )
                .with_detail("protected", json!(plan.protected))
                .with_hint(format!(
                    "If authorized, run `{prefix} start {selection} --yes`."
                )));
            }

            if let Some(name) = save_preset {
                runtree_core::config::save_personal_preset(
                    &repo_root,
                    &loaded.config,
                    &name,
                    &plan,
                )?;
            }
            // BEFORE `resolve_deployment` so freshly copied `.env` files and updated dependencies are ready immediately.
            let wt_setup_result = if !no_setup && loaded.config.worktree.auto_hydrate {
                Some(hydrate_worktree(
                    &ctx,
                    &loaded.config,
                    Some(&loaded.config_path),
                    &wt,
                    &HydrateOptions {
                        force: false,
                        only: None,
                        dry_run,
                        progress: output::stderr_progress_sink(
                            !dry_run && !should_emit_json(g_json) && !g_quiet,
                        ),
                        allow_main: false,
                        from_example: false,
                    },
                )?)
                .filter(|r| r.status != "skipped-main")
            } else {
                if !dry_run && !wt.is_main {
                    register_worktree_metadata(
                        &ctx,
                        &loaded.config,
                        Some(&loaded.config_path),
                        &wt,
                    );
                }
                None
            };

            let preparation = if no_tasks {
                vec![]
            } else {
                plan.preparation(&loaded.config)
            };
            if !dry_run {
                runtree_daemon::orchestrator::preflight_start_fixed_ports(
                    &ctx,
                    &loaded.config,
                    &wt,
                    &plan,
                    no_reuse,
                )
                .await?;
            }
            let prepared = if !dry_run && !no_tasks {
                runtree_daemon::orchestrator::prepare_with_progress(
                    &ctx,
                    &loaded.config,
                    &wt,
                    &plan,
                    true,
                    |id, status| {
                        if !should_emit_json(g_json)
                            && !g_quiet
                            && matches!(status, "checking" | "running")
                        {
                            output::err_outln!("  {status} task {id}");
                        }
                    },
                )
                .await?
            } else {
                Default::default()
            };
            if dry_run {
                let (env_cmd_values, missing_env_cmds) = eval_env_commands_cli(
                    &loaded.config,
                    &ctx.repo_root,
                    &wt,
                    &env,
                    refresh_env,
                    allow_missing_env,
                )
                .await?;

                // Use one daemon sample for reuse decisions and live port interpolation.
                let mut preview_client = DaemonClient::try_connect().await?;
                let (d_panes, d_routes) = match &mut preview_client {
                    Some(c) => (c.list_panes().await?, c.list_routes().await?),
                    None => (vec![], vec![]),
                };
                let (allocated_ports, allocated_named_ports) = extract_live_allocated_ports(
                    &loaded.config,
                    &ctx.repo_root,
                    &wt.path,
                    &env,
                    &d_panes,
                    &d_routes,
                );
                let mut preview = EnvFilePreview {
                    preparation_pending: !preparation.is_empty(),
                    setup: wt_setup_result.as_ref(),
                    ..Default::default()
                };
                let mut inputs = ResolveOptions {
                    proxy_override: if proxy { Some(true) } else { None },
                    allocated_ports,
                    allocated_named_ports,
                    allow_missing_required_env: allow_missing_env,
                    env_command_values: env_cmd_values,
                    missing_env_commands: missing_env_cmds,
                    env_passthrough: env_passthrough.clone(),
                    ..Default::default()
                };
                let mut dry_trace = Some(runtree_core::resolver::EnvironmentTrace::default());
                let resolution = runtree_core::resolver::resolve_inputs(
                    &loaded.config,
                    &wt,
                    &env,
                    &ctx.repo_root,
                    &inputs,
                    Some(&mut preview),
                    dry_trace.as_mut(),
                );
                let validation_status = if !preview.missing.is_empty() {
                    Some("missing")
                } else if !preview.unverified.is_empty() {
                    Some("unverified")
                } else if !preview.pending.is_empty() {
                    Some("deferred")
                } else {
                    None
                };
                let validation = validation_status.map(|status| {
                    json!({
                        "status": status,
                        "pendingEnvFiles": preview.pending,
                        "unverifiedEnvFiles": preview.unverified,
                        "missingEnvFiles": preview.missing,
                    })
                });
                let resolved = resolution.map_err(|mut err| {
                    if let Some(ref validation) = validation {
                        err = err.with_detail("validation", validation.clone());
                        if let Some(setup) = &wt_setup_result {
                            err = err.with_detail("worktreeSetup", json!(setup));
                        }
                        if !preview.unverified.is_empty() {
                            err = err.with_hint(format!(
                                "Setup is pending; its outputs cannot be verified in a dry run. Run `{prefix} wt setup {selection}` and retry, or preview with `--dry-run --allow-missing-env`."
                            ));
                        }
                    }
                    err
                })?;

                // Lightweight non-spawning detection so dry-run flags services that would be reused
                let existing_dep =
                    RuntimeSnapshot::capture(&loaded.config, &ctx.repo_root, &d_panes, &d_routes)
                        .evaluate(&resolved);
                let resolved = if !no_reuse
                    && existing_dep
                        .services
                        .iter()
                        .any(|s| s.origin == ServiceOrigin::External)
                {
                    RuntimeSnapshot::external_ports(&resolved, &existing_dep, &mut inputs, |_| {
                        true
                    })?;
                    runtree_core::resolver::resolve_inputs(
                        &loaded.config,
                        &wt,
                        &env,
                        &ctx.repo_root,
                        &inputs,
                        Some(&mut preview),
                        dry_trace.as_mut(),
                    )?
                } else {
                    resolved
                };
                if let Some(client) = &mut preview_client {
                    check_managed_reuse(client, &resolved, &existing_dep, &env_passthrough).await?;
                }
                let reusable = |id: &str| {
                    existing_dep.services.iter().find(|st| {
                        st.id == id
                            && (!no_reuse || st.origin == ServiceOrigin::Runtree)
                            && matches!(
                                st.state,
                                ServiceState::Running
                                    | ServiceState::Unhealthy
                                    | ServiceState::External
                            )
                    })
                };

                if let Some(trace) = dry_trace.as_mut()
                    && !configured
                {
                    for s in &resolved.services {
                        let is_ext =
                            reusable(&s.id).is_some_and(|r| r.origin == ServiceOrigin::External);
                        if !is_ext {
                            for (k, ov) in &s.launch_overrides {
                                let prop = match ov.source.as_str() {
                                    "route.bindHost" => "bindHost",
                                    "route.hostVar" => "hostname",
                                    _ => "port",
                                };
                                trace.planned_route_override(&s.id, k, prop);
                            }
                        }
                    }
                }
                let mut detect_warnings = resolved.detect_warnings.clone();
                let dry_run_hasher = runtree_protocol::EphemeralHasher::new();
                let redacted_services: serde_json::Map<String, serde_json::Value> = resolved
                    .services
                    .iter()
                    .map(|s| {
                        let reuse = reusable(&s.id);
                        let would_reuse = reuse.map(|st| {
                            if st.origin == ServiceOrigin::External && st.port.is_none() {
                                let expected_port = s.detect.as_ref().and_then(|d| d.port).or_else(|| {
                                    s.ready
                                        .as_ref()
                                        .and_then(|r| r.tcp.as_deref())
                                        .and_then(runtree_core::process_probe::parse_tcp_port)
                                });
                                if let Some(ep) = expected_port {
                                    detect_warnings.push(format!(
                                        "Service \"{}\" matched external PID {:?} which is not listening on declared port {ep}.",
                                        s.id, st.pid
                                    ));
                                }
                            }
                            if compact {
                                return json!(true);
                            }
                            let note = if st.origin == ServiceOrigin::External {
                                format!(
                                    "External process detected (PID {:?}, port {:?}); configured command will NOT be executed during start (pass --no-external-reuse to force).",
                                    st.pid, st.port
                                )
                            } else {
                                "Already running in runtree; will be reused.".to_string()
                            };
                            json!({
                                "origin": st.origin,
                                "state": st.state,
                                "pid": st.pid,
                                "port": st.port,
                                "note": note,
                            })
                        });
                        let ownership = if s.endpoint.is_some() {
                            "remote"
                        } else if !s.managed {
                            "configuration"
                        } else if reuse.is_some_and(|r| r.origin == ServiceOrigin::External) {
                            "external"
                        } else {
                            ServiceOrigin::Runtree.ownership(s.scope)
                        };
                        let route = s.route.as_ref();
                        let url = s.endpoint.as_deref().or_else(|| route.map(|r| r.url.as_str()))
                            .map(|url| resolved.sensitive.redact_http_target(url));
                        let port = reuse.and_then(|r| r.port)
                            .or_else(|| route.and_then(|r| r.allocated_port.or(r.app_port)))
                            .or_else(|| s.single_named_port());
                        // Auto ports stay null until the selected run has an allocation.
                        let mut ports = s.named_ports.clone();
                        for (name, port) in &s.allocated_ports {
                            ports.insert(name.clone(), Some(*port));
                        }
                        let is_external = reuse.is_some_and(|r| r.origin == ServiceOrigin::External);
                        let mut preview_env = s.env.clone();
                        let mut launch_overrides_json = serde_json::Map::new();
                        if !is_external {
                            for (k, ov) in &s.launch_overrides {
                                let eff = resolved.sensitive.redact(&ov.effective);
                                let cfg_val = ov.configured.as_ref().map(|v| {
                                    if s.tainted_env_keys.contains(k) && !v.trim().is_empty() {
                                        runtree_protocol::REDACTED.to_string()
                                    } else {
                                        resolved.sensitive.redact(v)
                                    }
                                });
                                let mut entry = json!({
                                    "effective": eff,
                                    "source": ov.source,
                                    "provisional": ov.provisional,
                                });
                                if let Some(cv) = cfg_val {
                                    entry["configured"] = json!(cv);
                                }
                                launch_overrides_json.insert(k.clone(), entry);
                                if !configured {
                                    preview_env.insert(k.clone(), ov.effective.clone());
                                }
                            }
                        }
                        let origin_url = s
                            .origin_url()
                            .map(|origin| resolved.sensitive.redact_http_target(&origin))
                            .or_else(|| url.clone());
                        let mut row = if compact {
                            let mut obj = output::compact_service_fields(
                                port,
                                &ports,
                                url.as_deref(),
                                origin_url.as_deref(),
                                reuse.and_then(|r| r.pid),
                            );
                            obj.insert("environment".into(), json!(s.environment));
                            obj.insert("ownership".into(), json!(ownership));
                            obj.insert("scope".into(), json!(s.scope));
                            if let Some(wr) = would_reuse {
                                obj.insert("wouldReuse".into(), wr);
                            }
                            if !launch_overrides_json.is_empty() && !configured {
                                let keys: Vec<&String> = launch_overrides_json.keys().collect();
                                obj.insert("launchOverrides".into(), json!(keys));
                            }
                            if !s.runtime_notes.is_empty() {
                                obj.insert("runtimeNotes".into(), json!(s.runtime_notes));
                            }
                            if !s.missing_env_files.is_empty() {
                                obj.insert("missingEnvFiles".into(), json!(s.missing_env_files));
                            }
                            serde_json::Value::Object(obj)
                        } else {
                            let effective_tainted =
                                s.effective_tainted_env_keys(configured || is_external);
                            let redacted_env = resolved.sensitive.redact_env(
                                &preview_env,
                                &effective_tainted,
                                false,
                            );
                            let env_sources: BTreeMap<String, String> = dry_trace
                                .as_ref()
                                .map(|trace| {
                                    redacted_env
                                        .keys()
                                        .filter_map(|k| {
                                            trace
                                                .compact_source(&s.id, k, &resolved.sensitive)
                                                .map(|src| (k.clone(), src))
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            let loaded_files: Vec<String> = dry_trace
                                .as_ref()
                                .map(|trace| trace.loaded_files(&s.id).to_vec())
                                .unwrap_or_default();
                            let mut obj = json!({
                                "environment": s.environment,
                                "ownership": ownership,
                                "url": url,
                                "originUrl": origin_url,
                                "port": port,
                                "dir": s.dir,
                                "cwd": s.cwd,
                                "command": resolved.sensitive.redact(&s.command),
                                "effectiveCommand": resolved.sensitive.redact(runner_command(s)),
                                "scope": s.scope,
                                "layout": s.layout,
                                "dependsOn": s.depends_on,
                                "beforeStart": s.before_start,
                                "afterReady": s.after_ready,
                                "route": s.route,
                                "ports": ports,
                                "restart": s.restart,
                                "maxRestarts": s.max_restarts,
                                "wouldReuse": would_reuse,
                                "env": redacted_env,
                                "envSources": env_sources,
                                "runtimeNotes": s.runtime_notes,
                                "missingEnvFiles": s.missing_env_files,
                                "links": resolved.sensitive.redact_links(&s.links),
                            });
                            if !effective_tainted.is_empty() {
                                let digests: BTreeMap<String, String> = effective_tainted
                                    .iter()
                                    .filter_map(|k| {
                                        preview_env
                                            .get(k)
                                            .filter(|v| !v.trim().is_empty())
                                            .map(|v| (k.clone(), dry_run_hasher.digest_hex(v)))
                                    })
                                    .collect();
                                if !digests.is_empty() {
                                    obj["secretDigests"] = json!(digests);
                                }
                            }
                            if !loaded_files.is_empty() {
                                obj["loadedEnvFiles"] = json!(loaded_files);
                            }
                            if !s.exports.is_empty() {
                                let mut exp_map = serde_json::Map::new();
                                for (k, v) in &s.exports {
                                    let mut val = v.clone();
                                    if let Some(taint) = s.export_taint.get(k) {
                                        taint.redact_value(&mut val, &resolved.sensitive);
                                    } else {
                                        resolved.sensitive.redact_json_value(&mut val);
                                    }
                                    exp_map.insert(k.clone(), val);
                                }
                                obj["exports"] = serde_json::Value::Object(exp_map);
                            }
                            if !launch_overrides_json.is_empty() {
                                obj["launchOverrides"] =
                                    serde_json::Value::Object(launch_overrides_json);
                            }
                            obj
                        };
                        if let Some(value) = row.get_mut("runtimeNotes") {
                            resolved.sensitive.redact_json_value(value);
                        }
                        (s.id.clone(), row)
                    })
                    .collect();

                let (val_status, val_validated, val_assumed, val_unverified, mut dry_validation) =
                    build_dry_run_validation(
                        &loaded.config,
                        &plan,
                        &resolved,
                        &preview,
                        wt_setup_result.as_ref(),
                        preview_client.is_some(),
                        compact,
                    );
                resolved.sensitive.redact_json_value(&mut dry_validation);

                if should_emit_json(g_json) {
                    let mut payload = json!({
                        "dryRun": true,
                        "id": resolved.deployment_id,
                        "preset": plan.preset,
                        "selections": plan.selections,
                        "protected": plan.protected,
                        "prepare": task_preview(&loaded.config,&preparation),
                        "worktree": resolved.worktree.slug,
                        "confirmRequired": resolved.confirm,
                        "missingEnvFiles": resolved.missing_env_files,
                        "missingEnvTemplates": resolved.missing_env_templates,
                        "linkWarnings": resolved.link_warnings,
                        "envWarnings": resolved.env_warnings,
                        "detectWarnings": detect_warnings,
                        "configWarnings": resolved.config_warnings,
                        "portabilityWarnings": loaded.portability_warnings,
                        "userConfigWarnings": loaded.user_config_warnings,
                        "services": redacted_services,
                    });
                    if configured {
                        payload["configured"] = json!(true);
                    }
                    if !plan.contexts.is_empty() {
                        payload["contexts"] = json!(plan.contexts);
                    }
                    if !no_tasks {
                        let lifecycle: BTreeSet<_> = resolved
                            .services
                            .iter()
                            .flat_map(|s| s.before_start.iter().chain(&s.after_ready))
                            .map(String::as_str)
                            .collect();
                        if !lifecycle.is_empty() {
                            payload["lifecycleTasks"] = json!(task_preview(
                                &loaded.config,
                                &lifecycle.into_iter().collect::<Vec<_>>()
                            ));
                        }
                    }
                    if ((!compact && allow_missing_env)
                        || !resolved.missing_required_env_files.is_empty()
                        || !resolved.missing_required_env_vars.is_empty()
                        || !resolved.missing_env_commands.is_empty())
                        && let Some(map) = payload.as_object_mut()
                    {
                        map.insert(
                            "missingRequiredEnvFiles".into(),
                            json!(resolved.missing_required_env_files),
                        );
                        map.insert(
                            "missingRequiredEnvVars".into(),
                            json!(resolved.missing_required_env_vars),
                        );
                        if !resolved.missing_env_commands.is_empty() {
                            map.insert(
                                "missingEnvCommands".into(),
                                json!(resolved.missing_env_commands),
                            );
                        }
                    }
                    if compact {
                        payload["compact"] = json!(true);
                        payload
                            .as_object_mut()
                            .unwrap()
                            .retain(|_, value| match value {
                                serde_json::Value::Null => false,
                                serde_json::Value::Array(items) => !items.is_empty(),
                                serde_json::Value::Object(items) => !items.is_empty(),
                                _ => true,
                            });
                        payload["verify"] = json!({"count": resolved.verify.len()});
                        if let Some(setup) = &wt_setup_result {
                            payload["setup"] = output::compact_setup(setup);
                        }
                    } else {
                        payload["env"] = json!(resolved.env_name);
                        payload["startupOrder"] = json!(plan.startup_order);
                        payload["routing"] = json!({
                            "enabled": resolved.routing_enabled, "https": resolved.routing_https,
                            "port": resolved.routing_port, "tld": resolved.routing_tld,
                        });
                        payload["verify"] = json!(resolved.verify.iter().map(|v| json!({
                            "id": v.id, "description": v.description,
                            "http": v.http.as_deref().map(|u| resolved.sensitive.redact_http_target(u)),
                            "method": v.method, "body": v.body.as_deref().map(|b| resolved.sensitive.redact(b)), "status": v.status,
                            "bodyContains": v.body_contains, "bodyNotContains": v.body_not_contains,
                            "json": v.json, "command": v.command.as_deref().map(|c| resolved.sensitive.redact(c)),
                            "shell": v.shell, "timeoutMs": v.timeout_ms,
                        })).collect::<Vec<_>>());
                        resolved.sensitive.redact_json_value(&mut payload["verify"]);
                        payload["links"] = json!(resolved.sensitive.redact_links(&resolved.links));
                        if let Some(setup) = &wt_setup_result {
                            payload["worktreeSetup"] = json!(setup);
                        }
                    }
                    payload["validation"] = dry_validation;
                    let confirm = if resolved.confirm { " --yes" } else { "" };
                    let next_start =
                        format!("{prefix} start {selection}{confirm}{}", launch_flags());
                    print_json_ok(payload, &[next_start]);
                } else if !g_quiet {
                    output::writeln_stdout(&format!(
                        "Dry run for {} ({}) [deployment: {}]",
                        wt.slug, env, resolved.deployment_id
                    ));
                    output::print_contexts(&plan);
                    output::writeln_stdout(&format!(
                        "  Startup order: {}",
                        plan.format_launch_waves()
                    ));
                    let non_proc = plan.non_process_services();
                    if !non_proc.is_empty() {
                        let items: Vec<String> = non_proc
                            .into_iter()
                            .map(|(id, kind)| format!("{id} ({kind})"))
                            .collect();
                        output::writeln_stdout(&format!(
                            "  No process to start: {}",
                            items.join(", ")
                        ));
                    }
                    if let Some(ref setup) = wt_setup_result
                        && (!setup.would_copy.is_empty()
                            || !setup.would_clone.is_empty()
                            || !setup.would_symlink.is_empty())
                    {
                        output::writeln_stdout("  Worktree files to prepare before startup:");
                        if !setup.would_copy.is_empty() {
                            output::writeln_stdout(&format!(
                                "    copy:    {}",
                                setup.would_copy.join(", ")
                            ));
                        }
                        if !setup.would_clone.is_empty() {
                            output::writeln_stdout(&format!(
                                "    clone:   {}",
                                setup.would_clone.join(", ")
                            ));
                        }
                        if !setup.would_symlink.is_empty() {
                            output::writeln_stdout(&format!(
                                "    symlink: {}",
                                setup.would_symlink.join(", ")
                            ));
                        }
                        output::writeln_stdout(
                            "    These files can change which certificates or environment settings services use at startup.",
                        );
                    }
                    output::writeln_stdout(&format!("  Validation coverage ({val_status}):"));
                    if let Some(inputs) = dry_validation.get("inputs").and_then(|v| v.as_object()) {
                        for (label, key) in [
                            ("Checked:   ", "checked"),
                            ("Configured:", "configured"),
                            ("Deferred:  ", "deferred"),
                            ("Unchecked: ", "unchecked"),
                        ] {
                            if let Some(items) = inputs.get(key).and_then(|v| v.as_array())
                                && !items.is_empty()
                            {
                                let joined: Vec<&str> =
                                    items.iter().filter_map(|v| v.as_str()).collect();
                                outln!(
                                    "    {label} {}",
                                    resolved.sensitive.redact(&joined.join("; "))
                                );
                            }
                        }
                    } else {
                        if !val_validated.is_empty() {
                            outln!(
                                "    Validated:  {}",
                                resolved.sensitive.redact(&val_validated.join(", "))
                            );
                        }
                        if !val_assumed.is_empty() {
                            outln!(
                                "    Assumed:    {}",
                                resolved.sensitive.redact(&val_assumed.join("; "))
                            );
                        }
                        if !val_unverified.is_empty() {
                            outln!(
                                "    Unverified: {}",
                                resolved.sensitive.redact(&val_unverified.join("; "))
                            );
                        }
                    }
                    if !preview.pending.is_empty() {
                        outln!(
                            "  validation deferred until setup (previewing main sources): {}",
                            preview
                                .pending
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    if !preview.unverified.is_empty() {
                        outln!(
                            "  unverified until setup: {}",
                            preview
                                .unverified
                                .iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                    }
                    for task in &preparation {
                        output::writeln_stdout(&format!("  would evaluate prepare task `{task}`"));
                    }
                    if !resolved.missing_env_files.is_empty() {
                        outln!(
                            "  missing envFiles (skipped): {}",
                            resolved.missing_env_files.join(", ")
                        );
                    }
                    if !resolved.missing_env_templates.is_empty() {
                        let pairs: Vec<String> = resolved
                            .missing_env_templates
                            .iter()
                            .map(|(dst, tpl)| format!("{dst} (found {tpl})"))
                            .collect();
                        outln!(
                            "  Create missing environment files with `{prefix} wt setup --from-example {selection}`: {}",
                            pairs.join(", ")
                        );
                    }
                    if !resolved.missing_required_env_files.is_empty() {
                        outln!(
                            "  missing required envFiles (tolerated by --allow-missing-env): {}",
                            resolved.missing_required_env_files.join(", ")
                        );
                    }
                    if !resolved.missing_required_env_vars.is_empty() {
                        outln!(
                            "  missing required env vars (tolerated by --allow-missing-env): {}",
                            resolved.missing_required_env_vars.join(", ")
                        );
                    }
                    if !resolved.missing_env_commands.is_empty() {
                        outln!(
                            "  envCommand skipped/failed: {}",
                            resolved.missing_env_commands.join("; ")
                        );
                    }
                    for s in &resolved.services {
                        let url_part = s
                            .endpoint
                            .as_deref()
                            .map(|u| format!(" -> {}", resolved.sensitive.redact_http_target(u)))
                            .or_else(|| {
                                s.route.as_ref().map(|r| {
                                    if r.paths.is_empty() {
                                        format!(" -> {}", r.url)
                                    } else {
                                        format!(" -> {} [{}]", r.url, r.paths.join(", "))
                                    }
                                })
                            })
                            .unwrap_or_default();
                        let header_cmd = if s.endpoint.is_some() {
                            "remote".to_string()
                        } else if !s.managed {
                            "configuration".to_string()
                        } else {
                            format!("`{}`", resolved.sensitive.redact(runner_command(s)))
                        };
                        output::writeln_stdout(&format!(
                            "  - {}={} ({:?}): {}{}",
                            s.id, s.environment, s.scope, header_cmd, url_part
                        ));
                        if let Some(origin) = s.origin_url() {
                            let scrubbed_origin = resolved.sensitive.redact_http_target(&origin);
                            let display_url = s
                                .endpoint
                                .as_deref()
                                .or_else(|| s.route.as_ref().map(|r| r.url.as_str()))
                                .map(|u| resolved.sensitive.redact_http_target(u));
                            if display_url.as_deref() != Some(scrubbed_origin.as_str()) {
                                output::writeln_stdout(&format!(
                                    "      originUrl: {scrubbed_origin}"
                                ));
                            }
                        }
                        if !s.named_ports.is_empty() {
                            let port_list: Vec<String> = s
                                .named_ports
                                .iter()
                                .map(|(name, fixed)| {
                                    let val = s
                                        .allocated_ports
                                        .get(name)
                                        .copied()
                                        .or(*fixed)
                                        .map(|p| p.to_string())
                                        .unwrap_or_else(|| format!("<{}-{name}-port>", s.id));
                                    format!("{name}={val}")
                                })
                                .collect();
                            output::writeln_stdout(&format!(
                                "      ports: {}",
                                port_list.join(", ")
                            ));
                        }
                        if !s.before_start.is_empty() {
                            output::writeln_stdout(&format!(
                                "      beforeStart: [{}]",
                                s.before_start.join(", ")
                            ));
                        }
                        if !s.after_ready.is_empty() {
                            output::writeln_stdout(&format!(
                                "      afterReady:  [{}]",
                                s.after_ready.join(", ")
                            ));
                        }
                        if let Some(st) = reusable(&s.id) {
                            if st.origin == ServiceOrigin::External {
                                output::writeln_stdout(&format!(
                                    "      wouldReuse: external PID {:?} (configured command will NOT run; pass --no-external-reuse to force)",
                                    st.pid
                                ));
                            } else {
                                output::writeln_stdout(
                                    "      wouldReuse: already running in runtree",
                                );
                            }
                        }
                        let is_external =
                            reusable(&s.id).is_some_and(|st| st.origin == ServiceOrigin::External);
                        if !configured && !is_external {
                            for (key, ov) in &s.launch_overrides {
                                let suffix = if ov.provisional {
                                    format!("{}, provisional", ov.source)
                                } else {
                                    ov.source.clone()
                                };
                                match &ov.configured {
                                    Some(prev) => {
                                        let redacted_prev = if s.tainted_env_keys.contains(key)
                                            && !prev.trim().is_empty()
                                        {
                                            runtree_protocol::REDACTED.to_string()
                                        } else {
                                            resolved.sensitive.redact(prev)
                                        };
                                        output::writeln_stdout(&format!(
                                            "      launch override: {key}={redacted_prev} (configured) → {} ({suffix})",
                                            resolved.sensitive.redact(&ov.effective),
                                        ));
                                    }
                                    None => {
                                        output::writeln_stdout(&format!(
                                            "      launch override: {key} → {} ({suffix})",
                                            resolved.sensitive.redact(&ov.effective),
                                        ));
                                    }
                                }
                            }
                        }
                        if !compact {
                            if !s.exports.is_empty() {
                                output::writeln_stdout("      exports:");
                                for (k, v) in &s.exports {
                                    let mut val = v.clone();
                                    if let Some(taint) = s.export_taint.get(k) {
                                        taint.redact_value(&mut val, &resolved.sensitive);
                                    } else {
                                        resolved.sensitive.redact_json_value(&mut val);
                                    }
                                    let rendered = match val {
                                        serde_json::Value::String(s) => s,
                                        other => serde_json::to_string(&other).unwrap_or_default(),
                                    };
                                    output::writeln_stdout(&format!("        {k}={rendered}"));
                                }
                            }
                            if let Some(trace) = dry_trace.as_ref() {
                                let loaded_files = trace.loaded_files(&s.id);
                                if !loaded_files.is_empty() {
                                    output::writeln_stdout(&format!(
                                        "      envFiles loaded: {}",
                                        loaded_files.join(", ")
                                    ));
                                }
                            }
                            if s.managed || !s.env.is_empty() {
                                let mut eff_env = s.env.clone();
                                if !configured && !is_external {
                                    for (k, ov) in &s.launch_overrides {
                                        eff_env.insert(k.clone(), ov.effective.clone());
                                    }
                                }
                                let effective_tainted =
                                    s.effective_tainted_env_keys(configured || is_external);
                                let redacted = resolved.sensitive.redact_env(
                                    &eff_env,
                                    &effective_tainted,
                                    false,
                                );
                                let mut injected_count = 0usize;
                                let mut visible_lines = Vec::new();
                                for (k, v) in &redacted {
                                    if dry_trace.as_ref().is_some_and(|t| t.is_injected(&s.id, k)) {
                                        injected_count += 1;
                                        continue;
                                    }
                                    let src = dry_trace
                                        .as_ref()
                                        .and_then(|t| {
                                            t.compact_source(&s.id, k, &resolved.sensitive)
                                        })
                                        .map(|label| format!("  [{label}]"))
                                        .unwrap_or_default();
                                    visible_lines.push(format!("        {k}={v}{src}"));
                                }
                                if !visible_lines.is_empty() || (s.managed && injected_count > 0) {
                                    let header = if configured {
                                        "      env (configured):"
                                    } else {
                                        "      env (effective):"
                                    };
                                    output::writeln_stdout(header);
                                    for line in visible_lines {
                                        output::writeln_stdout(&line);
                                    }
                                    if injected_count > 0 {
                                        output::writeln_stdout(&format!(
                                            "        (+{injected_count} RUNTREE_* auto-injected vars)"
                                        ));
                                    }
                                }
                            }
                        }
                        for note in &s.runtime_notes {
                            output::writeln_stdout(&format!(
                                "      note: {}",
                                resolved.sensitive.redact(note)
                            ));
                        }
                        if !s.missing_env_files.is_empty() {
                            output::writeln_stdout(&format!(
                                "      missing envFiles: {}",
                                s.missing_env_files.join(", ")
                            ));
                        }
                    }
                    output::writeln_stdout(
                        "  Boundary: shows inputs supplied by runtree; processes, wrapper scripts or host tools may also read unlisted files or defaults at runtime.",
                    );
                    for warn in &resolved.link_warnings {
                        outln!("  warning: {warn}");
                    }
                    for warn in &resolved.env_warnings {
                        outln!("  env warning: {warn}");
                    }
                    for warn in &detect_warnings {
                        outln!("  detect warning: {warn}");
                    }
                    for warn in &resolved.config_warnings {
                        outln!("  config warning: {warn}");
                    }
                    for warn in &loaded.portability_warnings {
                        outln!("  portability warning: {warn}");
                    }
                    for warn in &loaded.user_config_warnings {
                        outln!("  user config warning: {warn}");
                    }
                }
                return Ok(ExitCode::Ok);
            }

            if !should_emit_json(g_json) && !g_quiet {
                for warning in &loaded.user_config_warnings {
                    output::err_outln!("Warning: {warning}");
                }
            }
            let res = match start_deployment(
                &ctx,
                &loaded.config,
                prepared,
                &wt,
                &env,
                &StartOptions {
                    wait_ready: !no_wait,
                    run_tasks: !no_tasks,
                    run_verify: !no_wait && !no_verify,
                    no_reuse,
                    proxy_override: if proxy { Some(true) } else { None },
                    preset: plan.preset.clone(),
                    env_passthrough: env_passthrough.clone(),
                    progress: output::stderr_progress_sink(!should_emit_json(g_json) && !g_quiet),
                    refresh_env,
                },
            )
            .await
            {
                Ok(r) => r,
                Err(mut err) => {
                    if wt.is_main
                        && matches!(
                            err.code.as_str(),
                            "SERVICE_EXITED" | "TASK_FAILED" | "SERVICE_READY_TIMEOUT"
                        )
                        && !runtree_core::worktrees::find_missing_env_template_pairs(
                            &loaded.config,
                            &wt_path,
                        )
                        .is_empty()
                    {
                        let extra = format!(
                            "Review missing environment templates with `{prefix} wt setup --from-example {selection} --dry-run` before retrying."
                        );
                        err.hint = Some(match err.hint {
                            Some(existing) => format!("{existing}\n{extra}"),
                            None => extra,
                        });
                    }
                    return Err(err);
                }
            };

            if foreground {
                return run_foreground_log_stream(
                    &ctx,
                    &loaded.config,
                    &loaded.config_path,
                    &wt,
                    &env,
                    &[],
                    &res,
                    g_quiet,
                )
                .await;
            }

            let mut next_actions: Vec<String> = vec![
                prefix.clone(),
                format!(
                    "{prefix} status --id {} --compact --json",
                    res.deployment_id
                ),
            ];
            for link in res.links.iter().take(3) {
                next_actions.push(format!(
                    "{prefix} open {} --id {}",
                    link.id, res.deployment_id
                ));
            }

            if should_emit_json(g_json) {
                let mut val =
                    lifecycle_json(&res, wt_setup_result.as_ref(), &loaded.config, compact);
                if !loaded.user_config_warnings.is_empty() {
                    val["userConfigWarnings"] = json!(loaded.user_config_warnings);
                }
                if !compact || plan.preset.is_some() {
                    val["preset"] = json!(plan.preset);
                }
                print_json_ok(val, &next_actions);
            } else if !g_quiet {
                outln!(
                    "Started {} ({}) · Services: {} [id: {}]",
                    res.worktree_slug,
                    res.env_name,
                    res.services.len(),
                    res.deployment_id
                );
                if let Some(ref setup) = wt_setup_result {
                    if setup.status == "hydrated" {
                        let clone_note = if !setup.cloned.is_empty() {
                            format!(", {} cloned", setup.cloned.len())
                        } else {
                            String::new()
                        };
                        outln!(
                            "  ✓ worktree setup ({} copied{}, {} symlinked · {}ms)",
                            setup.copied.len(),
                            clone_note,
                            setup.symlinked.len(),
                            setup.duration_ms
                        );
                    }
                    for w in &setup.warnings {
                        outln!("  ⚠ worktree setup warning: {w}");
                    }
                }
                for t in &res.tasks_ran {
                    outln!("  ✓ task {} {} ({}ms)", t.task_id, t.status, t.duration_ms);
                }
                for s in &res.services {
                    let endpoint_str = match (s.url.as_deref(), s.allocated_port) {
                        (Some(u), _) => format!("  {u}"),
                        (None, Some(p)) => format!("  :{p}"),
                        (None, None) => String::new(),
                    };
                    let note_str = s
                        .note
                        .as_deref()
                        .map(|n| format!("  ({n})"))
                        .unwrap_or_default();
                    outln!(
                        "  ● {:<14} [{}]{}{}",
                        s.service_id,
                        s.action,
                        endpoint_str,
                        note_str
                    );
                }
                for v in &res.verify_results {
                    outln!("  ✓ verify {} ({}ms)", v.id, v.duration_ms);
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Stop {
            services,
            all,
            force,
            compact,
        }) => {
            let opts = StopOptions {
                force,
                services,
                progress: output::stderr_progress_sink(!should_emit_json(g_json) && !g_quiet),
            };
            if all {
                let list = stop_all_deployments(&ctx, None, &opts).await?;
                if should_emit_json(g_json) {
                    if compact {
                        print_json_ok(output::compact_stop_all_json(&list), &[]);
                    } else {
                        print_json_ok(
                            json!({ "stopped": list.iter().map(output::stop_json).collect::<Vec<_>>() }),
                            &[],
                        );
                    }
                } else if !g_quiet {
                    let stopped_deps = list
                        .iter()
                        .filter(|d| {
                            d.services
                                .iter()
                                .any(|s| matches!(s.action.as_str(), "stopped" | "cancelled"))
                        })
                        .count();
                    let cleaned_panes: usize = list.iter().map(|d| d.cleaned_panes).sum();
                    if stopped_deps == 0 && cleaned_panes == 0 {
                        outln!("No active deployments or panes to stop.");
                    } else if stopped_deps > 0 && cleaned_panes > 0 {
                        outln!(
                            "Stopped {stopped_deps} active deployment(s) and cleaned {cleaned_panes} leftover pane(s)."
                        );
                    } else if stopped_deps > 0 {
                        outln!("Stopped {stopped_deps} active deployment(s).");
                    } else {
                        outln!(
                            "Cleaned {cleaned_panes} leftover pane(s) from {} deployment(s).",
                            list.len()
                        );
                    }
                }
                return Ok(ExitCode::Ok);
            }
            let res = if let Some(key) = g_env.filter(|key| key.contains('=')) {
                stop_selection(&ctx, &wt, key, None, &opts).await?
            } else {
                let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
                let env = g_env
                    .map(str::to_string)
                    .unwrap_or_else(|| get_default_env_name(&loaded.config));
                stop_deployment(&ctx, &loaded.config, &loaded.config_path, &wt, &env, &opts).await?
            };
            if should_emit_json(g_json) {
                if compact {
                    print_json_ok(output::compact_stop_json(&res), &[]);
                } else {
                    print_json_ok(output::stop_json(&res), &[]);
                }
            } else if !g_quiet {
                if res.services.is_empty() {
                    outln!(
                        "No running services or panes to stop for {} ({}).",
                        res.worktree_slug,
                        res.env_name
                    );
                } else {
                    let any_stopped = res.services.iter().any(|s| s.action == "stopped");
                    let any_cancelled = res.services.iter().any(|s| s.action == "cancelled");
                    if any_stopped {
                        outln!("Stopped {} ({}):", res.worktree_slug, res.env_name);
                    } else if any_cancelled {
                        outln!(
                            "Cancelled pending start for {} ({}):",
                            res.worktree_slug,
                            res.env_name
                        );
                    } else {
                        outln!(
                            "Cleaned {} ({}) ({} exited pane(s)):",
                            res.worktree_slug,
                            res.env_name,
                            res.cleaned_panes
                        );
                    }
                    for s in &res.services {
                        outln!("  ○ {:<14} [{}]", s.service_id, s.action);
                    }
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Restart {
            services,
            compact,
            no_wait,
            yes,
            refresh_env,
        }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let plan = runtree_core::composition::catalog(&loaded.config).resolve(&env)?;
            let env_confirm = !plan.protected.is_empty();
            if env_confirm && !yes {
                let selected = services
                    .iter()
                    .map(|id| format!(" {}", shell_arg(id)))
                    .collect::<String>();
                return Err(RuntreeError::new(
                    "CONFIRMATION_REQUIRED",
                    format!("Selection \"{env}\" requires confirmation."),
                    ExitCode::ConfirmationRequired,
                )
                .with_detail("protected", json!(plan.protected))
                .with_hint(format!(
                    "If authorized, run `runtree restart{selected} {} {} --yes`.",
                    worktree_arg(&wt.path),
                    selector_arg(&env)
                )));
            }
            let wt_setup_result = if services.is_empty() && loaded.config.worktree.auto_hydrate {
                Some(hydrate_worktree(
                    &ctx,
                    &loaded.config,
                    Some(&loaded.config_path),
                    &wt,
                    &HydrateOptions {
                        force: false,
                        only: None,
                        dry_run: false,
                        progress: output::stderr_progress_sink(
                            !should_emit_json(g_json) && !g_quiet,
                        ),
                        allow_main: false,
                        from_example: false,
                    },
                )?)
                .filter(|r| r.status != "skipped-main")
            } else {
                None
            };
            let res = Box::pin(restart_service_or_deployment_with_refresh(
                &ctx,
                &loaded.config,
                &loaded.config_path,
                &wt,
                &env,
                &services,
                !no_wait,
                refresh_env,
            ))
            .await?;
            if should_emit_json(g_json) {
                let mut val =
                    lifecycle_json(&res, wt_setup_result.as_ref(), &loaded.config, compact);
                if !compact || plan.preset.is_some() {
                    val["preset"] = json!(plan.preset);
                }
                print_json_ok(val, &[]);
            } else if !g_quiet {
                outln!("Restarted {} ({})", res.worktree_slug, res.env_name);
                if let Some(ref setup) = wt_setup_result {
                    if setup.status == "hydrated" {
                        let clone_note = if !setup.cloned.is_empty() {
                            format!(", {} cloned", setup.cloned.len())
                        } else {
                            String::new()
                        };
                        outln!(
                            "  ✓ worktree setup ({} copied{}, {} symlinked · {}ms)",
                            setup.copied.len(),
                            clone_note,
                            setup.symlinked.len(),
                            setup.duration_ms
                        );
                    }
                    for w in &setup.warnings {
                        outln!("  ⚠ worktree setup warning: {w}");
                    }
                }
                for s in &res.services {
                    outln!("  ● {:<14} [{}]", s.service_id, s.action);
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Verify { check, compact }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let verify_ctx =
                resolve_verify_context(&loaded.config, &ctx.repo_root, &wt, &env).await?;
            let mut resolved = verify_ctx.resolved;
            let recorded_run = verify_ctx.recorded_run;
            let panes = verify_ctx.panes;

            let all_verify_ids: Vec<String> =
                resolved.verify.iter().map(|v| v.id.clone()).collect();
            let total_configured_verify = all_verify_ids.len();
            let is_targeted_check = check.is_some();
            if let Some(id) = check {
                if !resolved.verify.iter().any(|c| c.id == id) {
                    let ids: Vec<_> = resolved.verify.iter().map(|c| &c.id).collect();
                    return Err(RuntreeError::new(
                        "VERIFY_CHECK_NOT_FOUND",
                        format!("No verification check `{id}` in this selection"),
                        ExitCode::NotFound,
                    )
                    .with_detail("availableChecks", json!(ids))
                    .with_hint("Use the exact ID from `start --dry-run --json` for this selection, including the service prefix."));
                }
                resolved.verify.retain(|c| c.id == id);
            }
            if resolved.verify.is_empty() {
                if should_emit_json(g_json) {
                    let mut payload = json!({
                        "id": resolved.deployment_id,
                        "worktree": wt.slug,
                        "env": env,
                        "passed": 0,
                        "failed": 0,
                        "checks": [],
                    });
                    if compact {
                        payload["compact"] = json!(true);
                    }
                    print_json_ok(payload, &[]);
                } else if !g_quiet {
                    outln!(
                        "No `verify:` smoke checks configured for {} ({}).",
                        wt.slug,
                        env
                    );
                }
                return Ok(ExitCode::Ok);
            }

            validate_verify_targets(&resolved, recorded_run.as_ref(), &panes)?;

            let verify_start_cursor = match DaemonClient::try_connect().await {
                Ok(Some(mut c)) => c.current_cursor().await.ok(),
                _ => None,
            };
            let checks = run_verify_checks(&resolved).await;
            runtree_daemon::orchestrator::record_verify_results(
                &resolved,
                &checks,
                total_configured_verify,
                !is_targeted_check,
                all_verify_ids,
            )
            .await;
            let verify_end_cursor = match DaemonClient::try_connect().await {
                Ok(Some(mut c)) => c.current_cursor().await.ok(),
                _ => None,
            };
            let failed = checks.iter().filter(|c| !c.ok).count();
            let passed = checks.len() - failed;

            if let Some(first) = checks.iter().find(|c| !c.ok) {
                let retry = if recorded_run.is_some() {
                    first.retry_hint(&resolved.deployment_id)
                } else {
                    format!(
                        "Retry this check with `runtree verify {} {} --check {}`.",
                        worktree_arg(&wt.path),
                        selector_arg(&env),
                        shell_arg(&first.id)
                    )
                };
                let logs = runtree_daemon::diagnostics::verification_logs_since(
                    &resolved,
                    &checks,
                    verify_start_cursor,
                )
                .await;
                let reported_checks =
                    runtree_daemon::orchestrator::prioritize_failed_checks(&checks);
                if should_emit_json(g_json) {
                    let mut err = RuntreeError::new(
                        "VERIFY_FAILED",
                        format!(
                            "Verification failed for {} ({env}): {failed}/{} check(s) failed",
                            wt.slug,
                            checks.len()
                        ),
                        ExitCode::ReadyTimeout,
                    )
                    .with_detail("worktree", json!(wt.slug))
                    .with_detail("id", json!(resolved.deployment_id))
                    .with_detail("env", json!(env))
                    .with_detail("passed", json!(passed))
                    .with_detail("failed", json!(failed))
                    .with_detail("phase", "verification".into())
                    .with_detail("serviceLogs", json!(logs))
                    .with_detail("checks", json!(reported_checks))
                    .with_hint(retry);
                    if let Some(c) = verify_end_cursor {
                        err = err.with_detail("cursor", json!(c));
                    }
                    return Err(err);
                }
                outln!(
                    "Verification failed for {} ({env}) — {passed}/{} passed:",
                    wt.slug,
                    checks.len()
                );
                for c in &reported_checks {
                    if c.ok {
                        outln!("  ✓ {:<18} ({}ms)", c.id, c.duration_ms);
                    } else {
                        let phase_note = c
                            .timing
                            .as_ref()
                            .map(|t| format!(" [phase: {}]", t.reached_phase))
                            .unwrap_or_default();
                        outln!(
                            "  ✖ {:<18} ({}ms){} — {}",
                            c.id,
                            c.duration_ms,
                            phase_note,
                            c.error.as_deref().unwrap_or("failed")
                        );
                    }
                }
                for (id, excerpt) in logs {
                    outln!("--- {id} ---\n{}", excerpt.recent_logs.join("\n"));
                }
                outln!("{retry}");
                return Ok(ExitCode::ReadyTimeout);
            }

            if should_emit_json(g_json) {
                if compact {
                    let compact_checks: Vec<_> = checks
                        .iter()
                        .map(|c| {
                            let mut cloned = c.clone();
                            cloned.timing = None;
                            cloned
                        })
                        .collect();
                    let mut payload = json!({
                        "compact": true,
                        "id": resolved.deployment_id,
                        "worktree": wt.slug,
                        "env": env,
                        "passed": passed,
                        "failed": 0,
                        "checks": compact_checks,
                    });
                    if let Some(c) = verify_end_cursor {
                        payload["cursor"] = json!(c);
                    }
                    print_json_ok(payload, &[]);
                } else {
                    let mut payload = json!({
                        "id": resolved.deployment_id,
                        "worktree": wt.slug,
                        "env": env,
                        "passed": passed,
                        "failed": 0,
                        "checks": checks,
                    });
                    if let Some(c) = verify_end_cursor {
                        payload["cursor"] = json!(c);
                    }
                    print_json_ok(payload, &[]);
                }
            } else if !g_quiet {
                outln!(
                    "Verified {} ({env}) — {passed}/{} check(s) passed:",
                    wt.slug,
                    checks.len()
                );
                for c in &checks {
                    outln!("  ✓ {:<18} ({}ms)", c.id, c.duration_ms);
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Exec { .. }) => unreachable!("handled in run_cli"),
        Some(Commands::Run {
            task,
            dry_run,
            yes,
            set_env,
            refresh_env,
        }) => {
            let mut env_overrides: BTreeMap<String, String> = BTreeMap::new();
            for pair in &set_env {
                let Some((k, v)) = pair.split_once('=') else {
                    return Err(RuntreeError::new(
                        "INVALID_ENV_OVERRIDE",
                        format!("Invalid --set \"{pair}\": expected KEY=VAL"),
                        ExitCode::InvalidArgs,
                    ));
                };
                if !is_valid_env_key(k) {
                    return Err(RuntreeError::new(
                        "INVALID_ENV_OVERRIDE",
                        format!("Invalid env key \"{k}\" in --set \"{pair}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
                env_overrides.insert(k.to_string(), v.to_string());
            }
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let resolved_dep = resolve_service_context(
                &loaded.config,
                &ctx.repo_root,
                &wt,
                &env,
                refresh_env,
                true,
            )
            .await?;

            let picking = task.is_none() && is_tty_interactive(g_json);
            let mut flow = prompts::Flow::default();
            let prompt_error = |e: io::Error| {
                RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError)
            };
            let (task_id, resolved_task) = loop {
                let task_id = match &task {
                    Some(t) => t.clone(),
                    None => {
                        if loaded.config.tasks.is_empty() {
                            return Err(RuntreeError::new(
                                "NO_TASKS_CONFIGURED",
                                "No tasks are defined under `tasks:` in the active configuration",
                                ExitCode::NotFound,
                            ));
                        }
                        if picking {
                            let items: Vec<(String, Option<String>)> = loaded
                                .config
                                .tasks
                                .iter()
                                .map(|(id, cfg)| {
                                    (
                                        id.clone(),
                                        cfg.description
                                            .clone()
                                            .or_else(|| cfg.command.clone())
                                            .or_else(|| {
                                                cfg.file.as_ref().map(|f| format!("file:{f}"))
                                            }),
                                    )
                                })
                                .collect();
                            let opts: Vec<prompts::SelectOption<'_>> = items
                                .iter()
                                .map(|(id, desc)| {
                                    prompts::SelectOption::new(id, id, desc.as_deref())
                                })
                                .collect();
                            let Some(chosen) = flow
                                .select("Which task would you like to run?", "Task", &opts, false)
                                .map_err(prompt_error)?
                            else {
                                return Ok(ExitCode::Ok);
                            };
                            chosen
                        } else {
                            let names: Vec<String> = loaded.config.tasks.keys().cloned().collect();
                            return Err(RuntreeError::new(
                                "TASK_REQUIRED",
                                "Task name is required when running non-interactively",
                                ExitCode::InvalidArgs,
                            )
                            .with_hint(format!("Available tasks: {}", names.join(", "))));
                        }
                    }
                };

                let resolved_task = resolve_task_with_overrides(
                    &loaded.config,
                    &resolved_dep,
                    &task_id,
                    &env_overrides,
                )?;
                if picking && !dry_run && resolved_task.confirm && !yes {
                    let protected = runtree_core::composition::catalog(&loaded.config)
                        .task_protected(&env, &task_id);
                    let context = if protected.is_empty() {
                        vec![]
                    } else {
                        runtree_tui::menu::confirmation_targets(&protected)
                    };
                    match flow
                        .confirm(&format!("Run task {task_id}?"), "Run task", &context, false)
                        .map_err(prompt_error)?
                    {
                        Some(true) => {}
                        None if flow.retry() => continue,
                        _ => {
                            flow.finish().map_err(prompt_error)?;
                            return Ok(ExitCode::Ok);
                        }
                    }
                }
                break (task_id, resolved_task);
            };
            flow.finish().map_err(prompt_error)?;

            let prefix = commands().for_worktree(&wt_path);
            if dry_run {
                if should_emit_json(g_json) {
                    let confirm = if resolved_task.confirm { " --yes" } else { "" };
                    let next_run =
                        format!("{prefix} run {task_id} {}{confirm}", selector_arg(&env));
                    print_json_ok(
                        json!({
                            "dryRun": true,
                            "task": resolved_task.id,
                            "check": resolved_task.check.as_ref().map(|c| json!({"command":resolved_task.sensitive.redact(&c.command),"skipOn":c.skip_on,"runOn":c.run_on})),
                            "cwd": resolved_task.cwd,
                            "command": resolved_task.sensitive.redact(&resolved_task.command),
                            "shell": resolved_task.shell,
                            "file": resolved_task.file,
                            "confirmRequired": resolved_task.confirm,
                            "env": resolved_task.sensitive.redact_env(&resolved_task.env, &resolved_task.tainted_env_keys, false),
                        }),
                        &[next_run],
                    );
                } else if !g_quiet {
                    outln!(
                        "Dry run task `{}` in {} ({}): `{}`",
                        resolved_task.id,
                        resolved_task.cwd,
                        env,
                        resolved_task.sensitive.redact(&resolved_task.command)
                    );
                }
                return Ok(ExitCode::Ok);
            }

            if resolved_task.confirm && !yes && !picking {
                let protected = runtree_core::composition::catalog(&loaded.config)
                    .task_protected(&env, &task_id);
                return Err(RuntreeError::new(
                    "CONFIRMATION_REQUIRED",
                    format!(
                        "Task \"{task_id}\" in environment \"{env}\" requires confirmation. Pass --yes to run."
                    ),
                    ExitCode::ConfirmationRequired,
                )
                .with_detail("protected", json!(protected))
                .with_hint(format!(
                    "If authorized, run `{prefix} run {task_id} {} --yes`.",
                    selector_arg(&env)
                )));
            }

            let res = execute_task(&resolved_task).await?;
            if should_emit_json(g_json) {
                print_json_ok(serde_json::to_value(&res).unwrap(), &[]);
            } else if !g_quiet {
                outln!(
                    "✓ Task `{}` {} in {}ms",
                    res.task_id,
                    res.status,
                    res.duration_ms
                );
                if !res.output.is_empty() {
                    outln!("{}", res.output);
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Status {
            routes,
            compact,
            active,
            logs,
        }) => {
            handle_status_cmd(
                &ctx,
                g_cfg,
                g_wt.map(|_| wt.path.as_str()),
                g_env,
                routes,
                compact,
                active,
                logs,
                g_json,
            )
            .await
        }
        Some(Commands::Logs {
            action,
            services,
            summary,
            all,
            after,
            before,
            since_mark,
            until_mark,
            between,
            around_seq,
            around_time,
            window,
            since_restart,
            since,
            request_id,
            lines,
            max_bytes,
            no_truncate_lines,
            grep,
            exclude,
            before_context,
            after_context,
            context,
            count,
            collapse,
            no_collapse,
            include_proxy,
            include_lifecycle,
            wait_for,
            wait_quiet,
            timeout,
            follow,
            plain,
            pane,
            compact,
        }) => {
            let active_run = if g_id.is_some() && g_env.is_none() {
                None
            } else {
                match target::pane_run(&ctx, &wt, g_cfg, g_env).await {
                    Ok(run) => Some(run),
                    Err(err)
                        if matches!(
                            err.code.as_str(),
                            "RUN_NOT_FOUND"
                                | "DAEMON_NOT_RUNNING"
                                | "CONFIG_NOT_FOUND"
                                | "SELECTION_REQUIRED"
                        ) =>
                    {
                        None
                    }
                    Err(err) => return Err(err),
                }
            };
            // Canonicalize preset / defaultPreset selection when falling back to rolled-back archives.
            let fallback_env: Option<String> = if active_run.is_none() && g_id.is_none() {
                load_config(&wt_path, &repo_root, g_cfg)
                    .ok()
                    .and_then(|loaded| {
                        let raw = g_env
                            .map(str::to_string)
                            .unwrap_or_else(|| get_default_env_name(&loaded.config));
                        if raw.is_empty() {
                            None
                        } else {
                            runtree_core::composition::catalog(&loaded.config)
                                .resolve(&raw)
                                .ok()
                                .map(|p| p.key())
                        }
                    })
            } else {
                g_env.map(str::to_string)
            };
            let opts = logs::LogsCmdOptions {
                action,
                services,
                summary,
                all,
                after,
                before,
                since_mark,
                until_mark,
                between,
                around_seq,
                around_time,
                window,
                since_restart,
                since,
                request_id,
                lines,
                max_bytes,
                no_truncate_lines,
                grep,
                exclude,
                before_context: before_context.or(context).unwrap_or(0),
                after_context: after_context.or(context).unwrap_or(0),
                count,
                collapse_explicit: collapse,
                no_collapse,
                include_proxy,
                include_lifecycle,
                wait_for,
                wait_quiet,
                timeout,
                follow,
                plain,
                pane,
                compact,
                json_flag: g_json,
                explicit_id: g_id,
            };
            logs::handle_logs_cmd(
                &ctx,
                &wt,
                g_cfg,
                active_run.as_ref(),
                fallback_env.as_deref(),
                opts,
            )
            .await
        }
        Some(Commands::Traffic {
            service,
            status,
            errors,
            request_id,
            trace_id,
            after,
            since_mark,
            since,
            include_probes,
            limit,
            follow,
            compact,
        }) => {
            let active_run = if g_id.is_some() && g_env.is_none() {
                None
            } else {
                match target::pane_run(&ctx, &wt, g_cfg, g_env).await {
                    Ok(run) => Some(run),
                    Err(err)
                        if matches!(
                            err.code.as_str(),
                            "DAEMON_NOT_RUNNING"
                                | "RUN_NOT_FOUND"
                                | "CONFIG_NOT_FOUND"
                                | "SELECTION_REQUIRED"
                        ) =>
                    {
                        None
                    }
                    Err(err) => return Err(err),
                }
            };
            let opts = traffic::TrafficCmdOptions {
                explicit_id: g_id,
                service,
                status,
                errors,
                request_id,
                trace_id,
                after,
                since_mark,
                since,
                include_probes,
                limit,
                follow,
                compact,
                json_flag: g_json,
            };
            traffic::handle_traffic_cmd(active_run.as_ref(), opts).await
        }
        Some(Commands::Attach { service, pane, raw }) => {
            let run = target::pane_run(&ctx, &wt, g_cfg, g_env).await?;
            let Some(svc_id) = pick_observed_service(
                &run,
                "Which service would you like to connect to?",
                service.as_deref(),
                g_json,
            )?
            else {
                return Ok(ExitCode::Ok);
            };
            let pane_id = find_target_pane_id(&run, &svc_id, pane.as_deref()).await?;
            if raw {
                attach_pane_raw(&pane_id).await?;
            } else {
                run_tui(
                    ctx,
                    g_cfg.map(Path::to_path_buf),
                    TuiLaunchOptions {
                        initial_worktree_path: Some(wt.path),
                        initial_env_name: Some(run.key.env_name),
                        initial_service_id: Some(svc_id),
                    },
                )
                .await?;
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Shell {
            service,
            configured,
        }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let resolved = resolve_service_context(
                &loaded.config,
                &ctx.repo_root,
                &wt,
                &env,
                false,
                configured,
            )
            .await?;
            let Some(svc_id) = pick_service_interactively(
                &resolved,
                "Which service would you like to open a shell in?",
                service.as_deref(),
                g_json,
            )?
            else {
                return Ok(ExitCode::Ok);
            };
            let svc = resolved
                .services
                .iter()
                .find(|s| s.id == svc_id)
                .ok_or_else(|| {
                    RuntreeError::new(
                        "SERVICE_NOT_FOUND",
                        format!("Service \"{svc_id}\" not enabled in environment \"{env}\""),
                        ExitCode::NotFound,
                    )
                })?;
            let shell = default_interactive_shell();
            let status = Command::new(&shell)
                .current_dir(&svc.cwd)
                .envs(&svc.env)
                .status()
                .map_err(|e| {
                    RuntreeError::new(
                        "SHELL_SPAWN_FAILED",
                        format!("Failed spawning {shell}: {e}"),
                        ExitCode::GeneralError,
                    )
                })?;
            Ok(if status.success() {
                ExitCode::Ok
            } else {
                ExitCode::GeneralError
            })
        }
        Some(Commands::Open { target, list }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let resolved =
                resolve_service_context(&loaded.config, &ctx.repo_root, &wt, &env, false, true)
                    .await?;

            if list || (target.is_none() && !is_tty_interactive(g_json)) {
                if should_emit_json(g_json) {
                    print_json_ok(
                        json!({ "links": resolved.sensitive.redact_links(&resolved.links) }),
                        &[],
                    );
                } else if resolved.links.is_empty() {
                    outln!("No links configured for {} ({}).", wt.slug, env);
                } else {
                    for l in resolved.sensitive.redact_links(&resolved.links) {
                        let app_tag = l
                            .app
                            .as_deref()
                            .map(|a| format!(" [{a}]"))
                            .unwrap_or_default();
                        outln!("  {:<18} {}{}", l.id, l.url, app_tag);
                    }
                }
                return Ok(ExitCode::Ok);
            }

            let target_id = match target {
                Some(t) => t,
                None => {
                    if resolved.links.is_empty() {
                        outln!("No links configured for {} ({}).", wt.slug, env);
                        return Ok(ExitCode::Ok);
                    }
                    let hints: Vec<String> = resolved
                        .sensitive
                        .redact_links(&resolved.links)
                        .iter()
                        .map(|l| match &l.app {
                            Some(a) => format!("[{a}] {}", l.url),
                            None => l.url.clone(),
                        })
                        .collect();
                    let opts: Vec<prompts::SelectOption<'_>> = resolved
                        .links
                        .iter()
                        .zip(hints.iter())
                        .map(|(l, h)| prompts::SelectOption::new(&l.id, &l.id, h.as_str()))
                        .collect();
                    let Some(chosen) = prompts::select("Which link would you like to open?", &opts)
                        .map_err(|e| {
                            RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError)
                        })?
                    else {
                        return Ok(ExitCode::Ok);
                    };
                    chosen
                }
            };

            let link = resolved
                .links
                .iter()
                .find(|l| l.id == target_id)
                .ok_or_else(|| {
                    let ids: Vec<String> = resolved.links.iter().map(|l| l.id.clone()).collect();
                    RuntreeError::new(
                        "LINK_NOT_FOUND",
                        format!("Link \"{target_id}\" not found"),
                        ExitCode::NotFound,
                    )
                    .with_hint(format!("Available links: {}", ids.join(", ")))
                })?;
            if contains_unallocated_port(&link.url) {
                let svc_label = link.service_id.as_deref().unwrap_or(&link.id);
                return Err(RuntreeError::new(
                    "SERVICE_NOT_RUNNING",
                    format!(
                        "Cannot open link \"{}\": dynamic port is not allocated yet (start \"{svc_label}\" first)",
                        link.id
                    ),
                    ExitCode::NotFound,
                )
                .with_detail("link", json!(link.id))
                .with_hint(format!("Run `runtree start {} {}` first.", worktree_arg(&wt.path), selector_arg(&env))));
            }
            let outcome = open_link_with_preferences(
                &link.url,
                link.app.as_deref(),
                loaded.config.open.as_ref(),
            )
            .map_err(|e| resolved.sensitive.redact_error(e))?;
            let allow_osc52 = !should_emit_json(g_json);
            let (headless, fallback_reason, print_only, copied) = match &outcome {
                OpenOutcome::Launched => (false, None, false, false),
                OpenOutcome::HeadlessFallback => (true, None, false, false),
                OpenOutcome::PrintOnly => {
                    let c = copy_to_clipboard_with_options(&link.url, allow_osc52).is_ok();
                    (false, None, true, c)
                }
                OpenOutcome::AppFallback { reason, .. } => {
                    let c = copy_to_clipboard_with_options(&link.url, allow_osc52).is_ok();
                    (false, Some(resolved.sensitive.redact(reason)), false, c)
                }
            };
            let link = &resolved.sensitive.redact_links(std::slice::from_ref(link))[0];
            if should_emit_json(g_json) {
                print_json_ok(
                    json!({
                        "opened": link,
                        "launched": outcome == OpenOutcome::Launched,
                        "headless": headless,
                        "printOnly": print_only,
                        "copiedToClipboard": copied,
                        "fallbackReason": fallback_reason,
                    }),
                    &[],
                );
            } else if !g_quiet {
                match outcome {
                    OpenOutcome::Launched => {
                        outln!("Opened {} ({})", link.id, link.url);
                    }
                    OpenOutcome::HeadlessFallback => {
                        outln!(
                            "Headless/remote session — open {} in your browser: {}",
                            link.id,
                            format_clickable_url(&link.url)
                        );
                    }
                    OpenOutcome::PrintOnly => {
                        let clip = if copied { " (copied to clipboard)" } else { "" };
                        outln!("{}{clip}: {}", link.id, format_clickable_url(&link.url));
                    }
                    OpenOutcome::AppFallback {
                        requested_app,
                        reason,
                    } => {
                        let clean_reason = resolved.sensitive.redact(&reason);
                        let clip = if copied { " (copied to clipboard)" } else { "" };
                        let app_prefix = match requested_app {
                            Some(a) => format!("App \"{a}\" unavailable ({clean_reason})"),
                            None => clean_reason,
                        };
                        outln!(
                            "{app_prefix} — {} URI{clip}: {}",
                            link.id,
                            format_clickable_url(&link.url)
                        );
                        outln!(
                            "  Tip: set a preferred client or \"none\" under `open.schemes` in your personal config (`runtree inspect config --paths`)."
                        );
                    }
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Url { target }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let resolved =
                resolve_service_context(&loaded.config, &ctx.repo_root, &wt, &env, false, true)
                    .await?;

            // Collect unified lookup table: links + routed services (including `route.link: false`)
            let mut entries: BTreeMap<String, (String, Option<String>, Option<String>)> =
                BTreeMap::new();
            for s in &resolved.services {
                if let Some(ref r) = s.route {
                    entries.insert(
                        s.id.clone(),
                        (r.url.clone(), Some(r.origin.clone()), Some(s.id.clone())),
                    );
                }
            }
            for l in resolved.sensitive.redact_links(&resolved.links) {
                let svc_origin = l.service_id.as_deref().and_then(|sid| {
                    resolved
                        .services
                        .iter()
                        .find(|s| s.id == sid)
                        .and_then(runtree_protocol::ResolvedService::origin_url)
                });
                let link_origin = derive_link_origin(&l.url, svc_origin);
                entries.insert(
                    l.id.clone(),
                    (l.url.clone(), link_origin, l.service_id.clone()),
                );
            }

            if let Some(target_id) = target {
                let (url, origin, svc_id) = entries.get(&target_id).ok_or_else(|| {
                    let avail: Vec<&str> = entries.keys().map(String::as_str).collect();
                    RuntreeError::new(
                        "LINK_NOT_FOUND",
                        format!("No URL or link found for \"{target_id}\""),
                        ExitCode::NotFound,
                    )
                    .with_hint(if avail.is_empty() {
                        "No routed services or links are configured in this environment."
                            .to_string()
                    } else {
                        format!("Available targets: {}", avail.join(", "))
                    })
                })?;
                if contains_unallocated_port(url) {
                    let svc_label = svc_id.as_deref().unwrap_or(&target_id);
                    return Err(RuntreeError::new(
                        "SERVICE_NOT_RUNNING",
                        format!(
                            "Cannot resolve live URL for \"{target_id}\": dynamic port is not allocated yet (start \"{svc_label}\" first)"
                        ),
                        ExitCode::NotFound,
                    )
                    .with_detail("target", json!(target_id))
                    .with_detail("urlTemplate", json!(url))
                    .with_hint(format!("Run `runtree start {} {}` first.", worktree_arg(&wt.path), selector_arg(&env))));
                }
                if g_json {
                    print_json_ok(
                        json!({
                            "worktree": wt.slug,
                            "env": env,
                            "id": target_id,
                            "url": url,
                            "origin": origin,
                        }),
                        &[],
                    );
                } else {
                    outln!("{url}");
                }
                return Ok(ExitCode::Ok);
            }

            if should_emit_json(g_json) {
                let mut urls_map = BTreeMap::new();
                let mut origins_map = BTreeMap::new();
                let mut unresolved = Vec::new();
                for (id, (url, origin, _)) in &entries {
                    if contains_unallocated_port(url) {
                        unresolved.push(id.clone());
                    }
                    urls_map.insert(id.clone(), url.clone());
                    if let Some(orig) = origin {
                        origins_map.insert(id.clone(), orig.clone());
                    }
                }
                print_json_ok(
                    json!({
                        "worktree": wt.slug,
                        "env": env,
                        "urls": urls_map,
                        "origins": origins_map,
                        "unresolved": unresolved,
                    }),
                    &[],
                );
            } else if entries.is_empty() {
                outln!("No URLs or links configured for {} ({}).", wt.slug, env);
            } else {
                for (id, (url, _, _)) in &entries {
                    outln!("  {id:<18} {url}");
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Env {
            service,
            explain,
            configured,
            format,
            reveal,
            refresh_env,
        }) => {
            let loaded = load_config(&wt_path, &repo_root, g_cfg)?;
            let env = g_env
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let mut trace = explain
                .as_ref()
                .map(|_| runtree_core::resolver::EnvironmentTrace::default());
            let resolved = runtree_daemon::live::resolve_service_context_with_trace(
                &loaded.config,
                &ctx.repo_root,
                &wt,
                &env,
                refresh_env,
                configured,
                trace.as_mut(),
            )
            .await?;
            let svc = match service.as_deref() {
                Some(id) => resolved
                    .services
                    .iter()
                    .find(|s| s.id == id)
                    .ok_or_else(|| {
                        RuntreeError::new(
                            "SERVICE_NOT_FOUND",
                            format!("Service \"{id}\" not found in \"{env}\""),
                            ExitCode::NotFound,
                        )
                    })?,
                None => resolved.services.first().ok_or_else(|| {
                    RuntreeError::new("SERVICE_NOT_FOUND", "No services found", ExitCode::NotFound)
                })?,
            };
            if !matches!(format.as_str(), "dotenv" | "shell" | "json") {
                return Err(RuntreeError::new(
                    "INVALID_ARGS",
                    format!("Unsupported --format `{format}`; expected dotenv, shell, or json"),
                    ExitCode::InvalidArgs,
                )
                .with_hint("Use `--format dotenv`, `--format shell`, or `--format json`."));
            }
            let env_map = resolved
                .sensitive
                .redact_env(&svc.env, &svc.tainted_env_keys, reveal);
            if let (Some(key), Some(trace)) = (explain, trace) {
                let value = env_map.get(&key).ok_or_else(|| {
                    RuntreeError::new("ENV_VARIABLE_NOT_FOUND", "Variable is absent from the resolved service environment", ExitCode::NotFound)
                        .with_detail("service", svc.id.clone().into())
                        .with_hint("Inspect `runtree env <service> --json` for available case-sensitive names and check envExclude.")
                })?;
                let sources = trace.sources(&svc.id, &key, &resolved.sensitive);
                let is_secret = svc.tainted_env_keys.contains(&key);
                if should_emit_json(g_json) || format == "json" {
                    let payload = json!({
                        "worktree": wt.slug, "env": env, "service": svc.id, "environment": svc.environment,
                        "variable": key, "value": value, "redacted": !reveal, "secret": is_secret, "sources": sources,
                        "basis": "currentConfiguration", "configured": configured,
                    });
                    print_json_ok(payload, &[]);
                } else {
                    outln!(
                        "{}={} · current configuration (launch values may differ)",
                        svc.id,
                        svc.environment
                    );
                    outln!("{key}={value}");
                    for node in sources {
                        if let Some(src) = node["source"].as_str() {
                            outln!("  {src}");
                        }
                        if let Some(opt_note) = node["optionalNote"].as_str() {
                            outln!("    optional: {opt_note}");
                        }
                        if let Some(coalesce) = node["coalesce"].as_str() {
                            outln!("    coalesce: {coalesce}");
                        }
                        if let Some(prior) = node["previous"].as_str() {
                            outln!("    previous: {prior}");
                        }
                        for input in node["inputs"].as_array().into_iter().flatten() {
                            if let Some(input_str) = input.as_str() {
                                outln!("    reads: {input_str}");
                            }
                        }
                        for change in node["changes"].as_array().into_iter().flatten() {
                            outln!("    change: {change}");
                        }
                    }
                }
            } else if g_json || format == "json" {
                let mut payload = json!({
                    "worktree": wt.slug,
                    "env": env,
                    "service": svc.id,
                    "redacted": !reveal,
                    "variables": env_map,
                });
                if !reveal && !svc.tainted_env_keys.is_empty() {
                    let hasher = runtree_protocol::EphemeralHasher::new();
                    let digests: BTreeMap<String, String> = svc
                        .tainted_env_keys
                        .iter()
                        .filter_map(|k| {
                            svc.env
                                .get(k)
                                .filter(|v| !v.trim().is_empty())
                                .map(|v| (k.clone(), hasher.digest_hex(v)))
                        })
                        .collect();
                    if !digests.is_empty() {
                        payload["secretDigests"] = json!(digests);
                    }
                }
                print_json_ok(payload, &[]);
            } else if format == "shell" {
                for (k, v) in &env_map {
                    let escaped = v.replace('\'', "'\\''");
                    outln!("export {k}='{escaped}'");
                }
            } else {
                for (k, v) in &env_map {
                    outln!("{k}={v}");
                }
            }
            Ok(ExitCode::Ok)
        }
        Some(Commands::Wt { action }) => {
            handle_wt_cmd(&ctx, g_cfg, &wt, action, g_env, g_json, g_quiet).await
        }
        Some(Commands::InternalDaemon)
        | Some(Commands::Docs { .. })
        | Some(Commands::Schema)
        | Some(Commands::Completion { .. })
        | Some(Commands::Daemon { .. }) => unreachable!(),
    }
}

async fn handle_daemon_cmd(
    action: DaemonCommands,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    match action {
        DaemonCommands::Status => {
            let info = match DaemonClient::try_connect().await? {
                Some(mut c) => Some(c.ping().await?),
                None => None,
            };
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "running": info.is_some(),
                        "daemon": info,
                    }),
                    &[],
                );
            } else if let Some(d) = info {
                outln!(
                    "runtree daemon running (PID {}, v{}, {} pane(s), {} route(s))",
                    d.pid,
                    d.version,
                    d.pane_count,
                    d.route_count
                );
                outln!("  socket: {}", d.socket_path);
                if d.proxy_listening {
                    let scheme = if d.proxy_https { "https" } else { "http" };
                    let bind = d.proxy_bind.as_deref().unwrap_or("127.0.0.1");
                    outln!(
                        "  proxy:  {scheme}://{bind}:{}",
                        d.proxy_port.unwrap_or(1356)
                    );
                } else {
                    outln!("  proxy:  idle");
                }
            } else if !quiet {
                outln!("runtree daemon is not running.");
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Stop => {
            if let Some(mut c) = DaemonClient::try_connect().await? {
                let _ = c.shutdown().await;
                if should_emit_json(json_flag) {
                    print_json_ok(json!({ "stopped": true }), &[]);
                } else if !quiet {
                    outln!("Stopped runtree background daemon.");
                }
            } else if should_emit_json(json_flag) {
                print_json_ok(json!({ "stopped": false, "wasRunning": false }), &[]);
            } else if !quiet {
                outln!("runtree daemon was not running.");
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Routes => {
            let routes = match DaemonClient::try_connect().await? {
                Some(mut c) => c.list_routes().await?,
                None => vec![],
            };
            if should_emit_json(json_flag) {
                print_json_ok(json!({ "routes": routes }), &[]);
            } else if routes.is_empty() {
                if !quiet {
                    outln!("No active reverse-proxy routes.");
                }
            } else {
                for r in &routes {
                    outln!(
                        "  {:<42} -> 127.0.0.1:{:<5}  ({}/{} · {})",
                        r.url,
                        r.target_port,
                        r.worktree_slug,
                        r.service_id,
                        r.env_name
                    );
                }
            }
            Ok(ExitCode::Ok)
        }
        DaemonCommands::Tls { action } => match action {
            TlsCommands::Trust => {
                let path = trust_local_ca()?;
                let is_wsl = std::env::var("WSL_DISTRO_NAME").is_ok()
                    || std::env::var("WSL_INTEROP").is_ok();
                if should_emit_json(json_flag) {
                    print_json_ok(
                        json!({
                            "trusted": true,
                            "caCertPath": path.to_string_lossy(),
                            "wsl": is_wsl,
                        }),
                        &[],
                    );
                } else if !quiet {
                    outln!("✓ Trusted runtree local Root CA: {}", path.display());
                    #[cfg(not(target_os = "macos"))]
                    {
                        if is_wsl {
                            outln!(
                                "  Note (WSL2): Windows browsers use the Windows trust store — import {} into Windows Trusted Root Certification Authorities if using HTTPS from Windows.",
                                path.display()
                            );
                        } else {
                            outln!(
                                "  Note: Firefox uses its own NSS trust store unless `security.enterprise_roots.enabled` is true."
                            );
                        }
                    }
                }
                Ok(ExitCode::Ok)
            }
            TlsCommands::Status => {
                let status = get_tls_status()?;
                if should_emit_json(json_flag) {
                    print_json_ok(serde_json::to_value(&status).unwrap(), &[]);
                } else {
                    outln!(
                        "Local CA: {} (exists={}, trusted={})",
                        status.ca_cert_path,
                        status.ca_exists,
                        status.trusted
                    );
                }
                Ok(ExitCode::Ok)
            }
        },
    }
}

fn build_compact_deployment_json(dep: &DeploymentStatus) -> serde_json::Value {
    let mut services_map = serde_json::Map::new();
    for svc in &dep.services {
        let mut s_obj = output::compact_service_fields(
            svc.port,
            &svc.allocated_ports,
            svc.url.as_deref(),
            svc.origin_url.as_deref(),
            svc.pid,
        );
        s_obj.insert("state".into(), json!(svc.state));
        s_obj.insert("environment".into(), json!(svc.environment));
        s_obj.insert("ownership".into(), json!(svc.ownership));
        s_obj.insert("scope".into(), json!(svc.scope));
        if let Some(health) = svc.health {
            s_obj.insert("health".into(), json!(health));
        }
        if svc.consecutive_failures > 0 {
            s_obj.insert(
                "consecutiveFailures".into(),
                json!(svc.consecutive_failures),
            );
        }
        if let Some(ref ts) = svc.last_healthy_at {
            s_obj.insert("lastHealthyAt".into(), json!(ts));
        }
        if let Some(ref err) = svc.last_health_error {
            s_obj.insert("lastHealthError".into(), json!(err));
        }
        if svc.restart_count > 0 {
            s_obj.insert("restartCount".into(), json!(svc.restart_count));
        }
        if let Some(ref readiness) = svc.startup_readiness {
            s_obj.insert("startupReadiness".into(), json!(readiness));
        }
        services_map.insert(svc.id.clone(), serde_json::Value::Object(s_obj));
    }
    let mut compact = json!({
        "worktree": dep.worktree_slug,
        "id": dep.deployment_id,
        "selections": dep.selections,
        "active": dep.active,
        "runningCount": dep.running_count,
        "totalCount": dep.total_count,
        "services": serde_json::Value::Object(services_map),
    });
    if dep.starting {
        compact["starting"] = json!(true);
        compact["state"] = json!("starting");
    }
    if let Some(ref preset) = dep.preset {
        compact["preset"] = json!(preset);
    }
    if let Some(ref lv) = dep.last_verify {
        compact["lastVerify"] = json!(lv);
    }
    if let Some(cursor) = dep.cursor {
        compact["cursor"] = json!(cursor);
    }
    if !dep.tasks.is_empty() {
        compact["tasks"] = json!(dep.tasks);
    }
    if !dep.missing_required_env_files.is_empty() {
        compact["missingRequiredEnvFiles"] = json!(dep.missing_required_env_files);
    }
    if !dep.missing_required_env_vars.is_empty() {
        compact["missingRequiredEnvVars"] = json!(dep.missing_required_env_vars);
    }
    compact
}

type RunnerLogs = BTreeMap<String, runtree_protocol::LogExcerpt>;

fn add_runner_details(value: &mut serde_json::Value, dep: &DeploymentStatus, logs: &RunnerLogs) {
    for svc in &dep.services {
        let Some(pane) = svc.runner() else { continue };
        let row = &mut value["services"][&svc.id];
        if !pane.running
            && let Some(code) = pane.exit_code
        {
            row["processExitCode"] = json!(code);
        }
        if let Some(excerpt) = logs.get(&pane.pane_id) {
            row["recentLogs"] = json!(excerpt.recent_logs);
            if excerpt.logs_truncated {
                row["logsTruncated"] = true.into();
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_status_cmd(
    ctx: &RepoContext,
    explicit_config: Option<&Path>,
    worktree_filter: Option<&str>,
    env_filter: Option<&str>,
    show_routes: bool,
    compact: bool,
    active_only: bool,
    log_lines: Option<u32>,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let (mut daemon_client, info, panes, routes) = match DaemonClient::try_connect().await? {
        Some(mut c) => {
            let info = c.ping().await?;
            let panes = c.list_panes().await?;
            let routes = c.list_routes().await?;
            (Some(c), Some(info), panes, routes)
        }
        None => (None, None, vec![], vec![]),
    };

    let snap = build_workspace_snapshot(
        ctx,
        explicit_config,
        info.as_ref(),
        &panes,
        &routes,
        &StatusSnapshotFilter {
            worktree_path: worktree_filter.map(str::to_string),
            env_name: env_filter.map(str::to_string),
            active_only,
            ..Default::default()
        },
    )?
    .status;

    let mut logs = RunnerLogs::new();
    if let Some(lines) = log_lines
        && let Some(ref mut client) = daemon_client
    {
        for svc in snap
            .worktrees
            .iter()
            .flat_map(|w| &w.deployments)
            .flat_map(|d| &d.services)
        {
            if let Some(pane) = svc.runner()
                && !logs.contains_key(&pane.pane_id)
                && let Some(excerpt) = client.recent_logs(&pane.pane_id, lines as usize).await
            {
                logs.insert(pane.pane_id.clone(), excerpt);
            }
        }
    }

    let repo_routes: Vec<_> = routes
        .into_iter()
        .filter(|r| r.repo_root == ctx.repo_root)
        .collect();

    if should_emit_json(json_flag) {
        if compact {
            let mut flat_deps = Vec::new();
            let mut issues = BTreeMap::new();
            for group in &snap.worktrees {
                if let Some(err) = &group.config_error {
                    issues.insert(&group.worktree.slug, &err.code);
                }
                for dep in &group.deployments {
                    let mut value = build_compact_deployment_json(dep);
                    add_runner_details(&mut value, dep, &logs);
                    value["project"] = json!(group.project.as_ref().unwrap_or(&snap.project));
                    flat_deps.push(value);
                }
            }
            let mut payload = json!({
                "activeDeploymentCount": snap.active_deployment_count,
                "deployments": flat_deps,
                "compact": true,
                "daemonRunning": snap.daemon_running,
                "project": snap.project,
            });
            if !issues.is_empty() {
                payload["worktreeIssues"] = json!(issues);
            }
            if !active_only && env_filter.is_none() {
                let idle: Vec<_> = snap
                    .worktrees
                    .iter()
                    .filter(|g| g.config_error.is_none() && g.deployments.is_empty())
                    .map(|g| &g.worktree.slug)
                    .collect();
                if !idle.is_empty() {
                    payload["idleWorktrees"] = json!(idle);
                }
            }
            if show_routes && let serde_json::Value::Object(ref mut map) = payload {
                map.insert("routes".into(), serde_json::to_value(&repo_routes).unwrap());
            }
            print_json_ok(payload, &[]);
        } else {
            let mut val = serde_json::to_value(&snap).unwrap();
            for (group, wg) in val["worktrees"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .zip(&snap.worktrees)
            {
                for (dep, status) in group["deployments"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .zip(&wg.deployments)
                {
                    *dep = output::deployment_json(dep.take());
                    add_runner_details(dep, status, &logs);
                }
            }
            if let serde_json::Value::Object(ref mut map) = val {
                map.insert("routes".into(), serde_json::to_value(&repo_routes).unwrap());
            }
            print_json_ok(val, &[]);
        }
    } else {
        outln!(
            "runtree · {}  [daemon: {} | proxy: {}]",
            snap.project,
            if snap.daemon_running {
                "running"
            } else {
                "idle"
            },
            snap.proxy_url.as_deref().unwrap_or("idle")
        );
        for wg in &snap.worktrees {
            if let Some(err) = &wg.config_error {
                outln!("\n{} — {}", wg.worktree.slug, err.message);
            } else if wg.deployments.is_empty() && !active_only && env_filter.is_none() {
                outln!(
                    "\n{} · idle — choose services with `runtree start -i -w {}`",
                    wg.worktree.slug,
                    wg.worktree.slug
                );
            }
            for dep in &wg.deployments {
                let status_str = if dep.starting {
                    "STARTING"
                } else if dep.active {
                    "ACTIVE"
                } else {
                    "idle"
                };
                outln!(
                    "\n{} · {} [{}] — {}/{} running",
                    wg.worktree.slug,
                    dep.deployment_id,
                    status_str,
                    dep.running_count,
                    dep.total_count
                );
                if let Some(ref lv) = dep.last_verify {
                    let stale_note = if lv.stale {
                        format!(
                            " (stale: {})",
                            lv.stale_reason.as_deref().unwrap_or("changed")
                        )
                    } else {
                        String::new()
                    };
                    let failed_note = if lv.failed_checks.is_empty() {
                        String::new()
                    } else {
                        format!(" [failed: {}]", lv.failed_checks.join(", "))
                    };
                    outln!(
                        "    lastVerify: {} ({}/{} passed, observed {}){}{}",
                        lv.status,
                        lv.passed,
                        lv.configured,
                        lv.observed_at,
                        failed_note,
                        stale_note,
                    );
                }
                for (id, task) in &dep.tasks {
                    outln!(
                        "    task {id}: {}{} {}",
                        task.status,
                        task.failure_phase
                            .as_ref()
                            .map(|p| format!(" ({p})"))
                            .unwrap_or_default(),
                        task.error_code.as_deref().unwrap_or_default()
                    );
                    if let Some(err) = &task.failure {
                        let output = err.diagnostic_output();
                        if output.is_empty() {
                            outln!("      {}", err.message);
                        } else {
                            outln!("      {}\n{output}", err.message);
                        }
                    }
                }
                if !dep.missing_required_env_files.is_empty() {
                    outln!(
                        "    missing required envFiles: {}",
                        dep.missing_required_env_files.join(", ")
                    );
                }
                if !dep.missing_required_env_vars.is_empty() {
                    outln!(
                        "    unresolved required variables: {}",
                        dep.missing_required_env_vars.join(", ")
                    );
                }
                for svc in &dep.services {
                    let dot = match svc.state {
                        ServiceState::Running
                            if svc.health
                                == Some(runtree_protocol::ServiceHealthState::Degraded) =>
                        {
                            "▲"
                        }
                        ServiceState::Running => "●",
                        ServiceState::Configured => "↗",
                        ServiceState::External => "◆",
                        ServiceState::Unhealthy => "✖",
                        _ => "○",
                    };
                    let state_label = match (svc.state, svc.health) {
                        (
                            ServiceState::Running,
                            Some(runtree_protocol::ServiceHealthState::Degraded),
                        ) => "degraded",
                        _ => svc.state.as_str(),
                    };
                    let extra = svc
                        .url
                        .as_deref()
                        .or(svc.external_command.as_deref())
                        .unwrap_or("");
                    let health_note = match svc.health {
                        Some(runtree_protocol::ServiceHealthState::Degraded) => {
                            format!(" [health: {} failure(s)]", svc.consecutive_failures)
                        }
                        Some(runtree_protocol::ServiceHealthState::Unhealthy) => svc
                            .last_health_error
                            .as_deref()
                            .map(|e| format!(" [health: {e}]"))
                            .unwrap_or_else(|| " [unhealthy]".into()),
                        _ => String::new(),
                    };
                    let port_s = svc.port.map(|p| format!(":{p}")).unwrap_or_default();
                    outln!(
                        "  {dot} {:<20} {:<10} {:<13} {:<6} {}{}",
                        format!("{}={}", svc.id, svc.environment),
                        state_label,
                        svc.ownership,
                        port_s,
                        extra,
                        health_note
                    );
                    if let Some(pane) = svc.runner() {
                        if !pane.running
                            && let Some(code) = pane.exit_code
                        {
                            outln!("    exit: {code}");
                        }
                        if let Some(excerpt) = logs.get(&pane.pane_id) {
                            for line in &excerpt.recent_logs {
                                outln!("    {line}");
                            }
                        }
                    }
                }
            }
        }
        if show_routes {
            outln!("\nActive Reverse-Proxy Routes:");
            if repo_routes.is_empty() {
                outln!("  (none)");
            } else {
                for r in &repo_routes {
                    outln!(
                        "  {:<42} -> 127.0.0.1:{:<5}  ({}/{} · {})",
                        r.url,
                        r.target_port,
                        r.worktree_slug,
                        r.service_id,
                        r.env_name
                    );
                }
            }
        }
    }
    Ok(ExitCode::Ok)
}

fn pick_observed_service(
    run: &RunRecord,
    prompt: &str,
    explicit: Option<&str>,
    json_flag: bool,
) -> RuntreeResult<Option<String>> {
    if let Some(id) = explicit {
        return Ok(Some(id.to_string()));
    }
    let options: Vec<_> = run
        .origins
        .iter()
        .filter(|(_, origin)| **origin == ServiceOrigin::Runtree)
        .map(|(id, _)| prompts::SelectOption::new(id, id, run.selections[id].as_str()))
        .collect();
    if options.len() > 1 && is_tty_interactive(json_flag) {
        return prompts::select(prompt, &options)
            .map_err(|e| RuntreeError::new("PROMPT_ERROR", e.to_string(), ExitCode::GeneralError));
    }
    let option = options.first().ok_or_else(|| {
        RuntreeError::new(
            "PANE_NOT_FOUND",
            "This run has no managed services",
            ExitCode::NotFound,
        )
    })?;
    Ok(Some(option.value.to_owned()))
}

pub(crate) async fn find_target_pane_id(
    run: &RunRecord,
    svc_id: &str,
    pane_name: Option<&str>,
) -> RuntreeResult<String> {
    let mut client = DaemonClient::try_connect().await?.ok_or_else(|| {
        RuntreeError::new(
            "DAEMON_NOT_RUNNING",
            "No services are currently running in runtree daemon",
            ExitCode::NotFound,
        )
        .with_hint("Start a selection first with `runtree start -i` or `runtree start service=environment`.")
    })?;
    if !run.selections.contains_key(svc_id) {
        return Err(RuntreeError::new(
            "SERVICE_NOT_FOUND",
            format!("Service \"{svc_id}\" not found in run {}", run.id),
            ExitCode::NotFound,
        ));
    }
    let deployment = run.service_key(svc_id);
    let panes = client.list_panes().await?;
    let mut matching = panes.iter().filter(|p| {
        run.origins.get(svc_id) == Some(&ServiceOrigin::Runtree)
            && p.deployment_key() == deployment
            && p.service_id == svc_id
    });
    let pane = match pane_name {
        Some(name) => matching.find(|p| p.name == name),
        None => matching.min_by_key(|p| p.kind != PaneKind::Runner),
    }
    .ok_or_else(|| {
        let msg = if run.starting {
            format!("Service \"{svc_id}\" is still starting and has no active PTY pane yet")
        } else {
            format!("Service \"{svc_id}\" has no active PTY pane (is it started?)")
        };
        RuntreeError::new("PANE_NOT_FOUND", msg, ExitCode::NotFound)
            .with_hint(format!("Inspect `runtree status --id {}`.", run.id))
    })?;

    Ok(pane.pane_id.clone())
}

/// Preserve the caller's targets when a command is copied into another shell.
struct CommandContext {
    prefix: String,
    state: Option<PathBuf>,
    explicit: Option<PathBuf>,
}

impl CommandContext {
    fn new(
        cwd: &Path,
        worktree: Option<&Path>,
        state: Option<&Path>,
        config: Option<&Path>,
    ) -> Self {
        let state = state.map(|path| cwd.join(path));
        let explicit = config.map(|path| cwd.join(path));
        let prefix =
            runtree_core::command::command_prefix(worktree, state.as_deref(), explicit.as_deref());
        Self {
            prefix,
            state,
            explicit,
        }
    }

    fn for_worktree(&self, worktree: &Path) -> String {
        runtree_core::command::command_prefix(
            Some(worktree),
            self.state.as_deref(),
            self.explicit.as_deref(),
        )
    }

    fn prompt(&self, body: String) -> String {
        if self.prefix == "runtree" {
            body
        } else {
            format!(
                "Use `{}` as the command prefix for every runtree command below.\n\n{body}",
                self.prefix
            )
        }
    }
}

fn with_config_context(loaded: &runtree_core::config::LoadedConfig, mut prompt: String) -> String {
    if loaded.selection.merged() {
        prompt.push_str(&format!(
            "\nPersonal changes from `{}` take precedence over the project's settings in `{}`.",
            loaded.selection.paths.personal.display(),
            loaded.selection.paths.repository.display()
        ));
    }
    prompt
}

async fn build_onboard_prompt(
    root: &Path,
    path: &Path,
    wt: &WorktreeInfo,
    loaded: &runtree_core::config::LoadedConfig,
) -> String {
    let cfg = &loaded.config;
    let runtime = match DaemonClient::try_connect_probe().await {
        Ok(DaemonConnectProbe::Connected(mut c)) => c
            .list_panes()
            .await
            .ok()
            .map(|panes| RuntimeSnapshot::capture(cfg, &root.to_string_lossy(), &panes, &[])),
        Ok(DaemonConnectProbe::NotRunning) => Some(RuntimeSnapshot::capture(
            cfg,
            &root.to_string_lossy(),
            &[],
            &[],
        )),
        _ => None,
    };
    with_config_context(
        loaded,
        build_onboard_prompt_with_runtime(
            root,
            path,
            wt,
            cfg,
            &loaded.config_path,
            runtime.as_ref(),
        ),
    )
}

#[allow(clippy::too_many_arguments)]
async fn handle_prompt_cmd(
    ctx: &RepoContext,
    commands: &CommandContext,
    kind: &str,
    service: Option<&str>,
    wt: &WorktreeInfo,
    env_name: Option<&str>,
    explicit_id: Option<&str>,
    copy: bool,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let repo_root = PathBuf::from(&ctx.repo_root);
    let wt_path = PathBuf::from(&wt.path);
    let explicit_cfg = commands.explicit.as_deref();

    let mut configuration = None;
    let prompt_text = match kind.to_ascii_lowercase().as_str() {
        "setup" => {
            let report = ConfigPaths::inspect(&wt_path, &repo_root, explicit_cfg)?.report;
            let prompt = init::setup_prompt(&wt_path, &ctx.repo_name, &report);
            configuration = Some(report);
            prompt
        }
        "onboard" | "onboarding" => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            build_onboard_prompt(&repo_root, &wt_path, wt, &loaded).await
        }
        "operate" | "instructions" => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            with_config_context(
                &loaded,
                build_operate_prompt(&loaded.config, &loaded.config_path),
            )
        }
        "debug" => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            let raw_env = env_name
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));
            let env = if !raw_env.is_empty() {
                runtree_core::composition::catalog(&loaded.config)
                    .resolve(&raw_env)?
                    .key()
            } else if explicit_id.is_some() {
                String::new()
            } else {
                return Err(RuntreeError::new("SELECTION_REQUIRED", "Choose a run to debug.", ExitCode::InvalidArgs)
                    .with_hint("Use `runtree status --active` then `runtree prompt debug --id <id>` or supply --select service=environment."));
            };
            let run_id = explicit_id.map(str::to_string).unwrap_or_else(|| {
                runtree_core::composition::run_id(&ctx.repo_root, &wt.path, &env)
            });

            let mut client_opt = DaemonClient::try_connect().await?;
            let (info, panes, routes) = match client_opt.as_mut() {
                Some(c) => (
                    c.ping().await.ok(),
                    c.list_panes().await.unwrap_or_default(),
                    c.list_routes().await.unwrap_or_default(),
                ),
                None => (None, vec![], vec![]),
            };
            let status_json = if !env.is_empty() {
                let snap = build_workspace_snapshot(
                    ctx,
                    explicit_cfg,
                    info.as_ref(),
                    &panes,
                    &routes,
                    &StatusSnapshotFilter {
                        worktree_path: Some(wt.path.clone()),
                        env_name: Some(env.clone()),
                        ..Default::default()
                    },
                )?;
                serde_json::to_string_pretty(&snap.status).unwrap_or_default()
            } else {
                serde_json::to_string_pretty(&json!({
                    "runId": run_id,
                    "worktree": wt.slug,
                }))
                .unwrap_or_default()
            };

            let recent_logs = if let Some(c) = client_opt.as_mut() {
                let run_key = DeploymentKey::new(&ctx.repo_root, &env, &wt.path, ServiceScope::Run);
                let svcs: Vec<String> = service.map(|s| vec![s.to_string()]).unwrap_or_default();
                let mut sections = Vec::new();
                if let Ok(summary) = c
                    .summarize_logs(run_key.clone(), Some(run_id.clone()), None)
                    .await
                {
                    let mut sum_lines = vec![format!(
                        "# summary run={} cursor={}{}",
                        summary.run_id,
                        summary.cursor,
                        if summary.retained_after_rollback {
                            " rolled-back"
                        } else {
                            ""
                        }
                    )];
                    for s in &summary.services {
                        let state = format!("{:?}", s.state).to_ascii_lowercase();
                        if let Some(cap) = s.on_demand_logs {
                            let modes = match (cap.pull, cap.stream) {
                                (true, true) => "pull,stream",
                                (true, false) => "pull",
                                (false, true) => "stream",
                                (false, false) => "none",
                            };
                            sum_lines.push(format!(
                                "{} state={state} logs=on-demand ({modes})",
                                s.service
                            ));
                            continue;
                        }
                        let exit_part = s
                            .exit_code
                            .map(|code| format!(" exit={code}"))
                            .unwrap_or_default();
                        let health_part = s
                            .health
                            .map(|h| format!(" health={}", format!("{h:?}").to_ascii_lowercase()))
                            .unwrap_or_default();
                        sum_lines.push(format!(
                            "{} state={state}{exit_part} gen={} lines={} evicted={} last10s={}{health_part}",
                            s.service,
                            s.generation,
                            s.buffered_lines,
                            s.evicted_lines,
                            s.lines_last_10s
                        ));
                    }
                    if summary.proxy.counts.errors > 0 {
                        sum_lines.push(format!(
                            "proxy errors={} (4xx={} 5xx={})",
                            summary.proxy.counts.errors,
                            summary.proxy.counts.s4xx,
                            summary.proxy.counts.s5xx
                        ));
                    }
                    sections.push(sum_lines.join("\n"));
                }
                if let Ok(resp) = c
                    .query_logs(LogQueryRequest {
                        key: run_key,
                        run_id: Some(run_id.clone()),
                        services: svcs,
                        lines: Some(60),
                        include_proxy: true,
                        include_lifecycle: true,
                        collapse: true,
                        ..Default::default()
                    })
                    .await
                    && !resp.events.is_empty()
                {
                    let lines: Vec<String> = resp
                        .events
                        .iter()
                        .map(output::format_observation_event_text)
                        .collect();
                    sections.push(lines.join("\n"));
                }
                (!sections.is_empty()).then(|| sections.join("\n\n"))
            } else {
                None
            };

            build_debug_prompt(
                &ctx.repo_name,
                &wt.path,
                &env,
                &run_id,
                service,
                &status_json,
                recent_logs.as_deref(),
            )
        }
        other => {
            return Err(RuntreeError::new(
                "INVALID_PROMPT_KIND",
                format!(
                    "Unknown prompt kind \"{other}\"; expected \"setup\", \"onboard\", \"operate\", or \"debug\""
                ),
                ExitCode::InvalidArgs,
            ));
        }
    };

    let prompt_text = commands.prompt(prompt_text);
    let copied_via = if copy {
        copy_to_clipboard_with_options(&prompt_text, !should_emit_json(json_flag)).ok()
    } else {
        None
    };

    if should_emit_json(json_flag) {
        let mut payload = json!({
            "kind": kind,
            "copied": copied_via.is_some(),
            "clipboardTool": copied_via,
            "prompt": prompt_text,
        });
        if let Some(report) = configuration {
            payload["configuration"] = json!(report);
            if explicit_cfg.is_none() {
                let prefix = &commands.prefix;
                payload["commands"] = json!({
                    "repository": format!("{prefix} init --json"),
                    "personal": format!("{prefix} init --personal --json"),
                    "override": format!("{prefix} init --personal --mode override --json"),
                    "copy": format!("{prefix} init --personal --from-repo --json"),
                });
            }
        }
        print_json_ok(payload, &[]);
    } else if copy {
        match copied_via {
            Some(tool) => outln!("✓ Copied `{kind}` prompt to clipboard via {tool}."),
            None => outln!("{prompt_text}"),
        }
    } else {
        outln!("{prompt_text}");
    }
    Ok(ExitCode::Ok)
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PrerequisiteCheckResult {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    /// `"ok"` | `"skipped"` | `"failed"` | `"warning"`
    status: String,
    ok: bool,
    required: bool,
    duration_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    matched_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

fn is_valid_uri_scheme(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn strip_default_port<'a>(scheme: &str, host_port: &'a str) -> &'a str {
    let default_port = match scheme {
        "http" | "ws" => Some("80"),
        "https" | "wss" => Some("443"),
        _ => None,
    };
    let Some(def) = default_port else {
        return host_port;
    };
    if let Some((host, port)) = host_port.rsplit_once(':')
        && (!host.contains(':') || host.ends_with(']'))
        && port == def
    {
        return host;
    }
    host_port
}

fn derive_link_origin(raw_url: &str, svc_origin: Option<String>) -> Option<String> {
    let trimmed = raw_url.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://")
        && is_valid_uri_scheme(scheme)
    {
        let scheme_lower = scheme.to_ascii_lowercase();
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        if host_port.is_empty() {
            return None;
        }
        let normalized = strip_default_port(&scheme_lower, host_port);
        return Some(format!("{scheme_lower}://{normalized}"));
    }
    // Absolute URI without an authority (e.g. `mailto:...`) has no origin.
    if let Some((scheme, _)) = trimmed.split_once(':')
        && is_valid_uri_scheme(scheme)
        && !trimmed.starts_with('/')
    {
        return None;
    }
    // Protocol-relative URL (e.g. `//example.test/path`).
    if let Some(rest) = trimmed.strip_prefix("//") {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        if !host_port.is_empty()
            && let Some((parent_scheme, _)) =
                svc_origin.as_deref().and_then(|o| o.split_once("://"))
        {
            let scheme_lower = parent_scheme.to_ascii_lowercase();
            let normalized = strip_default_port(&scheme_lower, host_port);
            return Some(format!("{scheme_lower}://{normalized}"));
        }
        return None;
    }
    svc_origin
}

fn format_shell_path_arg(raw: &str) -> String {
    if raw.is_empty()
        || raw.chars().any(|c| {
            c.is_whitespace()
                || matches!(
                    c,
                    '\'' | '"'
                        | '$'
                        | '`'
                        | '\\'
                        | ';'
                        | '&'
                        | '|'
                        | '('
                        | ')'
                        | '<'
                        | '>'
                        | '*'
                        | '?'
                        | '['
                        | ']'
                )
        })
    {
        shell_arg(raw)
    } else {
        raw.to_string()
    }
}

async fn evaluate_prerequisites(
    config: &RuntreeConfig,
    wt_path: &Path,
    repo_root: &Path,
    target_env: &str,
    external_reused_services: &std::collections::BTreeSet<String>,
) -> Vec<PrerequisiteCheckResult> {
    let mut results = Vec::new();
    let wt_path_str = wt_path.to_string_lossy().to_string();

    let plan = runtree_core::composition::catalog(config)
        .resolve(target_env)
        .ok();
    let mut checks: Vec<_> = config
        .prerequisites
        .iter()
        .map(|(id, check)| (id.clone(), None, check))
        .collect();
    if let Some(plan) = &plan {
        for id in plan.selections.keys() {
            let environment = plan.environment(&config.services, id);
            checks.extend(environment.prerequisites.iter().map(|(name, check)| {
                (
                    format!("{id}.{name}"),
                    Some(format!("{id}={}", plan.selections[id])),
                    check,
                )
            }));
        }
    }
    for (id, selection, prereq) in checks {
        if !prereq.environments.is_empty()
            && !plan.as_ref().is_some_and(|p| {
                p.selections
                    .values()
                    .any(|e| prereq.environments.contains(e))
            })
        {
            continue;
        }
        let started = std::time::Instant::now();

        if let Some(ref skip_svc) = prereq.skip_if_reused
            && external_reused_services.contains(skip_svc)
        {
            results.push(PrerequisiteCheckResult {
                id: id.clone(),
                selection,
                description: prereq.description.clone(),
                status: "skipped".to_string(),
                ok: true,
                required: prereq.required,
                duration_ms: started.elapsed().as_millis() as u64,
                matched_in: None,
                warning: None,
                error: None,
                hint: Some(format!(
                    "Skipped because service \"{skip_svc}\" is already running externally."
                )),
            });
            continue;
        }

        let mut failure_err: Option<String> = None;
        let mut fallback_hint: Option<String> = None;
        let mut matched_in: Option<String> = None;
        let mut pass_warning: Option<String> = None;
        let mut pass_hint: Option<String> = None;

        if let Some(ref raw_file) = prereq.file {
            let expanded = expand_tilde_path(raw_file);
            let p = Path::new(&expanded);
            if p.is_absolute() {
                if p.exists() {
                    matched_in = Some("absolute".to_string());
                } else {
                    failure_err = Some(format!("Required path \"{raw_file}\" not found"));
                }
            } else if wt_path.join(p).exists() {
                matched_in = Some("worktree".to_string());
            } else if repo_root.join(p).exists() {
                matched_in = Some("main".to_string());
                let test_flag = if repo_root.join(p).is_dir() {
                    "-d"
                } else {
                    "-f"
                };
                let arg = format_shell_path_arg(raw_file);
                pass_warning = Some(format!(
                    "Path \"{raw_file}\" is missing in this worktree and only exists in the main checkout."
                ));
                pass_hint = Some(format!(
                    "Use `command: test {test_flag} {arg}` if each worktree needs its own copy."
                ));
            } else {
                failure_err = Some(format!("Required path \"{raw_file}\" not found"));
            }
        }

        if failure_err.is_none()
            && let Some(ref raw_host) = prereq.host
        {
            let host = raw_host.trim();
            match (host, 0u16).to_socket_addrs() {
                Ok(addrs) => {
                    let ips: Vec<std::net::IpAddr> = addrs.map(|a| a.ip()).collect();
                    if ips.is_empty() {
                        failure_err = Some(format!("Hostname \"{host}\" resolved to no addresses"));
                        fallback_hint = Some(format!(
                            "Add `127.0.0.1 {host}` to `/etc/hosts` or configure local DNS."
                        ));
                    } else if prereq.expect_loopback && !ips.iter().any(|ip| ip.is_loopback()) {
                        let joined: Vec<String> = ips.iter().map(ToString::to_string).collect();
                        failure_err = Some(format!(
                            "Hostname \"{host}\" resolved to [{}], expected loopback (127.0.0.1 / ::1)",
                            joined.join(", ")
                        ));
                        fallback_hint =
                            Some(format!("Point `{host}` to `127.0.0.1` in `/etc/hosts`."));
                    }
                }
                Err(e) => {
                    failure_err = Some(format!(
                        "Hostname \"{host}\" did not resolve via OS DNS ({e})"
                    ));
                    fallback_hint = Some(format!(
                        "Add `127.0.0.1 {host}` to `/etc/hosts` or configure local DNS."
                    ));
                }
            }
        }

        if failure_err.is_none()
            && let Some(ref cmd_str) = prereq.command
        {
            let timeout_ms = parse_duration_ms(&prereq.timeout).unwrap_or(10_000);
            if let Err(err_msg) = run_prerequisite_command(
                cmd_str,
                prereq.shell.as_deref(),
                &wt_path_str,
                std::time::Duration::from_millis(timeout_ms),
            )
            .await
            {
                failure_err = Some(err_msg);
            }
        }

        let duration_ms = started.elapsed().as_millis() as u64;
        if let Some(err_msg) = failure_err {
            results.push(PrerequisiteCheckResult {
                id: id.clone(),
                selection,
                description: prereq.description.clone(),
                status: if prereq.required {
                    "failed".to_string()
                } else {
                    "warning".to_string()
                },
                ok: false,
                required: prereq.required,
                duration_ms,
                matched_in,
                warning: None,
                error: Some(err_msg),
                hint: prereq.hint.clone().or(fallback_hint),
            });
        } else {
            results.push(PrerequisiteCheckResult {
                id: id.clone(),
                selection,
                description: prereq.description.clone(),
                status: "ok".to_string(),
                ok: true,
                required: prereq.required,
                duration_ms,
                matched_in,
                warning: pass_warning,
                error: None,
                hint: pass_hint,
            });
        }
    }

    results
}

async fn handle_doctor_cmd(
    ctx: &RepoContext,
    commands: &CommandContext,
    target_wt: &WorktreeInfo,
    env_sel: Option<&str>,
    check_services: bool,
    compact: bool,
    json_flag: bool,
) -> RuntreeResult<ExitCode> {
    let explicit_cfg = commands.explicit.as_deref();
    let wt_path = PathBuf::from(&target_wt.path);
    let repo_root = PathBuf::from(&ctx.repo_root);

    let git_version = Command::new("git")
        .arg("--version")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let (daemon_info, daemon_permission_denied, panes, routes) =
        match DaemonClient::try_connect_probe().await? {
            DaemonConnectProbe::Connected(mut c) => (
                c.ping().await.ok(),
                None,
                c.list_panes().await.ok(),
                c.list_routes().await.unwrap_or_default(),
            ),
            DaemonConnectProbe::NotRunning => (None, None, Some(vec![]), vec![]),
            DaemonConnectProbe::PermissionDenied(msg) | DaemonConnectProbe::Unreachable(msg) => {
                (None, Some(msg), None, vec![])
            }
        };

    let inspection = ConfigPaths::inspect(&wt_path, &repo_root, explicit_cfg)?;
    let sources = inspection.report.sources;
    let user_config_warnings = inspection.report.user_config_warnings;
    let config_path_str = inspection
        .primary_path
        .map(|p| p.to_string_lossy().into_owned());
    let cfg_check = inspection.loaded;
    let preset_count = cfg_check
        .as_ref()
        .map_or(0, |loaded| loaded.config.presets.len());
    let mut env_error_details = BTreeMap::new();
    let default_routing_cfg = runtree_protocol::RoutingGlobalConfig::default();
    let runtime = cfg_check.as_ref().ok().map(|loaded| {
        RuntimeSnapshot::capture(
            &loaded.config,
            &ctx.repo_root,
            panes.as_deref().unwrap_or_default(),
            &routes,
        )
    });
    let empty_probe = SystemProcessSnapshot::default();
    let proc_probe_snap = runtime
        .as_ref()
        .map(RuntimeSnapshot::process_probe)
        .unwrap_or(&empty_probe);
    let mut tls_status = None;
    let (
        config_ok,
        config_err,
        link_warnings,
        env_warnings,
        detect_warnings,
        config_warnings,
        portability_warnings,
        missing_env_files_by_env,
        missing_env_templates,
        env_errors_by_env,
        unconfigured_envs,
        target_env_ok,
        skill_sync,
        runtime_env,
        proxy_port_check,
        proxy_port_conflict,
        proxy_permission_denied,
        service_checks,
        prereq_checks,
        service_check_env,
        wildcard_dns_ok,
        wildcard_dns_note,
        fresh_clone_hint,
        cookie_advisory,
        cookie_compact_warning,
    ) = match cfg_check {
        Ok(loaded) => {
            let target_env = env_sel
                .map(str::to_string)
                .unwrap_or_else(|| get_default_env_name(&loaded.config));

            let mut missing_by_env: BTreeMap<String, Vec<String>> = BTreeMap::new();
            let mut errors_by_env: BTreeMap<String, String> = BTreeMap::new();
            let mut unconfigured_by_env: BTreeMap<String, serde_json::Value> = BTreeMap::new();
            let mut target_resolved: Option<ResolvedDeployment> = None;

            if target_env.is_empty() && check_services {
                return Err(RuntreeError::new(
                    "SELECTION_REQUIRED",
                    "Choose the services to check.",
                    ExitCode::InvalidArgs,
                ).with_hint("Use `runtree doctor --services --select service=environment` (repeat --select for each provider) or run `runtree doctor` for repository checks."));
            }
            let mut profiles = BTreeSet::new();
            if !target_env.is_empty() {
                profiles.insert(&target_env);
            }
            profiles.extend(loaded.config.presets.keys());
            for env_key in profiles {
                let (allocated_ports, allocated_named_ports) = extract_live_allocated_ports(
                    &loaded.config,
                    &ctx.repo_root,
                    &target_wt.path,
                    env_key,
                    panes.as_deref().unwrap_or_default(),
                    &routes,
                );
                let mut inputs = ResolveOptions {
                    allocated_ports,
                    allocated_named_ports,
                    ..Default::default()
                };
                let resolution =
                    resolve_deployment(&loaded.config, target_wt, env_key, &ctx.repo_root, &inputs)
                        .and_then(|dep| {
                            if env_key == &target_env
                                && panes.is_some()
                                && dep.services.iter().any(|s| s.detect.is_some())
                            {
                                let observed =
                                    runtime.as_ref().expect("loaded config").evaluate(&dep);
                                RuntimeSnapshot::external_ports(
                                    &dep,
                                    &observed,
                                    &mut inputs,
                                    |_| true,
                                )?;
                                return resolve_deployment(
                                    &loaded.config,
                                    target_wt,
                                    env_key,
                                    &ctx.repo_root,
                                    &inputs,
                                );
                            }
                            Ok(dep)
                        });
                match resolution {
                    Ok(dep) => {
                        let mut missing_set: std::collections::BTreeSet<String> =
                            dep.missing_env_files.iter().cloned().collect();
                        for s in &dep.services {
                            for mf in &s.missing_env_files {
                                missing_set.insert(mf.clone());
                            }
                        }
                        if !missing_set.is_empty() {
                            missing_by_env
                                .insert(env_key.clone(), missing_set.into_iter().collect());
                        }
                        if env_key == &target_env {
                            target_resolved = Some(dep);
                        }
                    }
                    Err(err) => {
                        let is_expected_unconfigured = env_key != &target_env
                            && matches!(
                                err.code.as_str(),
                                "REQUIRED_ENV_MISSING" | "REQUIRED_ENV_FILE_MISSING"
                            );
                        if is_expected_unconfigured {
                            unconfigured_by_env.insert(
                                env_key.clone(),
                                json!({
                                    "code": err.code,
                                    "message": err.message,
                                    "details": err.details,
                                    "expectedLocally": true,
                                }),
                            );
                        } else {
                            errors_by_env.insert(env_key.clone(), err.message.clone());
                            env_error_details.insert(env_key.clone(), err);
                        }
                    }
                }
            }

            let target_ok = target_env.is_empty() || target_resolved.is_some();
            let link_warns = target_resolved
                .as_ref()
                .map(|r| r.link_warnings.clone())
                .unwrap_or_default();
            let env_warns = target_resolved
                .as_ref()
                .map(|r| r.env_warnings.clone())
                .unwrap_or_default();
            let detect_warns = target_resolved
                .as_ref()
                .map(|r| r.detect_warnings.clone())
                .unwrap_or_default();
            let mut config_warns = target_resolved
                .as_ref()
                .map(|r| r.config_warnings.clone())
                .unwrap_or_default();
            if let Some(ref dep) = target_resolved {
                let target_selections: runtree_protocol::Selections = dep
                    .services
                    .iter()
                    .map(|s| (s.id.clone(), s.environment.clone()))
                    .collect();
                for obs in runtree_core::inspect::selection_sharing_hazards(
                    &loaded.config,
                    &target_selections,
                ) {
                    if !config_warns.contains(&obs.message) {
                        config_warns.push(obs.message);
                    }
                }
            }
            let target_missing_templates = target_resolved
                .as_ref()
                .map(|r| r.missing_env_templates.clone())
                .unwrap_or_else(|| {
                    find_missing_env_template_pairs(&loaded.config, Path::new(&target_wt.path))
                });

            let reused = runtime
                .as_ref()
                .zip(target_resolved.as_ref())
                .filter(|_| check_services && panes.is_some())
                .map(|(snap, dep)| snap.external_services(dep))
                .unwrap_or_default();
            let svc_preflights: Option<Vec<ServicePreflightResult>> = if check_services {
                let caller_path = std::env::var("PATH").ok();
                Some(
                    target_resolved
                        .as_ref()
                        .map(|dep| {
                            dep.services
                                .iter()
                                .filter(|svc| svc.managed)
                                .map(|svc| {
                                    inspect_service_executable(
                                        &loaded.config,
                                        dep,
                                        svc,
                                        caller_path.as_deref(),
                                        reused.get(&svc.id).map(String::as_str),
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                )
            } else {
                None
            };

            let prereq_results = if check_services
                && (!loaded.config.prerequisites.is_empty()
                    || loaded
                        .config
                        .environments()
                        .any(|e| !e.prerequisites.is_empty()))
            {
                Some(
                    evaluate_prerequisites(
                        &loaded.config,
                        Path::new(&target_wt.path),
                        &repo_root,
                        &target_env,
                        &reused.keys().cloned().collect(),
                    )
                    .await,
                )
            } else {
                None
            };

            let skill_st = if loaded.selection.merged() {
                init::repo_config(&wt_path, &repo_root, &loaded.selection.paths)
                    .ok()
                    .map(|cfg| check_skill_sync(&wt_path, &cfg))
            } else if loaded.selection.repository_active {
                Some(check_skill_sync(&wt_path, &loaded.agent_config()))
            } else {
                None
            };
            let rt_env = detect_runtime_environment(&loaded.config.routing);
            let target = target_resolved.as_ref();
            let port = target
                .map(|d| d.routing_port)
                .unwrap_or_else(|| loaded.config.routing.effective_port());
            let bind_ip = target
                .map(|d| d.routing_bind.clone())
                .unwrap_or_else(|| rt_env.effective_bind.clone());
            let uses_proxy_mode = target.is_some_and(|dep| {
                dep.routing_enabled
                    && dep.services.iter().any(|svc| {
                        svc.route
                            .as_ref()
                            .is_some_and(|r| r.mode == RouteMode::Proxy)
                    })
            });
            if uses_proxy_mode
                && target.is_some_and(|d| d.routing_https && d.routing_cert.is_none())
            {
                tls_status = get_tls_status().ok();
            }
            let proxy_already_ours = uses_proxy_mode
                && daemon_info
                    .as_ref()
                    .map(|d| d.proxy_listening && d.proxy_port == Some(port))
                    .unwrap_or(false);
            let admission_error = target.filter(|_| uses_proxy_mode).and_then(|dep| {
                use runtree_daemon::proxy::{
                    check_listener, check_route_admission, listener_settings,
                };
                if let Some(active) = daemon_info.as_ref().and_then(|d| d.proxy_settings.as_ref())
                    && let Err(err) =
                        check_listener(active, &listener_settings(dep), !routes.is_empty())
                {
                    return Some(err);
                }
                dep.services.iter().find_map(|svc| {
                    let route = svc.route.as_ref().filter(|r| r.mode == RouteMode::Proxy)?;
                    let key = dep.service_key(svc);
                    check_route_admission(
                        &routes,
                        panes.as_deref().unwrap_or_default(),
                        &key,
                        &svc.id,
                        &route.hostname,
                        &route.paths,
                    )
                    .err()
                })
            });

            let (port_status, port_available, port_conflict, perm_denied, bind_err) = if !loaded
                .config
                .routing
                .enabled
            {
                ("disabled", true, false, false, None)
            } else if !uses_proxy_mode
                && target.is_some_and(|d| d.services.iter().any(|s| s.route.is_some()))
            {
                ("direct_mode", true, false, false, None)
            } else if !uses_proxy_mode {
                ("not_applicable", true, false, false, None)
            } else if let Some(err) = &admission_error {
                ("conflict", false, true, false, Some(err.message.clone()))
            } else if proxy_already_ours {
                ("owned_by_runtree", true, false, false, None)
            } else {
                match TcpListener::bind((bind_ip.as_str(), port)) {
                    Ok(_) => ("available", true, false, false, None),
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                        ("permission_denied", false, false, true, Some(e.to_string()))
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
                        if daemon_permission_denied.is_some() {
                            (
                                "unverified_in_use",
                                false,
                                false,
                                true,
                                Some(format!(
                                    "Port {port} is in use while the daemon socket is blocked by sandbox permissions — likely owned by the host runtree daemon; re-run unsandboxed to confirm"
                                )),
                            )
                        } else {
                            ("port_in_use", false, true, false, Some(e.to_string()))
                        }
                    }
                    Err(e) => ("bind_error", false, true, false, Some(e.to_string())),
                }
            };

            // Check OS wildcard `*.localhost` resolution only when proxy mode with `tld: localhost` is active.
            let (dns_ok, dns_note) = if uses_proxy_mode
                && loaded.config.routing.tld.eq_ignore_ascii_case("localhost")
            {
                let resolves = ("runtree-check.localhost", port)
                    .to_socket_addrs()
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
                if resolves {
                    (Some(true), None)
                } else {
                    (
                        Some(false),
                        Some(
                            "The OS resolver could not resolve `*.localhost`. Clients using system DNS may need a loopback mapping for the routed hostnames even if browsers work."
                                .to_string(),
                        ),
                    )
                }
            } else {
                (None, None)
            };

            // Non-failing browser cookie scope advisory for direct mode or opt-in proxy shareCookies
            let mut direct_hosts: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            let mut direct_route_count = 0usize;
            if let Some(ref dep) = target_resolved {
                for s in &dep.services {
                    if let Some(ref r) = s.route
                        && r.mode == RouteMode::Direct
                    {
                        direct_route_count += 1;
                        direct_hosts.insert(r.hostname.clone());
                    }
                }
            }
            let (cookie_note, cookie_compact_warning): (Option<String>, bool) =
                if direct_route_count > 0 {
                    let hosts = if direct_hosts.is_empty() {
                        loaded
                            .config
                            .routing
                            .host
                            .clone()
                            .unwrap_or_else(|| "localhost".into())
                    } else {
                        direct_hosts.into_iter().collect::<Vec<_>>().join(", ")
                    };
                    if direct_route_count == 1 {
                        (
                            Some(format!(
                                "Note: direct mode serves one routed service on `{hosts}`. If you run concurrent worktrees or additional services on `{hosts}`, browsers share cookies across ports (localStorage stays isolated per port)."
                            )),
                            false,
                        )
                    } else {
                        (
                            Some(format!(
                                "Direct mode on `{hosts}`: ports alone do not isolate cookies across services or worktrees on the same host. localStorage is origin-specific. Session reuse depends on browser policy and application state."
                            )),
                            true,
                        )
                    }
                } else if uses_proxy_mode && loaded.config.routing.share_cookies {
                    let shared_dom = format!(
                        "{}.{}",
                        runtree_core::worktrees::slugify(&loaded.config.project),
                        loaded.config.routing.tld
                    );
                    (
                        Some(format!(
                            "routing.shareCookies is enabled (rewriting eligible Set-Cookie headers to Domain={shared_dom}, skipping __Host- cookies). Session reuse depends on browser policy and application state."
                        )),
                        true,
                    )
                } else {
                    (None, false)
                };

            let clone_hint = if target_wt.is_main && !target_missing_templates.is_empty() {
                let selection = if target_env.is_empty() {
                    String::new()
                } else {
                    format!(" {}", selector_arg(&target_env))
                };
                let prefix = commands.for_worktree(Path::new(&target_wt.path));
                Some(format!(
                    "Preview missing environment files with `{prefix} wt setup --from-example{selection} --dry-run`. Omit --dry-run to apply the setup steps.",
                ))
            } else {
                None
            };

            (
                true,
                None,
                link_warns,
                env_warns,
                detect_warns,
                config_warns,
                loaded.portability_warnings,
                missing_by_env,
                target_missing_templates,
                errors_by_env,
                unconfigured_by_env,
                target_ok,
                skill_st,
                rt_env,
                json!({
                    "enabled": uses_proxy_mode,
                    "checked": uses_proxy_mode,
                    "mode": loaded.config.routing.mode,
                    "https": loaded.config.routing.https,
                    "bind": bind_ip,
                    "port": port,
                    "status": port_status,
                    "availableOrOwnedByRuntree": port_available,
                    "listening": proxy_already_ours,
                    "sandboxRestricted": perm_denied,
                    "error": bind_err,
                    "errorCode": admission_error.as_ref().map(|e| &e.code),
                    "hint": admission_error.as_ref().and_then(|e| e.hint.as_deref()),
                }),
                port_conflict,
                perm_denied,
                svc_preflights,
                prereq_results,
                (!target_env.is_empty()).then_some(target_env),
                dns_ok,
                dns_note,
                clone_hint,
                cookie_note,
                cookie_compact_warning,
            )
        }
        Err(e) => (
            false,
            Some(e),
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            false,
            None,
            detect_runtime_environment(&default_routing_cfg),
            json!({ "checked": false }),
            false,
            false,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            false,
        ),
    };

    let known_sandbox = daemon_permission_denied.is_some()
        || proxy_permission_denied
        || proc_probe_snap.probe_restricted
        || ctx.git_sandbox_restricted;
    let any_service_sandbox_restricted = service_checks
        .as_ref()
        .map(|list| list.iter().any(|s| s.sandbox_restricted))
        .unwrap_or(false);
    let sandbox_restricted = known_sandbox || any_service_sandbox_restricted;
    let sandbox_warning: Option<String> = if sandbox_restricted && service_checks.is_some() {
        let mut msg = "Running inside a restricted sandbox; service binary checks may be unreliable — re-run unsandboxed to verify.".to_string();
        if proc_probe_snap.probe_restricted {
            msg.push_str(" OS socket/process probing is also restricted, so external reuse detection may differ from an unsandboxed shell.");
        }
        Some(msg)
    } else if sandbox_restricted {
        let mut msg = if ctx.git_sandbox_restricted {
            "Running inside a restricted sandbox; main repo `.git/worktrees` metadata, daemon socket, or proxy port access is blocked — run unsandboxed for full worktree & daemon operations.".to_string()
        } else {
            "Running inside a restricted sandbox; daemon socket or proxy port access is blocked — run unsandboxed or pass --state-dir <writable-dir>.".to_string()
        };
        if let Some(ref pw) = proc_probe_snap.probe_warning {
            msg.push(' ');
            msg.push_str(pw);
        }
        Some(msg)
    } else {
        None
    };
    let services_all_ok = service_checks
        .as_ref()
        .map(|list| list.iter().all(|s| s.ok || s.sandbox_restricted))
        .unwrap_or(true);
    let prereqs_all_ok = prereq_checks
        .as_ref()
        .map(|list| list.iter().all(|p| p.ok || !p.required))
        .unwrap_or(true);
    let healthy =
        config_ok && target_env_ok && !proxy_port_conflict && services_all_ok && prereqs_all_ok;

    if compact {
        let target = service_check_env.as_deref().unwrap_or_default();
        let mut summary = output::DoctorSummary::default();
        if let Some(err) = config_err.as_ref() {
            let issue = summary.issue(true, &err.code, &err.message, err.hint.as_deref());
            issue.details = err.details.clone();
        } else {
            for (env_k, err) in &env_error_details {
                let blocking = env_k == target;
                let msg = if blocking {
                    err.message.clone()
                } else {
                    format!("{env_k}: {}", err.message)
                };
                let issue = summary.issue(blocking, &err.code, &msg, err.hint.as_deref());
                issue.selection = Some(env_k.clone());
            }
        }
        if proxy_port_conflict {
            summary.failure(
                proxy_port_check["errorCode"]
                    .as_str()
                    .unwrap_or("PROXY_PORT_CONFLICT"),
                proxy_port_check["error"]
                    .as_str()
                    .unwrap_or("Routing proxy port is in use"),
                proxy_port_check["hint"].as_str().or(Some(
                    "Check routing.port and stop the conflicting listener.",
                )),
            );
        }
        for svc in service_checks.iter().flatten().filter(|s| !s.ok) {
            let message = svc
                .error
                .as_deref()
                .unwrap_or("Service executable check failed");
            summary.issue(
                !svc.sandbox_restricted,
                "SERVICE_PREFLIGHT",
                &format!("{}: {message}", svc.service),
                svc.hint.as_deref(),
            );
        }
        for check in prereq_checks.iter().flatten().filter(|p| !p.ok) {
            let name = check.description.as_ref().unwrap_or(&check.id);
            let selection = check
                .selection
                .as_ref()
                .map(|s| format!("{s} · "))
                .unwrap_or_default();
            let error = check
                .error
                .as_deref()
                .unwrap_or("Prerequisite check failed");
            let issue = summary.issue(
                check.required,
                "PREREQUISITE_FAILED",
                &format!("{selection}{name}: {error}"),
                check.hint.as_deref(),
            );
            issue.check = Some(check.id.clone());
            issue.selection = check.selection.clone();
        }
        for check in prereq_checks
            .iter()
            .flatten()
            .filter(|p| p.ok && p.warning.is_some())
        {
            let name = check.description.as_ref().unwrap_or(&check.id);
            let selection = check
                .selection
                .as_ref()
                .map(|s| format!("{s} · "))
                .unwrap_or_default();
            let warning = check.warning.as_deref().unwrap_or_default();
            let issue = summary.issue(
                false,
                "PREREQUISITE_MAIN_FALLBACK",
                &format!("{selection}{name}: {warning}"),
                check.hint.as_deref(),
            );
            issue.check = Some(check.id.clone());
            issue.selection = check.selection.clone();
        }
        for (code, messages) in [
            ("LINK", &link_warnings),
            ("ENV", &env_warnings),
            ("DETECTION", &detect_warnings),
            ("CONFIG", &config_warnings),
            ("PORTABILITY", &portability_warnings),
            ("USER_CONFIG", &user_config_warnings),
        ] {
            for message in messages {
                summary.issue(false, code, message, None);
            }
        }
        for (code, message) in [
            ("SANDBOX", sandbox_warning),
            ("DNS", wildcard_dns_note),
            (
                "COOKIE_SCOPE",
                cookie_compact_warning.then_some(cookie_advisory).flatten(),
            ),
        ] {
            if let Some(message) = message {
                summary.issue(false, code, &message, None);
            }
        }
        if let Some(files) = missing_env_files_by_env.get(target) {
            summary.issue(
                false,
                "OPTIONAL_ENV_FILES_MISSING",
                &format!("Missing optional environment files: {}", files.join(", ")),
                None,
            );
        }
        if let Some(hint) = fresh_clone_hint {
            summary.issue(
                false,
                "SETUP_PENDING",
                "Some missing environment files have examples.",
                Some(&hint),
            );
        }
        if skill_sync.is_some_and(|s| s.exists && !s.in_sync) {
            summary.issue(
                false,
                "STALE_GUIDE",
                "The runtree guide needs an update.",
                Some("Run `runtree init --agents-only`."),
            );
        }
        summary.print(
            &target_wt.slug,
            target,
            preset_count,
            healthy,
            should_emit_json(json_flag),
        );
    } else if should_emit_json(json_flag) {
        let mut checks_obj = json!({
            "git": {
                "ok": git_version.is_some(),
                "isGitRepo": ctx.is_git_repo,
                "sandboxRestricted": ctx.git_sandbox_restricted,
                "mainRepoRoot": ctx.repo_root,
                "currentWorktree": {
                    "slug": ctx.current_worktree.slug,
                    "isMain": ctx.current_worktree.is_main,
                    "origin": ctx.current_worktree.origin,
                },
                "version": git_version,
            },
            "daemon": {
                "running": daemon_info.is_some(),
                "sandboxRestricted": daemon_permission_denied.is_some(),
                "error": daemon_permission_denied,
                "info": daemon_info,
            },
            "routingProxy": proxy_port_check,
            "processProbe": {
                "restricted": proc_probe_snap.probe_restricted,
                "warning": proc_probe_snap.probe_warning,
            },
            "tls": tls_status,
            "wildcardLocalhostDns": {
                "ok": wildcard_dns_ok,
                "note": wildcard_dns_note,
            },
            "config": {
                "ok": config_ok,
                "path": config_path_str,
                "sources": sources,
                "error": config_err.as_ref().map(|e| &e.message),
                "validPresets": preset_count,
            },
            "linkWarnings": link_warnings,
            "envWarnings": env_warnings,
            "detectWarnings": detect_warnings,
            "configWarnings": config_warnings,
            "portabilityWarnings": portability_warnings,
            "userConfigWarnings": user_config_warnings,
            "missingEnvFilesByEnv": missing_env_files_by_env,
            "missingEnvTemplates": missing_env_templates,
            "envErrorsByEnv": env_errors_by_env,
            "unconfiguredEnvs": unconfigured_envs,
            "freshCloneHint": fresh_clone_hint,
            "cookieScope": cookie_advisory,
            "agentSkill": skill_sync,
        });
        if let Some(err) = &config_err {
            checks_obj["config"]["diagnostic"] = json!(err);
        }
        if !env_error_details.is_empty() {
            checks_obj["envErrorDetailsByEnv"] = json!(env_error_details);
        }
        if let Some(ref svc_list) = service_checks
            && let Some(map) = checks_obj.as_object_mut()
        {
            map.insert("services".into(), serde_json::to_value(svc_list).unwrap());
        }
        if let Some(ref prereq_list) = prereq_checks
            && let Some(map) = checks_obj.as_object_mut()
        {
            map.insert(
                "prerequisites".into(),
                serde_json::to_value(prereq_list).unwrap(),
            );
        }
        print_json_status(
            healthy,
            json!({
                "version": VERSION,
                "healthy": healthy,
                "isGitRepo": ctx.is_git_repo,
                "runtime": runtime_env,
                "sandboxRestricted": sandbox_restricted,
                "sandboxWarning": sandbox_warning,
                "zeroExternalDependencies": true,
                "checks": checks_obj,
            }),
            &[],
        );
    } else {
        outln!("runtree doctor (v{VERSION})");
        outln!(
            "  {} git: {}{}",
            if git_version.is_some() && ctx.is_git_repo && !ctx.git_sandbox_restricted {
                "✓"
            } else if ctx.git_sandbox_restricted {
                "!"
            } else {
                "○"
            },
            git_version
                .as_deref()
                .unwrap_or("missing (optional in single-folder mode)"),
            if ctx.git_sandbox_restricted {
                " (linked worktree; main .git blocked by sandbox)"
            } else if !ctx.is_git_repo {
                " (non-git workspace)"
            } else {
                ""
            }
        );
        outln!(
            "  proxy bind: {}{}",
            runtime_env.effective_bind,
            runtime_env
                .public_url
                .as_ref()
                .map(|u| format!(", preview: {u}"))
                .unwrap_or_default()
        );
        outln!(
            "  {} daemon: {}",
            if daemon_info.is_some() {
                "✓"
            } else if daemon_permission_denied.is_some() {
                "!"
            } else {
                "○"
            },
            daemon_info
                .as_ref()
                .map(|d| format!(
                    "running (PID {}, {} panes, {} routes)",
                    d.pid, d.pane_count, d.route_count
                ))
                .or_else(|| {
                    daemon_permission_denied
                        .as_ref()
                        .map(|e| format!("permission denied ({e} — sandboxed shell?)"))
                })
                .unwrap_or_else(|| "idle (auto-starts on `runtree start` or `runtree`)".into())
        );
        if proxy_port_conflict {
            if let Some(hint) = proxy_port_check["hint"].as_str() {
                outln!(
                    "  ✖ {}. {hint}",
                    proxy_port_check["error"]
                        .as_str()
                        .unwrap_or("Proxy conflict")
                );
            } else {
                outln!(
                    "  ✖ routing proxy port is already in use by another process — configure a different `routing.port`"
                );
            }
        } else if proxy_permission_denied {
            let status_str = proxy_port_check
                .get("status")
                .and_then(|v| v.as_str())
                .unwrap_or("permission_denied");
            if status_str == "unverified_in_use" {
                outln!(
                    "  ! routing proxy port is in use (unverified — daemon socket blocked by sandbox; re-run unsandboxed to confirm)"
                );
            } else {
                outln!("  ! routing proxy port probe blocked by sandbox/OS permissions");
            }
        }
        outln!(
            "  {} config: {}",
            if config_ok { "✓" } else { "✖" },
            config_err
                .as_ref()
                .map(|e| e.message.as_str())
                .or(config_path_str.as_deref())
                .unwrap_or("not found")
        );
        if config_ok {
            outln!("  ✓ Valid presets: {preset_count}");
        } else if let Some(hint) = config_err.as_ref().and_then(|e| e.hint.as_deref()) {
            outln!("    → {hint}");
        }
        init::print_paths(&sources);
        if let Some(ref note) = wildcard_dns_note {
            outln!("  i dns: {note}");
        }
        if let Some(ref note) = cookie_advisory {
            outln!("  i cookies: {note}");
        }
        if let Some(ref svc_list) = service_checks {
            outln!(
                "  Service setup checks ({}):",
                service_check_env.as_deref().unwrap_or("default")
            );
            for s in svc_list {
                if s.ok {
                    let ver = s
                        .reuse
                        .as_deref()
                        .map(|v| format!(" ({v})"))
                        .unwrap_or_default();
                    let p = s.resolved_path.as_deref().unwrap_or(&s.binary);
                    outln!("    ✓ {:<14} -> {p}{ver}", s.service);
                    if let Some(hint) = &s.hint {
                        outln!("      {hint}");
                    }
                } else if s.sandbox_restricted {
                    outln!(
                        "    ! {:<14} -> {}",
                        s.service,
                        s.error
                            .as_deref()
                            .unwrap_or("blocked by sandbox permissions")
                    );
                } else {
                    outln!(
                        "    ✖ {:<14} -> {}",
                        s.service,
                        s.error.as_deref().unwrap_or("binary check failed")
                    );
                    if let Some(hint) = &s.hint {
                        outln!("      {hint}");
                    }
                }
            }
        }
        if let Some(ref prereq_list) = prereq_checks {
            outln!("  prerequisites:");
            for p in prereq_list {
                if p.status == "skipped" {
                    outln!(
                        "    ○ {:<14} skipped ({})",
                        p.id,
                        p.hint.as_deref().unwrap_or("reused external service")
                    );
                } else if p.ok {
                    if let Some(ref warn) = p.warning {
                        outln!("    ! {:<14} ok ({}ms) — {warn}", p.id, p.duration_ms);
                        if let Some(ref hint) = p.hint {
                            outln!("        hint: {hint}");
                        }
                    } else {
                        outln!("    ✓ {:<14} ok ({}ms)", p.id, p.duration_ms);
                    }
                } else {
                    let icon = if p.required { "✖" } else { "!" };
                    outln!(
                        "    {icon} {:<14} {}",
                        p.selection
                            .as_ref()
                            .map_or_else(|| p.id.clone(), |s| format!("{s} · {}", p.id)),
                        p.error.as_deref().unwrap_or("prerequisite check failed")
                    );
                    if let Some(ref hint) = p.hint {
                        outln!("        hint: {hint}");
                    }
                }
            }
        }
        if let Some(warn) = sandbox_warning {
            outln!("  ! sandbox: {warn}");
        }
        for w in &link_warnings {
            outln!("  ! link warning: {w}");
        }
        for w in &env_warnings {
            outln!("  ! env warning: {w}");
        }
        for w in &detect_warnings {
            outln!("  ! detect warning: {w}");
        }
        for w in &config_warnings {
            outln!("  ! config warning: {w}");
        }
        for w in &portability_warnings {
            outln!("  ! portability warning: {w}");
        }
        for w in &user_config_warnings {
            outln!("  ! user config warning: {w}");
        }
        for (dst, tpl) in &missing_env_templates {
            outln!(
                "  i `{dst}` is missing. Use `runtree wt setup --from-example` to create it from `{tpl}`."
            );
        }
        for (env_k, files) in &missing_env_files_by_env {
            outln!(
                "  i Missing optional environment files ({env_k}): {}",
                files.join(", ")
            );
        }
        if let Some(ref hint) = fresh_clone_hint {
            outln!("  → {hint}");
        }
        for (env_k, err_msg) in &env_errors_by_env {
            let icon = if service_check_env.as_deref() == Some(env_k.as_str()) {
                "✖"
            } else {
                "i"
            };
            outln!("  {icon} Environment error ({env_k}): {err_msg}");
            if let Some(hint) = env_error_details.get(env_k).and_then(|e| e.hint.as_deref()) {
                outln!("    → {hint}");
            }
        }
        for (env_k, info) in &unconfigured_envs {
            let msg = info
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("missing environment settings");
            outln!("  i {env_k}: {msg}. Check this preset with `runtree doctor -p {env_k}`.");
        }
        if let Some(sk) = skill_sync
            && sk.exists
            && !sk.in_sync
        {
            outln!("  ! Update {} with `runtree init --agents-only`.", sk.path);
        }
    }

    Ok(if healthy {
        ExitCode::Ok
    } else {
        ExitCode::GeneralError
    })
}

fn task_phases(env: &runtree_protocol::EnvironmentConfig) -> [(&'static str, &[String]); 3] {
    [
        ("prepare", &env.prepare),
        ("beforeStart", &env.before_start),
        ("afterReady", &env.after_ready),
    ]
}

fn task_preview(config: &RuntreeConfig, ids: &[&str]) -> Vec<serde_json::Value> {
    ids.iter()
        .map(|&id| {
            let t = &config.tasks[id];
            json!({"taskId":id,"scope":t.scope,"status":"planned",
            "watch": t.watch,"interval": t.interval,
            "check": t.check.as_ref().map(|_|"unevaluated")})
        })
        .collect()
}

async fn handle_wt_cmd(
    ctx: &RepoContext,
    explicit_cfg: Option<&Path>,
    target: &WorktreeInfo,
    action: WtCommands,
    selector: Option<&str>,
    json_flag: bool,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    if !ctx.is_git_repo {
        return Err(RuntreeError::new(
            "NOT_A_GIT_REPO",
            format!("Not inside a git repository: {}", ctx.repo_root),
            ExitCode::InvalidArgs,
        )
        .with_hint("Initialize git (`git init`) to manage parallel worktrees with `runtree wt`."));
    }
    let wt_path = PathBuf::from(&target.path);
    let repo_root = PathBuf::from(&ctx.repo_root);

    let require_unrestricted_git = |op: &str| -> RuntreeResult<()> {
        if ctx.git_sandbox_restricted {
            return Err(RuntreeError::new(
                "SANDBOX_GIT_BLOCKED",
                format!(
                    "Cannot run `runtree wt {op}` inside a restricted sandbox: git worktree metadata in {} is blocked.",
                    ctx.repo_root
                ),
                ExitCode::GeneralError,
            )
            .with_detail("sandboxRestricted", json!(true))
            .with_detail("mainRepoRoot", json!(ctx.repo_root))
            .with_detail("currentWorktree", json!(ctx.current_worktree))
            .with_hint(
                "Re-run unsandboxed so git can access the main repository's `.git/worktrees` directory.",
            ));
        }
        Ok(())
    };

    match action {
        WtCommands::List { disk } => {
            require_unrestricted_git("list")?;
            let mut disk_by_slug: BTreeMap<String, serde_json::Value> = BTreeMap::new();
            let mut total_apparent_bytes: u64 = 0;
            let mut total_allocated_bytes: u64 = 0;

            for wt in &ctx.worktrees {
                if disk {
                    let (apparent, allocated) = if Path::new(&wt.path).is_dir() {
                        disk_usage_bytes(Path::new(&wt.path))
                    } else {
                        (0, 0)
                    };
                    total_apparent_bytes = total_apparent_bytes.saturating_add(apparent);
                    total_allocated_bytes = total_allocated_bytes.saturating_add(allocated);
                    disk_by_slug.insert(
                        wt.slug.clone(),
                        json!({
                            "apparentBytes": apparent,
                            "allocatedBytes": allocated,
                        }),
                    );
                }
            }
            if should_emit_json(json_flag) {
                let mut payload = json!({ "worktrees": ctx.worktrees });
                if let Some(map) = payload.as_object_mut()
                    && disk
                {
                    map.insert("diskBySlug".into(), json!(disk_by_slug));
                    map.insert("totalApparentBytes".into(), json!(total_apparent_bytes));
                    map.insert("totalAllocatedBytes".into(), json!(total_allocated_bytes));
                }
                print_json_ok(payload, &[]);
            } else {
                for wt in &ctx.worktrees {
                    let cur = if wt.path == ctx.current_worktree_path {
                        "*"
                    } else {
                        " "
                    };
                    let disk_col = if disk {
                        let d = disk_by_slug.get(&wt.slug);
                        let apparent = d.and_then(|v| v["apparentBytes"].as_u64()).unwrap_or(0);
                        let allocated = d.and_then(|v| v["allocatedBytes"].as_u64()).unwrap_or(0);
                        format!(
                            "  [{:>9} / {:>9} on disk]",
                            format_bytes_human(apparent),
                            format_bytes_human(allocated)
                        )
                    } else {
                        String::new()
                    };
                    outln!(
                        "{cur} {:<24} [{:<11}] {}{}",
                        wt.slug,
                        wt.origin.as_str(),
                        wt.path,
                        disk_col
                    );
                }
                if disk && !ctx.worktrees.is_empty() {
                    outln!(
                        "Total across {} worktree(s): {} apparent / {} allocated on disk",
                        ctx.worktrees.len(),
                        format_bytes_human(total_apparent_bytes),
                        format_bytes_human(total_allocated_bytes)
                    );
                }
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::Setup {
            services,
            yes,
            force,
            from_example,
            only,
            dry_run,
            compact,
        } => {
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            let catalog = runtree_core::composition::catalog(&loaded.config);
            let plan = match (selector, services.is_empty()) {
                (Some(_), false) => {
                    return Err(RuntreeError::new(
                        "SELECTION_CONFLICT",
                        "Specify a single selection",
                        ExitCode::InvalidArgs,
                    ));
                }
                (Some(s), true) => Some(catalog.resolve(s)?),
                (None, false) => Some(catalog.compose(&target::composition_request(
                    &catalog,
                    None,
                    services,
                    vec![],
                )?)?),
                _ => None,
            };
            if !dry_run
                && !yes
                && let Some(ref p) = plan
                && !p.protected.is_empty()
            {
                let choices = p.key().replace(',', " ");
                return Err(RuntreeError::new(
                    "CONFIRMATION_REQUIRED",
                    "This setup requires confirmation. Pass --yes to continue.",
                    ExitCode::ConfirmationRequired,
                )
                .with_detail("protected", json!(p.protected))
                .with_hint(format!(
                    "Review with `--dry-run`, or if authorized run `runtree wt setup {choices} {} --yes`.",
                    worktree_arg(&target.path)
                )));
            }
            let step_filter = match only {
                Some(ref raw) => Some(HydrateStepFilter::parse(raw).map_err(|msg| {
                    RuntreeError::new("INVALID_ARGS", msg, ExitCode::InvalidArgs)
                })?),
                None => None,
            };
            let res = hydrate_worktree(
                ctx,
                &loaded.config,
                Some(&loaded.config_path),
                target,
                &HydrateOptions {
                    force,
                    only: step_filter,
                    dry_run,
                    progress: output::stderr_progress_sink(!should_emit_json(json_flag) && !quiet),
                    allow_main: true,
                    from_example,
                },
            )?;
            let mut payload = serde_json::to_value(&res).unwrap();
            if let Some(plan) = &plan
                && step_filter.is_none()
            {
                let ids = plan.preparation(&loaded.config);
                payload["selections"] = json!(plan.selections);
                payload["protected"] = json!(plan.protected);
                if !plan.contexts.is_empty() {
                    payload["contexts"] = json!(plan.contexts);
                }
                payload["prepare"] = if dry_run {
                    json!(task_preview(&loaded.config, &ids))
                } else {
                    json!(
                        runtree_daemon::orchestrator::prepare_selection(
                            ctx,
                            &loaded.config,
                            target,
                            plan
                        )
                        .await?
                    )
                };
                if !should_emit_json(json_flag) && !quiet {
                    for task in payload["prepare"].as_array().unwrap() {
                        outln!("  task {} {}", task["taskId"], task["status"]);
                    }
                }
            }
            let choices = plan
                .as_ref()
                .map(|plan| plan.key().replace(',', " "))
                .unwrap_or_else(|| "-i".into());
            let next_actions = vec![format!(
                "runtree start {choices} {}",
                worktree_arg(&target.path)
            )];
            if should_emit_json(json_flag) {
                if compact {
                    let mut compact_payload = output::compact_setup(&res);
                    compact_payload["compact"] = json!(true);
                    compact_payload["worktree"] = json!(res.worktree_slug);
                    if let Some(sel) = payload.get("selections") {
                        compact_payload["selections"] = sel.clone();
                    }
                    if let Some(prep) = payload.get("prepare") {
                        compact_payload["prepare"] = prep.clone();
                    }
                    print_json_ok(compact_payload, &next_actions);
                } else {
                    print_json_ok(payload, &next_actions);
                }
            } else if !quiet {
                match res.status.as_str() {
                    "skipped-main" => {
                        outln!(
                            "`{}` is the main checkout. There are no files to bring over.",
                            res.worktree_slug
                        );
                    }
                    "not-configured" => {
                        outln!(
                            "No files to prepare. Use --from-example to create missing environment files from examples."
                        );
                    }
                    "already-hydrated" => {
                        outln!("No files changed in worktree `{}`.", res.worktree_slug);
                    }
                    "dry-run" => {
                        outln!(
                            "File setup preview for `{}`: {}",
                            res.worktree_slug,
                            if res.hydrated {
                                "no file changes planned"
                            } else {
                                "changes planned"
                            }
                        );
                        if !res.would_init_from_example.is_empty() {
                            outln!(
                                "  would create from examples: {}",
                                res.would_init_from_example.join(", ")
                            );
                        }
                        if !res.would_copy.is_empty() {
                            outln!(
                                "  would copy ({}): {}",
                                res.copy_source,
                                res.would_copy.join(", ")
                            );
                        }
                        if !res.would_clone.is_empty() {
                            outln!("  would clone: {}", res.would_clone.join(", "));
                        }
                        if !res.clone_skipped_unsupported.is_empty() {
                            outln!(
                                "  can't clone on this filesystem: {}",
                                res.clone_skipped_unsupported.join(", ")
                            );
                        }
                        if !res.would_symlink.is_empty() {
                            outln!("  would symlink: {}", res.would_symlink.join(", "));
                        }
                        if !res.git_visibility.is_empty() {
                            for issue in &res.git_visibility {
                                outln!(
                                    "  git visibility ({}): {} [{}]",
                                    issue.operation,
                                    issue.path,
                                    issue.status
                                );
                            }
                        }
                        if !res.skipped_existing.is_empty() {
                            outln!("  would skip existing: {}", res.skipped_existing.join(", "));
                        }
                        if !res.missing_sources.is_empty() {
                            outln!(
                                "  missing in the main checkout: {}",
                                res.missing_sources.join(", ")
                            );
                        }
                        for w in &res.warnings {
                            outln!("  ⚠ warning: {w}");
                        }
                    }
                    _ => {
                        outln!(
                            "File setup for worktree `{}` ({}ms):",
                            res.worktree_slug,
                            res.duration_ms
                        );
                        if !res.initialized_from_example.is_empty() {
                            outln!(
                                "  created from examples: {}",
                                res.initialized_from_example.join(", ")
                            );
                        }
                        if !res.copied.is_empty() {
                            outln!("  copied ({}): {}", res.copy_source, res.copied.join(", "));
                        }
                        if !res.cloned.is_empty() {
                            outln!("  cloned: {}", res.cloned.join(", "));
                        }
                        if !res.clone_skipped_unsupported.is_empty() {
                            outln!(
                                "  skipped because this filesystem can't clone: {}",
                                res.clone_skipped_unsupported.join(", ")
                            );
                        }
                        if !res.symlinked.is_empty() {
                            outln!("  symlinked: {}", res.symlinked.join(", "));
                        }
                        if !res.skipped_existing.is_empty() {
                            outln!("  skipped existing: {}", res.skipped_existing.join(", "));
                        }
                        if !res.missing_sources.is_empty() {
                            outln!(
                                "  missing in the main checkout: {}",
                                res.missing_sources.join(", ")
                            );
                        }
                        for w in &res.warnings {
                            outln!("  ⚠ warning: {w}");
                        }
                    }
                }
                outln!("Next: {}", next_actions[0]);
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::New {
            branch,
            from,
            base_dir,
        } => {
            require_unrestricted_git("new")?;
            let loaded = load_config(&wt_path, &repo_root, explicit_cfg)?;
            let created = create_worktree(
                ctx,
                &loaded.config,
                Some(&loaded.config_path),
                &branch,
                from.as_deref(),
                base_dir.as_deref(),
            )?;
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "worktree": created.worktree,
                        "copied": created.copied,
                        "cloned": created.cloned,
                        "symlinked": created.symlinked,
                    }),
                    &[format!(
                        "runtree start -i {}",
                        worktree_arg(&created.worktree.path)
                    )],
                );
            } else if !quiet {
                outln!(
                    "✓ Created worktree `{}` at {}",
                    created.worktree.slug,
                    created.worktree.path
                );
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::Rm { worktree, force } => {
            require_unrestricted_git("rm")?;
            let target = resolve_worktree(ctx, Some(&worktree))?;
            let loaded_cfg = load_config(Path::new(&target.path), &repo_root, explicit_cfg).ok();
            stop_all_deployments(
                ctx,
                Some(&target.path),
                &StopOptions {
                    force,
                    ..Default::default()
                },
            )
            .await?;
            let ctx_c = ctx.clone();
            let cfg_c = loaded_cfg.as_ref().map(|l| l.config.clone());
            let target_c = target.clone();
            let pre_remove_ran = tokio::task::spawn_blocking(move || {
                remove_worktree(&ctx_c, cfg_c.as_ref(), &target_c, force)
            })
            .await
            .map_err(|e| {
                RuntreeError::new(
                    "WORKTREE_REMOVE_ERROR",
                    format!("Worktree removal task failed: {e}"),
                    ExitCode::GeneralError,
                )
            })??;
            if should_emit_json(json_flag) {
                print_json_ok(
                    json!({
                        "removed": target.slug,
                        "path": target.path,
                        "preRemoveRan": pre_remove_ran,
                    }),
                    &[],
                );
            } else if !quiet {
                outln!("✓ Removed worktree `{}` ({})", target.slug, target.path);
            }
            Ok(ExitCode::Ok)
        }
        WtCommands::Gc {
            dry_run,
            prune_git,
            stale,
            force,
        } => {
            require_unrestricted_git("gc")?;
            let stale_threshold_secs = match stale.as_deref() {
                Some(raw) => Some(parse_age_duration_secs(raw)?),
                None => None,
            };
            let loaded_cfg = load_config(&wt_path, &repo_root, explicit_cfg).ok();

            let live_slugs: std::collections::BTreeSet<String> = ctx
                .worktrees
                .iter()
                .filter(|w| Path::new(&w.path).is_dir())
                .map(|w| w.slug.clone())
                .collect();

            struct OrphanWorktree {
                slug: String,
                path: String,
                slot: u32,
                has_stamp: bool,
                orphan_pane_ids: Vec<String>,
            }

            let mut orphans: BTreeMap<String, OrphanWorktree> = BTreeMap::new();

            // 1. Stale cleanup records in `~/.runtree/worktrees/*.json` whose directories vanished
            for rec in list_worktree_states_for_repo(&ctx.repo_root) {
                if rec.worktree_path != ctx.repo_root && !Path::new(&rec.worktree_path).is_dir() {
                    orphans.insert(
                        rec.worktree_slug.clone(),
                        OrphanWorktree {
                            slug: rec.worktree_slug,
                            path: rec.worktree_path,
                            slot: rec.slot,
                            has_stamp: true,
                            orphan_pane_ids: vec![],
                        },
                    );
                }
            }

            // 2. Leaked numeric slots in `~/.runtree/state.json` not belonging to any live worktree
            for (slug, slot) in list_worktree_slots_for_repo(&ctx.repo_root) {
                if !live_slugs.contains(&slug) {
                    orphans
                        .entry(slug.clone())
                        .and_modify(|o| {
                            if o.slot == 0 {
                                o.slot = slot;
                            }
                        })
                        .or_insert(OrphanWorktree {
                            slug,
                            path: String::new(),
                            slot,
                            has_stamp: false,
                            orphan_pane_ids: vec![],
                        });
                }
            }

            // 3. Live daemon panes belonging to deleted worktree directories
            let mut daemon_client = DaemonClient::try_connect().await?;
            let (all_panes, runs) = match daemon_client.as_mut() {
                Some(c) => {
                    if !dry_run {
                        c.ensure_compatible().await?;
                    }
                    (c.list_panes().await?, c.ping().await?.runs)
                }
                None => (vec![], vec![]),
            };
            for pane in &all_panes {
                if pane.repo_root == ctx.repo_root
                    && pane.scope != ServiceScope::Repository
                    && !Path::new(&pane.worktree_path).is_dir()
                {
                    orphans
                        .entry(pane.worktree_slug.clone())
                        .and_modify(|o| {
                            if o.path.is_empty() {
                                o.path = pane.worktree_path.clone();
                            }
                            o.orphan_pane_ids.push(pane.pane_id.clone());
                        })
                        .or_insert(OrphanWorktree {
                            slug: pane.worktree_slug.clone(),
                            path: pane.worktree_path.clone(),
                            slot: 0,
                            has_stamp: false,
                            orphan_pane_ids: vec![pane.pane_id.clone()],
                        });
                }
            }

            let mut cleaned_reports: Vec<serde_json::Value> = Vec::new();
            let post_remove_progress =
                output::stderr_progress_sink(!should_emit_json(json_flag) && !quiet);

            let shared_lock =
                runtree_protocol::DeploymentKey::shared_operation_lock(&ctx.repo_root);
            for orphan in orphans.values() {
                if dry_run {
                    let would_run_post_remove = loaded_cfg
                        .as_ref()
                        .map(|l| l.config.worktree.post_remove.clone())
                        .unwrap_or_default();
                    cleaned_reports.push(json!({
                        "slug": orphan.slug,
                        "path": if orphan.path.is_empty() { serde_json::Value::Null } else { json!(orphan.path) },
                        "slot": orphan.slot,
                        "hasStamp": orphan.has_stamp,
                        "orphanPanes": orphan.orphan_pane_ids.len(),
                        "wouldRunPostRemove": would_run_post_remove,
                    }));
                    continue;
                }

                let mut stopped_panes = 0usize;
                if let Some(ref mut client) = daemon_client {
                    client.acquire_op_lock(&shared_lock, "gc", 0).await?;
                    for pid in &orphan.orphan_pane_ids {
                        if client.close_pane(pid).await.is_ok() {
                            stopped_panes += 1;
                        }
                    }
                }

                let mut stopped_shared_services: Vec<String> = Vec::new();
                if !orphan.path.is_empty() {
                    let affected =
                        release_all_shared_owners_for_worktree(&ctx.repo_root, &orphan.path)?;
                    for (env_name, service_id, remaining) in affected {
                        if remaining.is_empty()
                            && let Some(ref mut client) = daemon_client
                        {
                            let shared_pane_ids: Vec<String> = all_panes
                                .iter()
                                .filter(|p| {
                                    p.repo_root == ctx.repo_root
                                        && p.scope == ServiceScope::Repository
                                        && p.env_name == env_name
                                        && p.service_id == service_id
                                })
                                .map(|p| p.pane_id.clone())
                                .collect();
                            if !shared_pane_ids.is_empty() {
                                for spid in shared_pane_ids {
                                    let _ = client.close_pane(&spid).await;
                                }
                                stopped_shared_services.push(format!("{service_id}@{env_name}"));
                            }
                        }
                    }
                }

                if let Some(ref mut client) = daemon_client {
                    client.release_op_lock(&shared_lock).await?;
                }
                let post_remove_ran = if let Some(ref loaded) = loaded_cfg {
                    let cfg_c = loaded.config.clone();
                    let repo_root_c = ctx.repo_root.clone();
                    let slug_c = orphan.slug.clone();
                    let path_c = orphan.path.clone();
                    let slot = orphan.slot;
                    let progress_c = post_remove_progress.clone();
                    tokio::task::spawn_blocking(move || {
                        run_post_remove_hooks(
                            &cfg_c,
                            &repo_root_c,
                            &slug_c,
                            &path_c,
                            slot,
                            &progress_c,
                        )
                    })
                    .await
                    .map_err(|e| {
                        RuntreeError::new(
                            "HOOK_EXEC_ERROR",
                            format!("postRemove hook task failed: {e}"),
                            ExitCode::GeneralError,
                        )
                    })??
                } else {
                    vec![]
                };

                release_worktree_slot(&ctx.repo_root, &orphan.slug);
                if !orphan.path.is_empty() {
                    remove_worktree_state(&orphan.path);
                }

                cleaned_reports.push(json!({
                    "slug": orphan.slug,
                    "path": if orphan.path.is_empty() { serde_json::Value::Null } else { json!(orphan.path) },
                    "slotReleased": orphan.slot,
                    "stoppedPanes": stopped_panes,
                    "stoppedSharedServices": stopped_shared_services,
                    "postRemoveRan": post_remove_ran,
                }));
            }

            // 4. Optional stale linked-worktree sweep (`--stale <AGE>`)
            let mut stale_candidates: Vec<serde_json::Value> = Vec::new();
            let mut stale_removed: Vec<serde_json::Value> = Vec::new();
            let mut stale_skipped: Vec<serde_json::Value> = Vec::new();
            let mut reclaimed_bytes: u64 = 0;
            let mut reclaimed_apparent_bytes: u64 = 0;

            if let Some(threshold_secs) = stale_threshold_secs {
                let main_root_path = Path::new(&ctx.repo_root);
                for wt in &ctx.worktrees {
                    if wt.is_main || !Path::new(&wt.path).is_dir() {
                        continue;
                    }
                    let age_secs =
                        inspect_worktree_activity_age_secs(Path::new(&wt.path)).unwrap_or(0);
                    if age_secs < threshold_secs {
                        continue;
                    }

                    if wt.path == ctx.current_worktree_path && !force {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "current-worktree",
                        }));
                        continue;
                    }

                    let active_panes: Vec<String> = all_panes
                        .iter()
                        .filter(|p| {
                            p.repo_root == ctx.repo_root
                                && p.scope != ServiceScope::Repository
                                && p.worktree_path == wt.path
                        })
                        .map(|p| p.pane_id.clone())
                        .collect();
                    let has_run = runs.iter().any(|run| {
                        run.key.repo_root == ctx.repo_root
                            && run.key.worktree_path.as_ref() == Some(&wt.path)
                    });
                    if (has_run || !active_panes.is_empty()) && !force {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "active-services",
                            "activePanes": active_panes.len(),
                        }));
                        continue;
                    }

                    let (is_clean, has_unpushed) =
                        inspect_worktree_git_cleanliness(Path::new(&wt.path), Some(main_root_path));
                    if !force && !is_clean {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "dirty-working-tree",
                        }));
                        continue;
                    }
                    if !force && has_unpushed {
                        stale_skipped.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "reason": "unpushed-commits",
                        }));
                        continue;
                    }

                    let loaded_cfg =
                        load_config(Path::new(&wt.path), &repo_root, explicit_cfg).ok();
                    let (apparent_bytes, allocated_bytes) = disk_usage_bytes(Path::new(&wt.path));
                    if dry_run {
                        let would_run_pre_remove = loaded_cfg
                            .as_ref()
                            .map(|l| l.config.worktree.pre_remove.clone())
                            .unwrap_or_default();
                        stale_candidates.push(json!({
                            "slug": wt.slug,
                            "path": wt.path,
                            "ageSecs": age_secs,
                            "apparentBytes": apparent_bytes,
                            "allocatedBytes": allocated_bytes,
                            "isClean": is_clean,
                            "hasUnpushedCommits": has_unpushed,
                            "wouldRunPreRemove": would_run_pre_remove,
                        }));
                        continue;
                    }

                    if force
                        && (has_run || !active_panes.is_empty())
                        && let Some(client) = daemon_client.as_mut()
                    {
                        // Do not hold `shared_lock` across `stop_all_deployments`, which acquires
                        // the repository lock on its own daemon connection.
                        stop_all_deployments(
                            ctx,
                            Some(&wt.path),
                            &StopOptions {
                                force,
                                ..Default::default()
                            },
                        )
                        .await?;
                        // A manually opened pane can outlive its run record.
                        client.acquire_op_lock(&shared_lock, "gc", 0).await?;
                        let close_res: RuntreeResult<()> = async {
                            for pane in client.list_panes().await? {
                                if active_panes.contains(&pane.pane_id) {
                                    client.close_pane(&pane.pane_id).await?;
                                }
                            }
                            Ok(())
                        }
                        .await;
                        let _ = client.release_op_lock(&shared_lock).await;
                        close_res?;
                    }

                    let ctx_c = ctx.clone();
                    let cfg_c = loaded_cfg.as_ref().map(|l| l.config.clone());
                    let wt_c = wt.clone();
                    let rm_res = tokio::task::spawn_blocking(move || {
                        remove_worktree(&ctx_c, cfg_c.as_ref(), &wt_c, force)
                    })
                    .await
                    .unwrap_or_else(|e| {
                        Err(RuntreeError::new(
                            "WORKTREE_REMOVE_ERROR",
                            format!("Worktree removal task failed: {e}"),
                            ExitCode::GeneralError,
                        ))
                    });
                    match rm_res {
                        Ok(pre_remove_ran) => {
                            reclaimed_bytes = reclaimed_bytes.saturating_add(allocated_bytes);
                            reclaimed_apparent_bytes =
                                reclaimed_apparent_bytes.saturating_add(apparent_bytes);
                            stale_removed.push(json!({
                                "slug": wt.slug,
                                "path": wt.path,
                                "ageSecs": age_secs,
                                "apparentBytes": apparent_bytes,
                                "allocatedBytes": allocated_bytes,
                                "preRemoveRan": pre_remove_ran,
                            }));
                        }
                        Err(err) => {
                            stale_skipped.push(json!({
                                "slug": wt.slug,
                                "path": wt.path,
                                "ageSecs": age_secs,
                                "reason": err.code,
                                "message": err.message,
                            }));
                        }
                    }
                }
            }

            let mut git_pruned = false;
            if prune_git && !dry_run {
                prune_git_worktrees(&repo_root)?;
                git_pruned = true;
            }

            if should_emit_json(json_flag) {
                let mut payload = json!({
                    "dryRun": dry_run,
                    "cleanedCount": cleaned_reports.len(),
                    "orphans": cleaned_reports,
                    "gitPruned": git_pruned,
                });
                if let Some(threshold_secs) = stale_threshold_secs
                    && let Some(map) = payload.as_object_mut()
                {
                    map.insert("staleThresholdSecs".into(), json!(threshold_secs));
                    map.insert("staleCandidates".into(), json!(stale_candidates));
                    map.insert("staleRemoved".into(), json!(stale_removed));
                    map.insert("staleSkipped".into(), json!(stale_skipped));
                    map.insert("reclaimedBytes".into(), json!(reclaimed_bytes));
                    map.insert(
                        "reclaimedApparentBytes".into(),
                        json!(reclaimed_apparent_bytes),
                    );
                }
                print_json_ok(payload, &[]);
            } else if !quiet {
                let has_stale_activity = !stale_candidates.is_empty()
                    || !stale_removed.is_empty()
                    || !stale_skipped.is_empty();
                if cleaned_reports.is_empty() && !has_stale_activity {
                    outln!(
                        "No orphaned{} worktree state found{}.",
                        if stale_threshold_secs.is_some() {
                            " or stale"
                        } else {
                            ""
                        },
                        if git_pruned {
                            " (ran `git worktree prune`)"
                        } else {
                            ""
                        }
                    );
                } else {
                    if !cleaned_reports.is_empty() {
                        if dry_run {
                            outln!(
                                "Dry run — found {} orphaned worktree(s) to clean:",
                                cleaned_reports.len()
                            );
                            for rep in &cleaned_reports {
                                outln!(
                                    "  • {} (slot {}, {} orphan pane(s))",
                                    rep["slug"].as_str().unwrap_or("?"),
                                    rep["slot"].as_u64().unwrap_or(0),
                                    rep["orphanPanes"].as_u64().unwrap_or(0)
                                );
                            }
                        } else {
                            outln!(
                                "✓ Cleaned {} orphaned worktree(s){}:",
                                cleaned_reports.len(),
                                if git_pruned {
                                    " and ran `git worktree prune`"
                                } else {
                                    ""
                                }
                            );
                            for rep in &cleaned_reports {
                                outln!(
                                    "  • {} (stopped {} pane(s), released slot {})",
                                    rep["slug"].as_str().unwrap_or("?"),
                                    rep["stoppedPanes"].as_u64().unwrap_or(0),
                                    rep["slotReleased"].as_u64().unwrap_or(0)
                                );
                            }
                        }
                    }
                    if dry_run && !stale_candidates.is_empty() {
                        outln!(
                            "Dry run — found {} stale worktree(s) eligible for removal:",
                            stale_candidates.len()
                        );
                        for cand in &stale_candidates {
                            outln!(
                                "  • {} ({} / {} on disk)",
                                cand["slug"].as_str().unwrap_or("?"),
                                format_bytes_human(cand["apparentBytes"].as_u64().unwrap_or(0)),
                                format_bytes_human(cand["allocatedBytes"].as_u64().unwrap_or(0))
                            );
                        }
                    } else if !stale_removed.is_empty() {
                        outln!(
                            "✓ Removed {} stale worktree(s) (reclaimed {} on disk / {} apparent):",
                            stale_removed.len(),
                            format_bytes_human(reclaimed_bytes),
                            format_bytes_human(reclaimed_apparent_bytes)
                        );
                        for rem in &stale_removed {
                            outln!(
                                "  • {} ({})",
                                rem["slug"].as_str().unwrap_or("?"),
                                rem["path"].as_str().unwrap_or("")
                            );
                        }
                    }
                    if !stale_skipped.is_empty() {
                        outln!("Skipped {} stale worktree(s):", stale_skipped.len());
                        for skip in &stale_skipped {
                            outln!(
                                "  • {} ({})",
                                skip["slug"].as_str().unwrap_or("?"),
                                skip["reason"].as_str().unwrap_or("protected")
                            );
                        }
                    }
                }
            }
            Ok(ExitCode::Ok)
        }
    }
}

fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Streams ANSI-colored `[service]` prefixed live logs from all runner panes in the foreground
/// and shuts the deployment down cleanly on `SIGINT` or `SIGTERM` (Docker/CI/sandbox friendly).
#[allow(clippy::too_many_arguments)]
async fn run_foreground_log_stream(
    ctx: &RepoContext,
    config: &RuntreeConfig,
    config_path: &Path,
    wt: &WorktreeInfo,
    env_name: &str,
    services_filter: &[String],
    started: &runtree_daemon::orchestrator::StartDeploymentResult,
    quiet: bool,
) -> RuntreeResult<ExitCode> {
    let use_color = io::stdout().is_terminal() && runtree_tui::menu::TERMINAL.color;
    const ANSI_PALETTE: &[&str] = &[
        "\x1b[36m", // cyan
        "\x1b[32m", // green
        "\x1b[33m", // yellow
        "\x1b[35m", // magenta
        "\x1b[34m", // blue
        "\x1b[96m", // bright cyan
    ];

    let mut pane_to_label: BTreeMap<String, (String, String)> = BTreeMap::new();
    let mut pane_ids: Vec<String> = Vec::new();
    let mut max_name_len = 0usize;
    for (idx, svc) in started.services.iter().enumerate() {
        if let Some(ref pid) = svc.runner_pane_id {
            max_name_len = max_name_len.max(svc.service_id.len());
            let color = ANSI_PALETTE[idx % ANSI_PALETTE.len()].to_string();
            pane_to_label.insert(pid.clone(), (svc.service_id.clone(), color));
            pane_ids.push(pid.clone());
        }
    }

    if !quiet {
        outln!(
            "runtree foreground · {} ({}) — streaming {} service(s) (Ctrl+C / SIGTERM to stop):",
            started.worktree_slug,
            started.env_name,
            pane_ids.len()
        );
        for s in &started.services {
            if let Some(ref u) = s.url {
                outln!("  ● {:<14} {}", s.service_id, u);
            }
        }
    }

    if pane_ids.is_empty() {
        return Ok(ExitCode::Ok);
    }

    // Register SIGTERM handler BEFORE emitting any initial output so fast callers / CI tests
    // sending SIGTERM as soon as a boot line appears always trigger graceful shutdown.
    #[cfg(unix)]
    let mut sigterm =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();

    let mut sub = DaemonClient::connect_or_spawn().await?;
    let mut active_panes: std::collections::BTreeSet<String> = pane_ids.iter().cloned().collect();
    let mut any_nonzero_exit = false;

    let mut stdout = io::stdout();
    for snap in sub.follow_logs(pane_ids, 40).await? {
        let pid = &snap.pane.pane_id;
        let Some((svc_name, color)) = pane_to_label.get(pid) else {
            continue;
        };
        if let Ok(bytes) = B64.decode(snap.replay_b64) {
            for line in String::from_utf8_lossy(&bytes).lines() {
                let clean = strip_ansi_escapes(line);
                if !clean.trim().is_empty() {
                    write_prefixed_line(
                        &mut stdout,
                        svc_name,
                        color,
                        max_name_len,
                        use_color,
                        &clean,
                    );
                }
            }
        }
        if !snap.pane.running {
            let code = snap.pane.exit_code.unwrap_or(0);
            any_nonzero_exit |= code != 0;
            if !quiet {
                write_prefixed_line(
                    &mut stdout,
                    svc_name,
                    color,
                    max_name_len,
                    use_color,
                    &format!("exited with code {code}"),
                );
            }
            active_panes.remove(pid);
        }
    }
    let _ = stdout.flush();
    if active_panes.is_empty() {
        return Ok(if any_nonzero_exit {
            ExitCode::ServiceExited
        } else {
            ExitCode::Ok
        });
    }

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                if !quiet {
                    outln!("\n[runtree] Received SIGINT — stopping {} ({})...", wt.slug, env_name);
                }
                let _ = stop_deployment(
                    ctx,
                    config,
                    config_path,
                    wt,
                    env_name,
                    &StopOptions {
                        force: false,
                        services: services_filter.to_vec(),
                        progress: Default::default(),
                    },
                )
                .await;
                return Ok(ExitCode::Ok);
            }
            _ = async {
                #[cfg(unix)]
                {
                    if let Some(ref mut s) = sigterm {
                        s.recv().await;
                        return;
                    }
                }
                std::future::pending::<()>().await;
            } => {
                if !quiet {
                    outln!("\n[runtree] Received SIGTERM — stopping {} ({})...", wt.slug, env_name);
                }
                let _ = stop_deployment(
                    ctx,
                    config,
                    config_path,
                    wt,
                    env_name,
                    &StopOptions {
                        force: false,
                        services: services_filter.to_vec(),
                        progress: Default::default(),
                    },
                )
                .await;
                return Ok(ExitCode::Ok);
            }
            ev_res = sub.next_event() => {
                match ev_res {
                    Ok(Some(RpcPushEvent::PaneOutput { pane_id, data_b64, .. })) => {
                        if let (Ok(bytes), Some((svc_name, color))) =
                            (B64.decode(&data_b64), pane_to_label.get(&pane_id))
                        {
                            for line in String::from_utf8_lossy(&bytes).lines() {
                                if !write_prefixed_line(&mut stdout, svc_name, color, max_name_len, use_color, line) {
                                    return Ok(if any_nonzero_exit {
                                        ExitCode::ServiceExited
                                    } else {
                                        ExitCode::Ok
                                    });
                                }
                            }
                            if let Err(e) = stdout.flush()
                                && e.kind() == io::ErrorKind::BrokenPipe
                            {
                                return Ok(if any_nonzero_exit {
                                    ExitCode::ServiceExited
                                } else {
                                    ExitCode::Ok
                                });
                            }
                        }
                    }
                    Ok(Some(RpcPushEvent::PaneStatus { pane_id, running: false, exit_code, .. })) => {
                        if !active_panes.remove(&pane_id) {
                            continue;
                        }
                        if let Some((svc_name, color)) = pane_to_label.get(&pane_id) {
                            let code = exit_code.unwrap_or(0);
                            if code != 0 {
                                any_nonzero_exit = true;
                            }
                            if !quiet {
                                write_prefixed_line(
                                    &mut stdout,
                                    svc_name,
                                    color,
                                    max_name_len,
                                    use_color,
                                    &format!("exited with code {code}"),
                                );
                                let _ = stdout.flush();
                            }
                        }
                        if active_panes.is_empty() {
                            return Ok(if any_nonzero_exit {
                                ExitCode::ServiceExited
                            } else {
                                ExitCode::Ok
                            });
                        }
                    }
                    Ok(Some(RpcPushEvent::PaneRemoved { pane_id })) => {
                        if active_panes.remove(&pane_id) && active_panes.is_empty() {
                            return Ok(if any_nonzero_exit {
                                ExitCode::ServiceExited
                            } else {
                                ExitCode::Ok
                            });
                        }
                    }
                    Ok(None) | Err(_) => {
                        return Ok(if any_nonzero_exit {
                            ExitCode::ServiceExited
                        } else {
                            ExitCode::Ok
                        });
                    }
                    _ => {}
                }
            }
        }
    }
}

fn write_prefixed_line(
    out: &mut io::Stdout,
    svc_name: &str,
    color: &str,
    width: usize,
    use_color: bool,
    line: &str,
) -> bool {
    let res = if use_color {
        writeln!(out, "{color}[{svc_name:<width$}]\x1b[0m {line}")
    } else {
        writeln!(out, "[{svc_name:<width$}] {line}")
    };
    !matches!(res, Err(e) if e.kind() == io::ErrorKind::BrokenPipe)
}

fn build_dry_run_validation(
    config: &RuntreeConfig,
    plan: &runtree_core::composition::Composition,
    resolved: &ResolvedDeployment,
    preview: &EnvFilePreview<'_>,
    wt_setup_result: Option<&runtree_core::worktrees::WorktreeHydrateResult>,
    daemon_connected: bool,
    compact: bool,
) -> (
    &'static str,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    serde_json::Value,
) {
    let has_missing_inputs = !preview.missing.is_empty()
        || !resolved.missing_required_env_files.is_empty()
        || !resolved.missing_required_env_vars.is_empty()
        || !resolved.missing_env_commands.is_empty();
    let status = if !preview.missing.is_empty() {
        "missing"
    } else if !preview.unverified.is_empty() {
        "unverified"
    } else if !resolved.missing_required_env_files.is_empty()
        || !resolved.missing_required_env_vars.is_empty()
        || !resolved.missing_env_commands.is_empty()
    {
        "missing"
    } else if !preview.pending.is_empty() {
        "deferred"
    } else {
        "complete"
    };

    let mut validated = vec!["config".to_string(), "composition".to_string()];
    if plan
        .services
        .values()
        .any(|s| !s.compatible_with.is_empty())
    {
        validated.push("compatibility".to_string());
    }
    let any_env_files = plan
        .selections
        .keys()
        .any(|id| !plan.environment(&config.services, id).env_files.is_empty());
    let any_optional_missing = resolved
        .services
        .iter()
        .any(|s| !s.missing_env_files.is_empty());
    if any_env_files
        && !has_missing_inputs
        && preview.pending.is_empty()
        && preview.unverified.is_empty()
        && !any_optional_missing
    {
        validated.push("envFiles".to_string());
    } else if !resolved.loaded_env_files.is_empty() {
        validated.push(format!(
            "envFiles ({} loaded)",
            resolved.loaded_env_files.len()
        ));
    }
    let any_env_cmds = plan
        .selections
        .keys()
        .any(|id| plan.environment(&config.services, id).env_command.is_some());
    if any_env_cmds && resolved.missing_env_commands.is_empty() {
        validated.push("envCommands".to_string());
    }
    if !has_missing_inputs && preview.pending.is_empty() && preview.unverified.is_empty() {
        validated.push("templates".to_string());
    }
    if resolved.applied_json_patches > 0 && resolved.assumed_json_patch_targets.is_empty() {
        validated.push("jsonPatches".to_string());
    }
    if resolved
        .services
        .iter()
        .any(|s| s.route.is_some() || s.endpoint.is_some())
    {
        validated.push("routes".to_string());
    }
    if daemon_connected {
        validated.push("reuse".to_string());
    }

    let mut assumed = Vec::new();
    if !resolved.missing_required_env_files.is_empty() {
        assumed.push(format!(
            "missing required envFiles tolerated (--allow-missing-env): {}",
            resolved.missing_required_env_files.join(", ")
        ));
    }
    if !resolved.missing_required_env_vars.is_empty() {
        assumed.push(format!(
            "unset required env vars replaced with placeholders: {}",
            resolved.missing_required_env_vars.join(", ")
        ));
    }
    if !resolved.missing_env_commands.is_empty() {
        assumed.push(format!(
            "envCommand skipped/failed: {}",
            resolved.missing_env_commands.join("; ")
        ));
    }
    if !preview.pending.is_empty() {
        assumed.push(format!(
            "pending setup envFiles previewed from main checkout: {}",
            preview
                .pending
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !resolved.assumed_json_patch_targets.is_empty() {
        assumed.push(format!(
            "envJsonPatch initialized empty object (missing base value): {}",
            resolved.assumed_json_patch_targets.join(", ")
        ));
    }
    let mut dynamic_ports = Vec::new();
    for s in &resolved.services {
        if s.route
            .as_ref()
            .is_some_and(|r| r.allocated_port.is_none() && r.app_port.is_none())
        {
            dynamic_ports.push(format!("<{}-port>", s.id));
        }
        for (pname, fixed) in &s.named_ports {
            if fixed.is_none() && !s.allocated_ports.contains_key(pname) {
                dynamic_ports.push(format!("<{}-{pname}-port>", s.id));
            }
        }
    }
    if !dynamic_ports.is_empty() {
        assumed.push(format!("dynamic ports ({})", dynamic_ports.join(", ")));
    }

    let mut unverified = Vec::new();
    if preview.preparation_pending {
        unverified.push("selected preparation tasks and checks (unevaluated)".into());
    }
    if !preview.unverified.is_empty() {
        unverified.push(format!(
            "unverified setup envFiles: {}",
            preview
                .unverified
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if !resolved.missing_required_env_files.is_empty()
        || !preview.missing.is_empty()
        || !resolved.missing_env_commands.is_empty()
    {
        unverified.push(
            "values, port overrides, and JSON patch bases from missing env inputs".to_string(),
        );
    }
    if wt_setup_result.is_some_and(|s| {
        !s.would_copy.is_empty() || !s.would_clone.is_empty() || !s.would_symlink.is_empty()
    }) {
        unverified.push(format!(
            "pending worktree setup (run `runtree wt setup {} {}`)",
            plan.key().replace(',', " "),
            worktree_arg(&resolved.worktree.path)
        ));
    }
    let prereq_count = runtree_core::composition::applicable_prerequisite_count(config, plan);
    if prereq_count > 0 {
        let select_flags = plan
            .selections
            .iter()
            .map(|(k, v)| format!("--select {k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        unverified.push(format!(
            "prerequisites ({prereq_count} configured; run `runtree doctor --services {select_flags} {}`)",
            worktree_arg(&resolved.worktree.path)
        ));
    }
    let lifecycle_tasks: BTreeSet<&str> = resolved
        .services
        .iter()
        .flat_map(|s| s.before_start.iter().chain(&s.after_ready))
        .map(String::as_str)
        .collect();
    if !lifecycle_tasks.is_empty() {
        unverified.push(format!(
            "lifecycle tasks ({} beforeStart/afterReady task(s))",
            lifecycle_tasks.len()
        ));
    }
    let mut runtime_parts = Vec::new();
    if resolved.services.iter().any(|s| s.managed) {
        runtime_parts.push("process startup".to_string());
    }
    if resolved.services.iter().any(|s| s.ready.is_some()) {
        runtime_parts.push("readiness probes".to_string());
    }
    if !resolved.verify.is_empty() {
        runtime_parts.push(format!("{} verify check(s)", resolved.verify.len()));
    }
    if !runtime_parts.is_empty() {
        unverified.push(runtime_parts.join(", "));
    }

    let mut inputs_checked = validated.clone();
    if !plan.contexts.is_empty() {
        inputs_checked.push(format!("{} context(s)", plan.contexts.len()));
    }
    let mut inputs_configured = Vec::new();
    let override_keys: Vec<String> = resolved
        .services
        .iter()
        .flat_map(|s| {
            s.launch_overrides
                .keys()
                .map(move |k| format!("{}.{k}", s.id))
        })
        .collect();
    if !override_keys.is_empty() {
        inputs_configured.push(format!(
            "planned launch overrides ({})",
            override_keys.join(", ")
        ));
    }
    if !resolved.missing_env_files.is_empty() {
        inputs_configured.push(format!(
            "optional missing envFiles ({})",
            resolved.missing_env_files.join(", ")
        ));
    }
    let mut inputs_deferred = Vec::new();
    if !preview.pending.is_empty() {
        inputs_deferred.push(format!(
            "pending setup envFiles ({})",
            preview
                .pending
                .iter()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if preview.preparation_pending {
        inputs_deferred.push("selected prepare tasks (unevaluated)".to_string());
    }
    let mut inputs_obj = serde_json::Map::new();
    inputs_obj.insert("checked".into(), json!(inputs_checked));
    inputs_obj.insert("configured".into(), json!(inputs_configured));
    inputs_obj.insert("deferred".into(), json!(inputs_deferred));
    inputs_obj.insert("unchecked".into(), json!(unverified));

    let mut obj = serde_json::Map::new();
    obj.insert("status".into(), json!(status));
    if !preview.pending.is_empty() || (!compact && status == "deferred") {
        obj.insert("pendingEnvFiles".into(), json!(preview.pending));
    }
    if !preview.unverified.is_empty() || (!compact && status == "unverified") {
        obj.insert("unverifiedEnvFiles".into(), json!(preview.unverified));
    }
    if !preview.missing.is_empty() || (!compact && status == "missing") {
        obj.insert("missingEnvFiles".into(), json!(preview.missing));
    }
    obj.insert("validated".into(), json!(validated));
    if !assumed.is_empty() || !compact {
        obj.insert("assumed".into(), json!(assumed));
    }
    if !unverified.is_empty() || !compact {
        obj.insert("unverified".into(), json!(unverified));
    }
    obj.insert("inputs".into(), serde_json::Value::Object(inputs_obj));
    (
        status,
        validated,
        assumed,
        unverified,
        serde_json::Value::Object(obj),
    )
}
