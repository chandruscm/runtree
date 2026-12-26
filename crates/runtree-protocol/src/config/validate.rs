use serde_json::Value;
use std::collections::BTreeMap;

use super::*;
use crate::exit_code::{ExitCode, RuntreeError, RuntreeResult};

fn validate_public_url_template(url: &str, path: &str) -> RuntreeResult<()> {
    use crate::template::{CoalesceTerm, parse_expr, scan_templates};

    let spans = scan_templates(url);
    let mut cursor = 0usize;
    for span in &spans {
        let literal = &url[cursor..span.start];
        if has_interpolation(literal) || literal.contains("}}") {
            return Err(endpoint_context_error(path));
        }
        let expr = parse_expr(span.inner).map_err(|e| e.into_runtree_error(path))?;
        if expr.has_null_fallback() {
            return Err(RuntreeError::new(
                "TEMPLATE_INVALID",
                format!("{path}: `?? null` is not allowed in `url`"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.into())
            .with_hint(
                "Provide a non-null fallback such as a string literal, public export, or bound context value in `url`.",
            ));
        }
        for term in expr.terms() {
            match term {
                CoalesceTerm::Literal(_) => {}
                CoalesceTerm::ServiceRef(r) if r.export_key().is_some() => {}
                CoalesceTerm::ContextRef(c) => {
                    let valid = c
                        .strip_prefix("contexts.")
                        .and_then(|rest| rest.split_once('.'))
                        .is_some_and(|(id, tail)| {
                            is_valid_identifier(id)
                                && !id.contains('.')
                                && (tail == "name"
                                    || tail.strip_prefix("values.").is_some_and(|v| {
                                        !v.is_empty()
                                            && v.split('.').all(|seg| {
                                                !seg.is_empty()
                                                    && seg.bytes().all(|b| {
                                                        b.is_ascii_alphanumeric()
                                                            || matches!(b, b'_' | b'-')
                                                    })
                                            })
                                    }))
                        });
                    if !valid {
                        return Err(RuntreeError::new(
                            "TEMPLATE_INVALID",
                            format!("{path}: invalid context reference `{c}` in `url`"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", path.into())
                        .with_hint(
                            "Use `{{ contexts.<id>.name }}` or `{{ contexts.<id>.values.<key> }}`.",
                        ));
                    }
                }
                _ => return Err(endpoint_context_error(path)),
            }
        }
        cursor = span.end;
    }
    let tail = &url[cursor..];
    if has_interpolation(tail) || tail.contains("}}") {
        return Err(endpoint_context_error(path));
    }
    Ok(())
}

fn duration_at(value: &str, field: &str) -> RuntreeResult<u64> {
    parse_duration_ms(value).map_err(|mut err| {
        err.message = format!("{field}: {}", err.message);
        err.with_detail("field", field.into())
            .with_hint("Use an integer followed by ms, s or m.")
    })
}

impl RuntreeConfig {
    /// Performs full semantic and security validation after deserialization.
    pub fn validate(&self) -> RuntreeResult<()> {
        if self.version != 1 {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Unsupported config version {}; expected 1", self.version),
                ExitCode::InvalidArgs,
            ));
        }
        contexts::validate(self)?;
        if let Some(ref open) = self.open {
            validate_open_preferences(open)?;
        }
        if let Some(ref proxy) = self.proxy {
            validate_proxy_config(proxy)?;
        }
        if self.project.trim().is_empty()
            || self.project.len() > 64
            || has_interpolation(&self.project)
            || self.project.contains('/')
            || self.project.contains('\\')
            || self.project.contains("..")
            || self.project.chars().any(|c| c.is_control())
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "`project` must be 1..=64 literal characters without templates, path separators, `..`, or control characters",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "project".into()));
        }
        if !is_valid_tld(&self.routing.tld) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.tld: expected a domain suffix",
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(ref host) = self.routing.host
            && !is_valid_direct_host(host)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.host: expected a hostname or IP without scheme, port, or path (e.g. \"localhost\")",
                ExitCode::InvalidArgs,
            ));
        }
        if self.routing.port == Some(0) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.port 0: port must be between 1 and 65535",
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(ref bind) = self.routing.bind
            && bind.trim().parse::<std::net::IpAddr>().is_err()
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.bind: expected an IP address like \"127.0.0.1\" or \"0.0.0.0\"",
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(ref public_url) = self.routing.public_url
            && !valid_public_url_template(public_url)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.publicUrl: must be an HTTP(S) URL without credentials (optional `{port}` and `{host}` placeholders supported)",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "routing.publicUrl".into())
            .with_hint(
                "Use an HTTP(S) origin like \"https://preview.example.test\", \"https://{port}-preview.example.test\", or \"https://{host}.preview.example.test\".",
            ));
        }
        if let Some(ref public_domain) = self.routing.public_domain
            && !is_valid_public_domain(public_domain)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid routing.publicDomain: expected a bare DNS suffix without scheme, port, wildcard `*`, or path (<= 180 chars)",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "routing.publicDomain".into())
            .with_hint("Use a bare domain suffix such as \"preview.example.test\"."));
        }
        if self.routing.cert.is_some() != self.routing.key.is_some() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "routing.cert and routing.key must be provided together",
                ExitCode::InvalidArgs,
            ));
        }
        if self.services.is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Configuration must define at least one service",
                ExitCode::InvalidArgs,
            ));
        }
        let invalid = |msg: String| {
            RuntreeError::new("CONFIG_INVALID", msg, ExitCode::InvalidArgs).with_hint(
                "Run `runtree docs --section composition` for the service environment format.",
            )
        };
        if let Some(name) = &self.default_preset
            && !self.presets.contains_key(name)
        {
            return Err(invalid(format!(
                "defaultPreset refers to unknown preset `{name}`"
            )));
        }
        for (name, preset) in &self.presets {
            if !is_valid_identifier(name) || preset.is_empty() {
                return Err(invalid(format!("Invalid or empty preset `{name}`")));
            }
            for (id, env) in preset {
                if !self
                    .services
                    .get(id)
                    .is_some_and(|s| s.environments.contains_key(env))
                {
                    return Err(invalid(format!(
                        "presets.{name} selects unknown `{id}={env}`"
                    )));
                }
            }
        }
        duration_at(&self.worktree.setup_timeout, "worktree.setupTimeout")?;
        for (idx, rel) in self.worktree.clone.iter().enumerate() {
            let trimmed = rel.trim();
            let p = std::path::Path::new(trimmed);
            let mut normal_count = 0usize;
            let mut has_forbidden_component = false;
            for comp in p.components() {
                match comp {
                    std::path::Component::Normal(seg) => {
                        normal_count += 1;
                        if seg.to_string_lossy().eq_ignore_ascii_case(".git") {
                            has_forbidden_component = true;
                        }
                    }
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_) => {
                        has_forbidden_component = true;
                    }
                }
            }
            if trimmed.is_empty() || p.is_absolute() || normal_count == 0 || has_forbidden_component
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "worktree.clone[{idx}] must be a relative path inside the repository (no `.`, `.git`, leading `/` or `..`)"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        for (svc_id, definition) in &self.services {
            if !is_valid_identifier(svc_id) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid service ID \"{svc_id}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            if definition.environments.is_empty() {
                return Err(invalid(format!(
                    "services.{svc_id} needs at least one environment"
                )));
            }
            for (name, svc) in &definition.environments {
                let path = format!("services.{svc_id}.environments.{name}");
                for key in svc.exports_patch.keys() {
                    if !svc.exports.contains_key(key) {
                        let field = format!("{path}.exportsPatch.{key}");
                        return Err(RuntreeError::new(
                            "EXPORT_PATCH_TARGET_NOT_FOUND",
                            format!("{field} has no corresponding export"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", field.into())
                        .with_detail(
                            "available",
                            serde_json::json!(svc.exports.keys().collect::<Vec<_>>()),
                        )
                        .with_hint(format!(
                            "Declare {path}.exports.{key} or correct the patch key."
                        )));
                    }
                }
                let managed = !svc.command.trim().is_empty();
                if !is_valid_identifier(name) {
                    return Err(invalid(format!("services.{svc_id}.environments has an invalid environment name"))
                        .with_hint("Use 1–64 letters, digits, dots, underscores or hyphens, starting with a letter or digit."));
                }
                validate_checkout_relative_dir(&svc.dir, &format!("{path}.dir"))?;
                if managed && svc.url.is_some() {
                    return Err(invalid(format!("{path}: command and url are mutually exclusive"))
                        .with_detail("field", format!("{path}.url").into())
                        .with_hint("Keep command to start a process, or keep url to use an existing endpoint."));
                }
                if !managed && svc.url.is_none() && svc.exports.is_empty() {
                    return Err(invalid(format!(
                        "{path}: specify a command, an endpoint url, or configuration exports"
                    ))
                    .with_detail("field", path.clone().into()));
                }
                if !managed
                    && (svc.route.is_some()
                        || svc.splits.is_some()
                        || svc.detect.is_some()
                        || svc.health.is_some()
                        || svc.restart != RestartPolicy::Never
                        || svc.ports.is_some()
                        || svc.scope != ServiceScope::Run
                        || !svc.before_start.is_empty()
                        || !svc.after_ready.is_empty()
                        || !svc.before_stop.is_empty()
                        || !svc.after_stop.is_empty()
                        || svc.stdio != StdioMode::Auto
                        || svc.limits.is_some())
                {
                    return Err(invalid(format!(
                        "{path}: process settings require a command"
                    )));
                }
                if let Some(ref limits) = svc.limits {
                    parse_byte_size(&limits.max_memory).map_err(|mut err| {
                        err.message = format!("{path}.limits.maxMemory: {}", err.message);
                        err.with_detail("field", format!("{path}.limits.maxMemory").into())
                    })?;
                }
                if let Some(url) = &svc.url {
                    if has_interpolation(url) {
                        validate_public_url_template(url, &format!("{path}.url"))?;
                    } else if !valid_endpoint(url) {
                        return Err(invalid(format!(
                            "{path}.url must be an HTTP(S) endpoint without embedded credentials"
                        ))
                        .with_detail("field", format!("{path}.url").into()));
                    }
                }
                if let Some(logs) = &svc.logs {
                    if svc.url.is_none() {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "{path}.logs is only supported on environments that declare `url`"
                            ),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.logs").into())
                        .with_hint(
                            "Keep `logs` only on `url:` environments (managed `command:` services stream logs automatically, and `exports`-only environments have no endpoint logs).",
                        ));
                    }
                    validate_service_logs(logs, &format!("{path}.logs"))?;
                }
                if let Some(rule) = &svc.detect
                    && (rule.port == Some(0)
                        || rule.port.is_none()
                            && rule.process.as_ref().is_none_or(|p| p.trim().is_empty()))
                {
                    return Err(invalid(format!(
                        "{path}.reuseExternal needs a valid port or process"
                    )));
                }
                if svc.exports.keys().any(|key| !is_valid_identifier(key)) {
                    return Err(invalid(format!("{path}.exports contains an invalid name")));
                }
                for (id, check) in &svc.verify {
                    validate_verify_check(
                        id,
                        check,
                        &self.services,
                        &format!("{path}.verify.{id}"),
                    )?;
                }
                for (id, check) in &svc.prerequisites {
                    validate_prerequisite_check(
                        id,
                        check,
                        &self.services,
                        &format!("{path}.prerequisites.{id}"),
                    )?;
                }
                validate_env_keys(&svc.env, &format!("{path}.env"))?;
                validate_json_env_keys(&svc.env_json, &format!("{path}.envJson"))?;
                validate_json_env_keys(&svc.env_json_patch, &format!("{path}.envJsonPatch"))?;
                validate_env_files(&svc.env_files, &format!("{path}.envFiles"))?;
                if let Some(ref ec) = svc.env_command {
                    validate_env_command(ec, &format!("{path}.envCommand"))?;
                }
                validate_secret_patterns(&svc.secrets, &format!("{path}.secrets"))?;
                for key in &svc.env_passthrough {
                    if !is_valid_env_key(key) {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("Invalid env key \"{key}\" in {path}.envPassthrough"),
                            ExitCode::InvalidArgs,
                        ));
                    }
                }
                duration_at(&svc.stop_timeout, &format!("{path}.stopTimeout"))?;
                if let Some(ready) = &svc.ready {
                    validate_ready_check(ready, &self.services, &format!("{path}.ready"))?;
                }
                if let Some(health) = &svc.health {
                    validate_health_check(
                        health,
                        svc.ready.is_some(),
                        &self.services,
                        &format!("{path}.health"),
                    )?;
                }
                if let Some(route) = &svc.route {
                    validate_route_config(route, self.routing.mode, &format!("{path}.route"))?;
                }
                if let Some(ports_cfg) = &svc.ports {
                    match ports_cfg {
                        ServicePortsConfig::List(names) => {
                            for name in names {
                                if !is_valid_identifier(name) {
                                    return Err(RuntreeError::new(
                                        "CONFIG_INVALID",
                                        format!("Invalid port name \"{name}\" in {path}.ports"),
                                        ExitCode::InvalidArgs,
                                    ));
                                }
                            }
                        }
                        ServicePortsConfig::Map(map) => {
                            for (name, spec) in map {
                                if !is_valid_identifier(name) {
                                    return Err(RuntreeError::new(
                                        "CONFIG_INVALID",
                                        format!("Invalid port name \"{name}\" in {path}.ports"),
                                        ExitCode::InvalidArgs,
                                    ));
                                }
                                match spec {
                                    PortSpec::Fixed(0) => {
                                        return Err(RuntreeError::new(
                                            "CONFIG_INVALID",
                                            format!(
                                                "Port \"{name}\" in {path}.ports must be >= 1 or \"auto\""
                                            ),
                                            ExitCode::InvalidArgs,
                                        )
                                        .with_detail(
                                            "field",
                                            format!("{path}.ports.{name}").into(),
                                        )
                                        .with_hint(
                                            "Use \"auto\" for dynamic port allocation or a port number 1..=65535.",
                                        ));
                                    }
                                    PortSpec::Fixed(_) => {}
                                    PortSpec::Auto(s) if s.trim().eq_ignore_ascii_case("auto") => {}
                                    PortSpec::Auto(_) => {
                                        return Err(RuntreeError::new(
                                            "CONFIG_INVALID",
                                            format!(
                                                "Invalid port spec for {path}.ports.{name}: expected \"auto\" or a port number"
                                            ),
                                            ExitCode::InvalidArgs,
                                        )
                                        .with_detail(
                                            "field",
                                            format!("{path}.ports.{name}").into(),
                                        )
                                        .with_hint(
                                            "Use \"auto\" for dynamic port allocation or a port number 1..=65535.",
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(splits) = &svc.splits {
                    if splits.is_empty() {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.splits cannot be empty when specified"),
                            ExitCode::InvalidArgs,
                        ));
                    }
                    let runners = splits.iter().filter(|s| s.run == Some(true)).count();
                    if runners > 1 || (runners == 0 && splits[0].run == Some(false)) {
                        return Err(invalid(format!("{path}.splits must have exactly one runner"))
                            .with_detail("field", format!("{path}.splits").into())
                            .with_hint("Set run: true on one split, or omit run to use the first split."));
                    }
                    for split in splits {
                        if let Some(sz) = split.size
                            && !(10..=90).contains(&sz)
                        {
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "{path}.splits.\"{}\" size must be between 10 and 90",
                                    split.name
                                ),
                                ExitCode::InvalidArgs,
                            ));
                        }
                    }
                }
                for dep in &svc.depends_on {
                    if dep == svc_id {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.dependsOn cannot reference itself (\"{svc_id}\")"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.dependsOn").into())
                        .with_hint("Remove the self-reference from `dependsOn`."));
                    }
                    if !self.services.contains_key(dep) {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.dependsOn references unknown service \"{dep}\""),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.dependsOn").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                        )
                        .with_hint("Use a service ID declared under services."));
                    }
                }
                for req in &svc.requires {
                    if req == svc_id {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.requires cannot reference itself (\"{svc_id}\")"),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.requires").into())
                        .with_hint("Remove the self-reference from `requires`."));
                    }
                    if !self.services.contains_key(req) {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!("{path}.requires references unknown service \"{req}\""),
                            ExitCode::InvalidArgs,
                        )
                        .with_detail("field", format!("{path}.requires").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.services.keys().collect::<Vec<_>>()),
                        )
                        .with_hint("Use a service ID declared under services."));
                    }
                }
                for (target_svc, allowed_rule) in &svc.compatible_with {
                    if target_svc == svc_id {
                        return Err(invalid(format!(
                            "{path}.compatibleWith cannot reference itself (\"{svc_id}\")"
                        )));
                    }
                    let Some(target_def) = self.services.get(target_svc) else {
                        return Err(RuntreeError::new(
                            "CONFIG_INVALID",
                            format!(
                                "{path}.compatibleWith references unknown service \"{target_svc}\""
                            ),
                            ExitCode::InvalidArgs,
                        ));
                    };
                    let allowed_envs = allowed_rule.to_vec();
                    if allowed_envs.is_empty() {
                        return Err(invalid(format!(
                            "{path}.compatibleWith.{target_svc} must specify at least one environment"
                        )));
                    }
                    for allowed_env in &allowed_envs {
                        if !target_def.environments.contains_key(allowed_env) {
                            let available: Vec<_> =
                                target_def.environments.keys().cloned().collect();
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "{path}.compatibleWith.{target_svc} references unknown environment \"{allowed_env}\""
                                ),
                                ExitCode::InvalidArgs,
                            )
                            .with_hint(format!(
                                "Available environments for {target_svc}: {}",
                                available.join(", ")
                            )));
                        }
                    }
                }
                for task_id in &svc.prepare {
                    let task = self.tasks.get(task_id).ok_or_else(|| {
                        let hint = if task_id.contains(char::is_whitespace) {
                            "Declare a named task under top-level `tasks:` and reference its ID here instead of an inline command."
                        } else {
                            "Use a task ID declared under top-level `tasks:`."
                        };
                        invalid(format!(
                            "{path}.prepare references unknown task `{task_id}`"
                        ))
                        .with_detail("field", format!("{path}.prepare").into())
                        .with_detail(
                            "available",
                            serde_json::json!(self.tasks.keys().collect::<Vec<_>>()),
                        )
                        .with_hint(hint)
                    })?;
                    if task.env_from.is_some() || !task.depends_on.is_empty() {
                        return Err(invalid(format!(
                            "tasks.{task_id}: prepare runs before services; move envFrom or dependsOn work to beforeStart"
                        ))
                        .with_detail("field", format!("tasks.{task_id}").into())
                        .with_hint(
                            "`prepare` runs before service inputs resolve; move service-dependent tasks to `beforeStart`, or remove `envFrom` and `dependsOn` from this task.",
                        ));
                    }
                }
                for (hook_name, task_ids) in [
                    ("beforeStart", &svc.before_start),
                    ("afterReady", &svc.after_ready),
                    ("beforeStop", &svc.before_stop),
                    ("afterStop", &svc.after_stop),
                ] {
                    for task_id in task_ids {
                        if !self.tasks.contains_key(task_id) {
                            let hint = if task_id.contains(char::is_whitespace) {
                                "Declare a named task under top-level `tasks:` and reference its ID here instead of an inline command."
                            } else {
                                "Use a task ID declared under top-level `tasks:`."
                            };
                            return Err(RuntreeError::new(
                                "CONFIG_INVALID",
                                format!(
                                    "Service \"{svc_id}\" {hook_name} references unknown task \"{task_id}\""
                                ),
                                ExitCode::InvalidArgs,
                            )
                            .with_detail("field", format!("{path}.{hook_name}").into())
                            .with_detail(
                                "available",
                                serde_json::json!(self.tasks.keys().collect::<Vec<_>>()),
                            )
                            .with_hint(hint));
                        }
                    }
                }
            }
        }

        for (task_id, task) in &self.tasks {
            if let Some(interval) = &task.interval
                && duration_at(interval, &format!("tasks.{task_id}.interval"))? == 0
            {
                return Err(invalid(format!(
                    "tasks.{task_id}.interval must be positive"
                )));
            }
            if let Some(watch) = &task.watch {
                let opts = watch.options();
                let paths = opts.paths.to_vec();
                if paths.is_empty()
                    || paths.iter().any(|p| {
                        let trimmed = p.trim();
                        trimmed.is_empty()
                            || std::path::Path::new(trimmed).is_absolute()
                            || std::path::Path::new(trimmed)
                                .components()
                                .any(|c| matches!(c, std::path::Component::ParentDir))
                    })
                {
                    return Err(invalid(format!(
                        "tasks.{task_id}.watch requires relative paths inside the task directory"
                    )));
                }
                if opts.ignore.iter().any(|p| {
                    let trimmed = p.trim();
                    trimmed.is_empty()
                        || trimmed.starts_with('/')
                        || std::path::Path::new(trimmed)
                            .components()
                            .any(|c| matches!(c, std::path::Component::ParentDir))
                }) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "tasks.{task_id}.watch.ignore entries must be non-empty relative patterns without leading `/` or `..`"
                        ),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("field", format!("tasks.{task_id}.watch.ignore").into())
                    .with_hint(
                        "Use relative glob patterns such as \"*.log\", \"dist/\", or \"generated/**\".",
                    ));
                }
                if let Some(d) = opts.debounce {
                    duration_at(&d, &format!("tasks.{task_id}.watch.debounce"))?;
                }
            }
            if let Some(check) = task.check.as_ref().map(TaskCheckConfig::expanded) {
                if check.command.trim().is_empty()
                    || check.skip_on.is_empty()
                    || check.skip_on.iter().any(|code| check.run_on.contains(code))
                    || check
                        .skip_on
                        .iter()
                        .chain(&check.run_on)
                        .any(|c| matches!(c, 126 | 127))
                {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "tasks.{task_id}.check needs a command, nonempty skipOn and disjoint skipOn/runOn codes (126 and 127 reserved for shell errors)"
                        ),
                        ExitCode::InvalidArgs,
                    ).with_detail("field", format!("tasks.{task_id}.check").into())
                        .with_hint("See `runtree docs --schema task.check --fields-only` for check fields and defaults."));
                }
                if let Some(timeout) = check.timeout {
                    duration_at(&timeout, &format!("tasks.{task_id}.check.timeout"))?;
                }
            }
            if !is_valid_identifier(task_id) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid task ID \"{task_id}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            validate_checkout_relative_dir(&task.dir, &format!("tasks.{task_id}.dir"))?;
            if (task.command.is_some() && task.file.is_some())
                || (task.command.is_none() && task.file.is_none())
                || task.command.as_deref().is_some_and(|c| c.trim().is_empty())
                || task.file.as_deref().is_some_and(|f| f.trim().is_empty())
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("tasks.{task_id} must specify exactly one of non-empty \"command\" or \"file\""),
                    ExitCode::InvalidArgs,
                ).with_detail("field", format!("tasks.{task_id}").into())
                    .with_hint("Use command for inline work or file for an existing script."));
            }
            if let Some(ref f) = task.file {
                let p = std::path::Path::new(f.trim());
                if p.is_absolute()
                    || p.components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "tasks.{task_id}.file must be a relative path inside the repository (no leading `/` or `..`)"
                        ),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
            validate_env_keys(&task.env, &format!("tasks.{task_id}.env"))?;
            validate_json_env_keys(&task.env_json, &format!("tasks.{task_id}.envJson"))?;
            validate_json_env_keys(
                &task.env_json_patch,
                &format!("tasks.{task_id}.envJsonPatch"),
            )?;
            validate_env_files(&task.env_files, &format!("tasks.{task_id}.envFiles"))?;
            validate_task_secret_patterns(&task.secrets, &format!("tasks.{task_id}.secrets"))?;
            for key in &task.env_passthrough {
                if !is_valid_env_key(key) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!(
                            "Invalid envPassthrough variable name \"{key}\" at tasks.{task_id}.envPassthrough"
                        ),
                        ExitCode::InvalidArgs,
                    )
                    .with_detail("field", format!("tasks.{task_id}.envPassthrough").into()));
                }
            }
            duration_at(&task.timeout, &format!("tasks.{task_id}.timeout"))?;
            if let Some(env_from) = &task.env_from
                && !self.services.contains_key(env_from)
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Task \"{task_id}\" envFrom references unknown service \"{env_from}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            for dep in &task.depends_on {
                if !self.services.contains_key(dep) {
                    return Err(RuntreeError::new(
                        "CONFIG_INVALID",
                        format!("Task \"{task_id}\" dependsOn unknown service \"{dep}\""),
                        ExitCode::InvalidArgs,
                    ));
                }
            }
        }

        for (check_id, check) in &self.verify {
            validate_verify_check(
                check_id,
                check,
                &self.services,
                &format!("verify.{check_id}"),
            )?;
        }

        for (prereq_id, prereq) in &self.prerequisites {
            validate_prerequisite_check(
                prereq_id,
                prereq,
                &self.services,
                &format!("prerequisites.{prereq_id}"),
            )?;
        }

        Ok(())
    }
}

fn validate_env_keys(env: &BTreeMap<String, String>, path: &str) -> RuntreeResult<()> {
    for key in env.keys() {
        if !is_valid_env_key(key) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid environment variable name \"{key}\" at {path}: must match ^[A-Za-z_][A-Za-z0-9_]*$"
                ),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

fn validate_json_env_keys(env: &BTreeMap<String, Value>, path: &str) -> RuntreeResult<()> {
    for key in env.keys() {
        if !is_valid_env_key(key) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid environment variable name \"{key}\" at {path}: must match ^[A-Za-z_][A-Za-z0-9_]*$"
                ),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

fn validate_prerequisite_check(
    prereq_id: &str,
    prereq: &PrerequisiteCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    if !is_valid_identifier(prereq_id) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid prerequisite ID \"{prereq_id}\""),
            ExitCode::InvalidArgs,
        ));
    }
    let has_cmd = prereq
        .command
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_file = prereq
        .file
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_host = prereq
        .host
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    if !has_cmd && !has_file && !has_host {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"command\", \"file\", or \"host\""),
            ExitCode::InvalidArgs,
        ));
    }
    if prereq.expect_loopback && !has_host {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.expectLoopback requires \"host\" to be configured"),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref host) = prereq.host
        && !is_valid_direct_host(host)
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid {path}.host: expected a hostname without scheme, port, or path"),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref svc_id) = prereq.skip_if_reused
        && !services.contains_key(svc_id)
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.skipIfReused references unknown service \"{svc_id}\""),
            ExitCode::InvalidArgs,
        ));
    }
    for env_name in &prereq.environments {
        if !services
            .values()
            .any(|s| s.environments.contains_key(env_name))
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}.environments references unknown environment \"{env_name}\""),
                ExitCode::InvalidArgs,
            ));
        }
    }
    duration_at(&prereq.timeout, &format!("{path}.timeout"))?;
    Ok(())
}

fn validate_env_files(files: &[EnvFileEntry], path: &str) -> RuntreeResult<()> {
    for entry in files {
        if entry.path().trim().is_empty() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Empty envFile path at {path}"),
                ExitCode::InvalidArgs,
            ));
        }
    }
    Ok(())
}

fn validate_secret_patterns(patterns: &[String], path: &str) -> RuntreeResult<()> {
    for pattern in patterns {
        if !is_valid_secret_pattern(pattern) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid secret key pattern \"{pattern}\" at {path}: expected an exact variable/export name or trailing `*` prefix (e.g. `API_KEY` or `AUTH_*`)"
                ),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.into())
            .with_hint("Use exact variable or export names, or a non-empty trailing `*` prefix such as `AUTH_*`."));
        }
    }
    Ok(())
}

fn validate_task_secret_patterns(patterns: &[String], path: &str) -> RuntreeResult<()> {
    for pattern in patterns {
        if !is_valid_env_secret_pattern(pattern) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid task secret key pattern \"{pattern}\" at {path}: expected an exact environment variable name or trailing `*` prefix (e.g. `API_KEY` or `AUTH_*`)"
                ),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.into())
            .with_hint("Use exact uppercase/underscore environment variable names, or a non-empty trailing `*` prefix such as `AUTH_*`."));
        }
    }
    Ok(())
}

fn validate_env_command(cfg: &EnvCommandConfig, path: &str) -> RuntreeResult<()> {
    if cfg.command().trim().is_empty() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.command cannot be empty"),
            ExitCode::InvalidArgs,
        ));
    }
    duration_at(cfg.ttl(), &format!("{path}.ttl"))?;
    let timeout_ms = duration_at(cfg.timeout(), &format!("{path}.timeout"))?;
    if timeout_ms < 200 {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.timeout must be at least \"200ms\" (got \"{}\")",
                cfg.timeout()
            ),
            ExitCode::InvalidArgs,
        ));
    }
    Ok(())
}

fn validate_checkout_relative_dir(dir: &str, field: &str) -> RuntreeResult<()> {
    let trimmed = dir.trim();
    let p = std::path::Path::new(trimmed);
    if trimmed.is_empty()
        || p.is_absolute()
        || p.components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{field} must be a relative path inside the checkout (no leading `/` or `..`)"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", field.into())
        .with_hint("Use a relative subdirectory inside the checkout (for example `.` or `scripts`), or omit `dir`."));
    }
    Ok(())
}

fn validate_service_logs(cfg: &ServiceLogsConfig, path: &str) -> RuntreeResult<()> {
    if let Some(cmd) = cfg.command()
        && cmd.trim().is_empty()
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.command cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.command").into())
        .with_hint("Set a non-empty command for one-shot log pulls, or omit `command` if only `stream` is needed."));
    }
    if let Some(stream) = cfg.stream()
        && stream.trim().is_empty()
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.stream cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.stream").into())
        .with_hint("Set a non-empty command for `-f` streaming, or omit `stream` if only `command` is needed."));
    }
    if !cfg.has_pull() && !cfg.has_stream() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must declare at least one of `command` or `stream`"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", path.into())
        .with_hint(
            "Provide `command` for one-shot log pulls, `stream` for `-f` follow, or both.",
        ));
    }
    if let Some(shell) = cfg.shell()
        && shell.trim().is_empty()
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.shell cannot be empty"),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.shell").into())
        .with_hint("Provide an interpreter command such as `/bin/sh -c`, or omit `shell` to use the default."));
    }
    if let Some(dir) = cfg.dir() {
        validate_checkout_relative_dir(dir, &format!("{path}.dir"))?;
    }
    let timeout_ms = duration_at(cfg.timeout(), &format!("{path}.timeout"))?;
    if timeout_ms == 0 {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.timeout must be greater than \"0s\" (got \"{}\")",
                cfg.timeout()
            ),
            ExitCode::InvalidArgs,
        )
        .with_detail("field", format!("{path}.timeout").into())
        .with_hint(
            "Set a positive duration such as `30s` or omit `timeout` to use the default (`30s`).",
        ));
    }
    Ok(())
}

fn require_probe(
    path: &str,
    probe: &str,
    target: Option<&str>,
    options: &[(&str, bool)],
) -> RuntreeResult<()> {
    let (field, message) = match target {
        None => {
            let Some((option, _)) = options.iter().find(|(_, set)| *set) else {
                return Ok(());
            };
            (
                format!("{path}.{option}"),
                format!("requires an explicit {probe} probe"),
            )
        }
        Some(text) if text.trim().is_empty() => {
            (format!("{path}.{probe}"), "cannot be empty".into())
        }
        Some(_) => return Ok(()),
    };
    Err(RuntreeError::new(
        "CONFIG_INVALID",
        format!("{field} {message}"),
        ExitCode::InvalidArgs,
    )
    .with_detail("field", field.into())
    .with_hint(format!(
        "Configure {path}.{probe} or remove the unused option."
    )))
}

fn validate_ready_check(
    ready: &ReadyCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    require_probe(
        path,
        "http",
        ready.http.as_deref(),
        &[
            ("headers", !ready.headers.is_empty()),
            ("responseHeaders", !ready.response_headers.is_empty()),
            ("json", !ready.json.is_empty()),
            ("bodyContains", ready.body_contains.is_some()),
            ("bodyNotContains", ready.body_not_contains.is_some()),
            ("status", ready.status != default_ready_status()),
        ],
    )?;
    validate_header_names(&ready.headers, &format!("{path}.headers"))?;
    validate_header_names(&ready.response_headers, &format!("{path}.responseHeaders"))?;
    require_probe(
        path,
        "command",
        ready.command.as_deref(),
        &[
            ("shell", ready.shell.is_some()),
            ("dir", ready.dir.is_some()),
            ("envFrom", ready.env_from.is_some()),
        ],
    )?;
    require_probe(
        path,
        "tcp",
        ready.tcp.as_deref(),
        &[
            ("tcpSend", ready.tcp_send.is_some()),
            ("tcpExpect", ready.tcp_expect.is_some()),
        ],
    )?;
    if ready.tcp.is_none() && ready.http.is_none() && ready.command.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"tcp\", \"http\", or \"command\""),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref env_from) = ready.env_from
        && !services.contains_key(env_from)
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.envFrom references unknown service \"{env_from}\""),
            ExitCode::InvalidArgs,
        ));
    }
    if !(100..=599).contains(&ready.status) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.status must be between 100 and 599"),
            ExitCode::InvalidArgs,
        ));
    }
    duration_at(&ready.timeout, &format!("{path}.timeout"))?;
    duration_at(&ready.interval, &format!("{path}.interval"))?;
    Ok(())
}

fn validate_health_check(
    health: &ServiceHealthConfig,
    has_ready: bool,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    match health {
        ServiceHealthConfig::Enabled(false) => Ok(()),
        ServiceHealthConfig::Enabled(true) => {
            if !has_ready {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}: true requires a `ready:` probe on this service (or specify explicit http/tcp/command fields on `health:`)"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Add a `ready:` check on this service, or configure `health: { http: \"...\" }` directly.",
                ));
            }
            Ok(())
        }
        ServiceHealthConfig::Detailed(obj) => {
            require_probe(
                path,
                "http",
                obj.http.as_deref(),
                &[
                    ("headers", !obj.headers.is_empty()),
                    ("responseHeaders", !obj.response_headers.is_empty()),
                    ("json", !obj.json.is_empty()),
                    ("bodyContains", obj.body_contains.is_some()),
                    ("bodyNotContains", obj.body_not_contains.is_some()),
                    ("status", obj.status != default_ready_status()),
                ],
            )?;
            validate_header_names(&obj.headers, &format!("{path}.headers"))?;
            validate_header_names(&obj.response_headers, &format!("{path}.responseHeaders"))?;
            require_probe(
                path,
                "command",
                obj.command.as_deref(),
                &[
                    ("shell", obj.shell.is_some()),
                    ("dir", obj.dir.is_some()),
                    ("envFrom", obj.env_from.is_some()),
                ],
            )?;
            require_probe(
                path,
                "tcp",
                obj.tcp.as_deref(),
                &[
                    ("tcpSend", obj.tcp_send.is_some()),
                    ("tcpExpect", obj.tcp_expect.is_some()),
                ],
            )?;
            if !obj.has_explicit_probe() && !has_ready {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path} must specify at least one of \"tcp\", \"http\", or \"command\" (or the service must define a `ready:` probe to inherit)"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Set `http`, `tcp`, or `command` on `health:`, or add a `ready:` probe on this service.",
                ));
            }
            if let Some(ref env_from) = obj.env_from
                && !services.contains_key(env_from)
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.envFrom references unknown service \"{env_from}\""),
                    ExitCode::InvalidArgs,
                ));
            }
            if !(100..=599).contains(&obj.status) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.status must be between 100 and 599"),
                    ExitCode::InvalidArgs,
                ));
            }
            let interval_ms = duration_at(&obj.interval, &format!("{path}.interval"))?;
            if interval_ms < 1_000 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.interval must be at least \"1s\" (got \"{}\")",
                        obj.interval
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
            let timeout_ms = duration_at(&obj.timeout, &format!("{path}.timeout"))?;
            if timeout_ms < 200 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.timeout must be at least \"200ms\" (got \"{}\")",
                        obj.timeout
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
            if obj.failures == 0 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.failures must be >= 1"),
                    ExitCode::InvalidArgs,
                ));
            }
            Ok(())
        }
    }
}

fn validate_verify_check(
    check_id: &str,
    check: &VerifyCheckConfig,
    services: &BTreeMap<String, ServiceConfig>,
    path: &str,
) -> RuntreeResult<()> {
    if !is_valid_identifier(check_id) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("Invalid verify check ID \"{check_id}\""),
            ExitCode::InvalidArgs,
        ));
    }
    require_probe(
        path,
        "http",
        check.http.as_deref(),
        &[
            ("headers", !check.headers.is_empty()),
            ("responseHeaders", !check.response_headers.is_empty()),
            ("body", check.body.is_some()),
            ("json", !check.json.is_empty()),
            ("bodyContains", check.body_contains.is_some()),
            ("bodyNotContains", check.body_not_contains.is_some()),
            ("status", check.status != default_ready_status()),
            ("method", !check.method.eq_ignore_ascii_case("GET")),
        ],
    )?;
    validate_header_names(&check.headers, &format!("{path}.headers"))?;
    validate_header_names(&check.response_headers, &format!("{path}.responseHeaders"))?;
    require_probe(
        path,
        "command",
        check.command.as_deref(),
        &[("shell", check.shell.is_some()), ("dir", check.dir != ".")],
    )?;
    if check.http.is_none() && check.command.is_none() {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path} must specify at least one of \"http\" or \"command\""),
            ExitCode::InvalidArgs,
        ));
    }
    let method_upper = check.method.trim().to_ascii_uppercase();
    if !matches!(
        method_upper.as_str(),
        "GET" | "HEAD" | "POST" | "PUT" | "PATCH" | "DELETE" | "OPTIONS"
    ) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!(
                "{path}.method is unsupported (expected GET, HEAD, POST, PUT, PATCH, DELETE, or OPTIONS)"
            ),
            ExitCode::InvalidArgs,
        ));
    }
    if !(100..=599).contains(&check.status) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.status must be between 100 and 599"),
            ExitCode::InvalidArgs,
        ));
    }
    if let Some(ref env_from) = check.env_from
        && !services.contains_key(env_from)
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            format!("{path}.envFrom references unknown service \"{env_from}\""),
            ExitCode::InvalidArgs,
        ));
    }
    duration_at(&check.timeout, &format!("{path}.timeout"))?;
    Ok(())
}

fn validate_header_names(headers: &BTreeMap<String, String>, path: &str) -> RuntreeResult<()> {
    for name in headers.keys() {
        let valid = !name.is_empty()
            && name.bytes().all(|b| {
                matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                        | b'0'..=b'9'
                        | b'A'..=b'Z'
                        | b'a'..=b'z'
                )
            });
        if !valid {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("{path}: invalid HTTP header name"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", path.to_string().into()));
        }
    }
    Ok(())
}

fn validate_route_config(
    route: &ServiceRouteConfig,
    global_mode: RouteMode,
    path: &str,
) -> RuntreeResult<()> {
    if let ServiceRouteConfig::Detailed(obj) = route {
        let effective_mode = obj.mode.unwrap_or(global_mode);

        if let Some(ref entry_path) = obj.path {
            let trimmed = entry_path.trim();
            if trimmed.is_empty() || !trimmed.starts_with('/') {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid {path}.path: must start with \"/\" (e.g. \"/app\")"),
                    ExitCode::InvalidArgs,
                ));
            }
        }
        if let Some(ref host) = obj.host {
            if !is_valid_direct_host(host) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "Invalid {path}.host: expected a hostname or IP without scheme, port, or path (e.g. \"app.example.test\")"
                    ),
                    ExitCode::InvalidArgs,
                ));
            }
            if effective_mode == RouteMode::Proxy {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.host is only supported with `mode: direct` (current effective mode is `proxy`)"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "Set `route.mode: direct` (or top-level `routing.mode: direct`) for custom direct hosts, or use `route.subdomain` / `route.name` in proxy mode.",
                ));
            }
        }
        if let Some(ref bh) = obj.bind_host
            && !is_valid_direct_host(bh)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "Invalid {path}.bindHost: expected a bind IP or hostname (e.g. \"127.0.0.1\" or \"0.0.0.0\")"
                ),
                ExitCode::InvalidArgs,
            ));
        }
        if effective_mode == RouteMode::Proxy && obj.protocol.is_some() {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!(
                    "{path}.protocol only applies to `mode: direct`; in proxy mode configure top-level `routing.https: true` instead"
                ),
                ExitCode::InvalidArgs,
            ));
        }
        if effective_mode == RouteMode::Direct {
            if !obj.paths.is_empty() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!(
                        "{path}.paths (reverse-proxy path mounts) is only supported in `proxy` mode"
                    ),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "For a direct service entry path (e.g. \"/app\"), use singular `route.path: \"/app\"`, or switch to `mode: proxy`.",
                ));
            }
            if obj.subdomain.is_some() || obj.name.is_some() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("{path}.subdomain / {path}.name only apply to `proxy` mode"),
                    ExitCode::InvalidArgs,
                )
                .with_hint(
                    "In `direct` mode, set `route.host` (or top-level `routing.host`) instead.",
                ));
            }
        }
        if let Some(sub) = &obj.subdomain
            && !is_valid_route_name(sub)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid {path}.subdomain"),
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(name) = &obj.name
            && !is_valid_route_name(name)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid {path}.name"),
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(pv) = &obj.port_var
            && !is_valid_env_key(pv)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid {path}.portVar: expected an environment variable name"),
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(hv) = &obj.host_var
            && !is_valid_env_key(hv)
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid {path}.hostVar: expected an environment variable name"),
                ExitCode::InvalidArgs,
            ));
        }
        if let Some(port) = obj.app_port
            && port == 0
        {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid appPort 0 at {path}"),
                ExitCode::InvalidArgs,
            ));
        }
        for p in &obj.paths {
            let trimmed = p.trim();
            if trimmed.is_empty() || !trimmed.starts_with('/') {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    format!("Invalid {path}.paths: every path prefix must start with \"/\""),
                    ExitCode::InvalidArgs,
                ));
            }
        }
    }
    Ok(())
}

fn is_valid_uri_scheme_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+.-".contains(&b))
}

fn validate_open_preferences(open: &OpenPreferencesConfig) -> RuntreeResult<()> {
    if open
        .trusted_schemes
        .iter()
        .any(|s| !is_trustable_uri_scheme(s))
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            "open.trustedSchemes contains an invalid or prohibited URI scheme",
            ExitCode::InvalidArgs,
        )
        .with_detail("field", "open.trustedSchemes".into())
        .with_hint(
            "Use bare native scheme names such as `my-editor` in `~/.runtree/config.yaml` or your personal `runtree.local.yaml`.",
        ));
    }
    for (scheme, app) in &open.schemes {
        if !is_valid_uri_scheme_name(scheme) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "open.schemes contains an invalid URI scheme key",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "open.schemes".into())
            .with_hint("Use bare URI scheme names without `:` or whitespace (for example `https` or `postgresql`)."));
        }
        if app.trim().is_empty() || app.chars().any(char::is_control) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid open.schemes.{scheme}: launcher value must be non-empty without control characters"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", format!("open.schemes.{scheme}").into())
            .with_hint("Specify an application name or `\"none\"` to print/copy URLs without launching an app."));
        }
    }
    for (name, target) in &open.apps {
        if name.trim().is_empty() || name.chars().any(char::is_control) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "open.apps contains an empty or invalid application key",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "open.apps".into()));
        }
        if target.trim().is_empty() || target.chars().any(char::is_control) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                format!("Invalid open.apps.{name}: replacement app must be non-empty without control characters"),
                ExitCode::InvalidArgs,
            )
            .with_detail("field", format!("open.apps.{name}").into())
            .with_hint("Specify a replacement application name or `\"none\"`."));
        }
    }
    Ok(())
}

fn validate_proxy_config(proxy: &ProxyConfig) -> RuntreeResult<()> {
    let url_ok = !proxy.url.is_empty()
        && !proxy
            .url
            .chars()
            .any(|c| c.is_control() || c.is_whitespace())
        && url::Url::parse(&proxy.url).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h") && u.host().is_some()
        });
    if !url_ok {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            "Invalid proxy.url: expected an http, https, socks5, or socks5h URL with a host and no whitespace",
            ExitCode::InvalidArgs,
        )
        .with_detail("field", "proxy.url".into())
        .with_hint("Use a proxy URL such as \"http://127.0.0.1:9090\" or \"socks5h://127.0.0.1:1080\"."));
    }
    if let Some(ref ca_cert) = proxy.ca_cert
        && (ca_cert.trim().is_empty() || ca_cert.chars().any(char::is_control))
    {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            "Invalid proxy.caCert: path must be non-empty without control characters",
            ExitCode::InvalidArgs,
        )
        .with_detail("field", "proxy.caCert".into()));
    }
    if proxy.no_proxy.chars().any(char::is_control) {
        return Err(RuntreeError::new(
            "CONFIG_INVALID",
            "Invalid proxy.noProxy: must not contain control characters",
            ExitCode::InvalidArgs,
        )
        .with_detail("field", "proxy.noProxy".into()));
    }
    Ok(())
}

impl MachineConfig {
    /// Validates semantic constraints on machine-wide configuration (`~/.runtree/config.yaml` or `/etc/runtree/config.yaml`).
    pub fn validate(&self) -> RuntreeResult<()> {
        if self.limits.max_active_runs == Some(0) {
            return Err(RuntreeError::new(
                "CONFIG_INVALID",
                "Invalid limits.maxActiveRuns 0: must be at least 1",
                ExitCode::InvalidArgs,
            )
            .with_detail("field", "limits.maxActiveRuns".into())
            .with_hint("Set `limits.maxActiveRuns` to a positive integer or omit it."));
        }
        if let Some(ref raw) = self.limits.idle_timeout {
            let secs = parse_age_duration_secs(raw).map_err(|mut err| {
                err.code = "CONFIG_INVALID".to_string();
                err.message = format!("Invalid limits.idleTimeout: {}", err.message);
                err.with_detail("field", "limits.idleTimeout".into())
                    .with_hint("Use a positive duration such as \"30m\" or \"2h\".")
            })?;
            if secs == 0 {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid limits.idleTimeout: duration must be greater than 0",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "limits.idleTimeout".into())
                .with_hint("Use a positive duration such as \"30m\" or \"2h\"."));
            }
        }
        if let Some(ref routing) = self.routing {
            if let Some(ref tld) = routing.tld
                && !is_valid_tld(tld)
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.tld: expected a domain suffix",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "routing.tld".into()));
            }
            if routing.port == Some(0) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.port 0: port must be between 1 and 65535",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "routing.port".into()));
            }
            if let Some(ref bind) = routing.bind
                && bind.trim().parse::<std::net::IpAddr>().is_err()
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.bind: expected an IP address like \"127.0.0.1\" or \"0.0.0.0\"",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "routing.bind".into()));
            }
            if routing.cert.is_some() != routing.key.is_some() {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "routing.cert and routing.key must be provided together",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "routing.cert".into()));
            }
            if let Some(ref cert) = routing.cert
                && (cert.trim().is_empty() || cert.chars().any(|c| c.is_control()))
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.cert: path cannot be empty or contain control characters",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "routing.cert".into()));
            }
            if let Some(ref key) = routing.key
                && (key.trim().is_empty() || key.chars().any(|c| c.is_control()))
            {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid routing.key: path cannot be empty or contain control characters",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "routing.key".into()));
            }
        }
        if let Some(ref open) = self.open {
            validate_open_preferences(open)?;
        }
        if let Some(ref proxy) = self.proxy {
            validate_proxy_config(proxy)?;
        }
        if let Some(ref wt) = self.worktree
            && let Some(ref base_dir) = wt.base_dir
        {
            let trimmed = base_dir.trim();
            if trimmed.is_empty() || base_dir.chars().any(char::is_control) {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid worktree.baseDir: must be a non-empty path without control characters",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "worktree.baseDir".into()));
            }
            if trimmed.starts_with('~') && trimmed != "~" && !trimmed.starts_with("~/") {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid worktree.baseDir: `~user` home expansion is not supported; use `~/` or an absolute path",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "worktree.baseDir".into())
                .with_hint("Use `~/...` for your own home directory or an explicit absolute path."));
            }
            let without_repo = trimmed.replace("{repo}", "");
            if without_repo.contains('{') || without_repo.contains('}') {
                return Err(RuntreeError::new(
                    "CONFIG_INVALID",
                    "Invalid worktree.baseDir: unsupported placeholder (only `{repo}` is allowed)",
                    ExitCode::InvalidArgs,
                )
                .with_detail("field", "worktree.baseDir".into())
                .with_hint(
                    "Remove unknown `{...}` placeholders or use `{repo}` for the repository slug.",
                ));
            }
        }
        Ok(())
    }
}
