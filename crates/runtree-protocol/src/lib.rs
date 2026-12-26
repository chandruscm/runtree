#![warn(clippy::print_stdout, clippy::print_stderr)]

pub mod config;
pub mod exit_code;
pub mod redact;
pub mod rpc;
pub mod status;
pub mod template;

pub use config::*;
pub use exit_code::*;
pub use redact::*;
pub use rpc::*;
pub use status::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn parses_durations_accurately() {
        assert_eq!(parse_duration_ms("250ms").unwrap(), 250);
        assert_eq!(parse_duration_ms("20s").unwrap(), 20_000);
        assert_eq!(parse_duration_ms("2m").unwrap(), 120_000);
        assert!(parse_duration_ms("5h").is_err());
        assert!(parse_duration_ms("abc").is_err());
    }

    #[test]
    fn validates_env_keys_and_identifiers() {
        assert!(is_valid_env_key("DATABASE_URL"));
        assert!(is_valid_env_key("_PRIVATE"));
        assert!(!is_valid_env_key("1BAD"));
        assert!(!is_valid_env_key("FOO;rm -rf /"));
        assert!(is_valid_identifier("api-v2.local"));
        assert!(!is_valid_identifier("../escape"));
    }

    #[test]
    fn redacts_provenance_secrets_in_env_text_and_errors() {
        let mut env = BTreeMap::new();
        env.insert("APP_SECRET".to_string(), "super-secret-123".to_string());
        env.insert("SHORT_PIN".to_string(), "1234".to_string());
        env.insert("EMPTY_SECRET".to_string(), "".to_string());
        env.insert(
            "UNMARKED_API_TOKEN".to_string(),
            "not-declared-secret".to_string(),
        );
        env.insert(
            "DERIVED_DSN".to_string(),
            "postgres://admin:super-secret-123@127.0.0.1:5432/app".to_string(),
        );
        env.insert("PORT".to_string(), "3000".to_string());

        let tainted = std::collections::BTreeSet::from([
            "APP_SECRET".to_string(),
            "SHORT_PIN".to_string(),
            "EMPTY_SECRET".to_string(),
        ]);
        let mut sensitive = SensitiveValues::default();
        sensitive.record_secret("super-secret-123");
        sensitive.record_secret("1234");

        let redacted = sensitive.redact_env(&env, &tainted, false);
        assert_eq!(redacted.get("APP_SECRET").unwrap(), REDACTED);
        // Short tainted secrets still redact whole-value in env maps.
        assert_eq!(redacted.get("SHORT_PIN").unwrap(), REDACTED);
        assert_eq!(redacted.get("EMPTY_SECRET").unwrap(), "");
        // Unmarked variables are never guessed by key-name heuristics.
        assert_eq!(
            redacted.get("UNMARKED_API_TOKEN").unwrap(),
            "not-declared-secret"
        );
        // Embedded known secrets redact in-place inside non-tainted values.
        assert_eq!(
            redacted.get("DERIVED_DSN").unwrap().as_str(),
            format!("postgres://admin:{REDACTED}@127.0.0.1:5432/app")
        );
        assert_eq!(redacted.get("PORT").unwrap(), "3000");

        let revealed = sensitive.redact_env(&env, &tainted, true);
        assert_eq!(revealed.get("APP_SECRET").unwrap(), "super-secret-123");
        assert_eq!(revealed.get("SHORT_PIN").unwrap(), "1234");

        // Zero-heuristic guarantee: arbitrary Bearer / URL paths / identifiers are untouched.
        assert_eq!(
            sensitive.redact("http://localhost:3036/packs-dev/@vite/client Bearer arbitrary_tok"),
            "http://localhost:3036/packs-dev/@vite/client Bearer arbitrary_tok"
        );
        // Known provenance secret inside Authorization/URL/error is redacted everywhere.
        let err = sensitive.redact_error(
            RuntreeError::new(
                "PROBE_FAILED",
                "Authorization: Bearer super-secret-123 failed",
                ExitCode::GeneralError,
            )
            .with_detail(
                "url",
                serde_json::json!("https://u:super-secret-123@h.test"),
            ),
        );
        assert!(!err.message.contains("super-secret-123"));
        assert!(err.message.contains(REDACTED));
        assert!(
            !serde_json::to_string(&err.details)
                .unwrap()
                .contains("super-secret-123")
        );
    }

    #[test]
    fn validates_routing_port_project_slug_and_task_depends_on() {
        let bad_port: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "routing": { "port": 0 },
            "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(bad_port.validate().is_err());

        let bad_project: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "../escape",
            "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(bad_project.validate().is_err());

        let bad_task_dep: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
            "tasks": { "seed": { "command": "echo seed", "dependsOn": ["missing_db"] } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(bad_task_dep.validate().is_err());
    }

    #[test]
    fn generates_json_schema() {
        let schema = build_runtree_json_schema();
        let text = serde_json::to_string(&schema).unwrap();
        assert!(text.contains("RuntreeConfig"));
        assert!(text.contains("routing"));
        assert!(text.contains("environments"));
        assert!(text.contains("query"));
        assert!(schema["$defs"]["ReadyCheckConfig"]["properties"]["command"].is_object());
        assert!(schema["$defs"]["TaskCheck"]["properties"]["skipOn"].is_object());
        assert!(text.contains("worktree.slug"));
        assert!(text.contains("RouteMode"));
        assert!(text.contains("PrerequisiteCheckConfig"));
        assert!(text.contains("envJsonPatch"));
        for definition in schema["$defs"]
            .as_object()
            .unwrap()
            .values()
            .chain([&schema])
        {
            if definition["properties"].is_object() {
                assert_eq!(definition["additionalProperties"], false, "{definition}");
            }
        }
        assert_eq!(
            schema["$defs"]["EnvironmentConfig"]["properties"]["exports"]["additionalProperties"],
            true
        );
    }

    #[test]
    fn personal_schema_relaxes_only_mergeable_maps() {
        let schema = build_personal_json_schema();
        let strict = build_runtree_json_schema();
        assert_eq!(schema["if"]["required"], serde_json::json!(["configMode"]));
        assert_eq!(schema["if"]["properties"]["configMode"]["const"], "merge");
        assert_eq!(schema["else"]["required"], strict["required"]);
        let service = &schema["else"]["properties"]["services"]["additionalProperties"];
        assert_eq!(service["required"], serde_json::json!(["environments"]));
        assert!(schema["$defs"]["ServiceConfig"].get("required").is_none());
        let env = &service["properties"]["environments"]["additionalProperties"]["properties"];
        assert_eq!(
            env["envCommand"]["required"],
            serde_json::json!(["command"])
        );
        assert_eq!(
            env["links"]["additionalProperties"]["required"],
            serde_json::json!(["url"])
        );
        let task = &schema["else"]["properties"]["tasks"]["additionalProperties"]["properties"];
        assert_eq!(task["check"]["required"], serde_json::json!(["command"]));
        assert_eq!(task["watch"]["required"], serde_json::json!(["paths"]));
        for definition in ["EnvFileObject", "SplitConfig"] {
            assert_eq!(schema["$defs"][definition], strict["$defs"][definition]);
        }
    }

    #[test]
    fn validates_direct_mode_routes_env_json_and_prerequisites() {
        // Valid direct mode config with custom host, path, envJson, envJsonPatch, and prerequisites
        let valid: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "condens",
            "routing": {
                "mode": "direct",
                "https": true,
                "host": "local.condens.io"
            },
            "prerequisites": {
                "cert": { "file": "certs/local.pem", "hint": "Generate local TLS cert" },
                "dns": { "host": "local.condens.io", "expectLoopback": true },
                "node": { "command": "node --version", "environments": ["local"] }
            },
            "services": {
                "webapp": { "environments": { "local": {
                    "command": "npm run dev",
                    "route": { "path": "/app" },
                    "envJson": { "URLS": { "eu": "{{ origin }}" } },
                    "envJsonPatch": { "REGIONS": { "eu": "{{ origin }}" } }
                } } }
            },
            "presets": { "local": { "webapp": "local" } }
        }))
        .unwrap();
        assert!(
            valid.validate().is_ok(),
            "expected valid config: {:?}",
            valid.validate()
        );

        // Invalid: `paths` on direct route
        let bad_direct_paths: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "routing": { "mode": "direct", "host": "local.example.io" },
            "services": {
                "api": { "environments": { "local": { "command": "node app.js", "route": { "paths": ["/api"] } } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_direct_paths.validate().is_err());

        // Invalid: `subdomain` on direct route
        let bad_direct_sub: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "routing": { "mode": "direct" },
            "services": {
                "api": { "environments": { "local": { "command": "node app.js", "route": { "subdomain": "api" } } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_direct_sub.validate().is_err());

        // Invalid: `host` on proxy route
        let bad_proxy_host: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": { "command": "node app.js", "route": { "host": "local.example.io" } } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_proxy_host.validate().is_err());

        // Invalid: `route.path` missing leading slash
        let bad_path: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "routing": { "mode": "direct" },
            "services": {
                "web": { "environments": { "local": { "command": "npm run dev", "route": { "path": "app" } } } }
            },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(bad_path.validate().is_err());

        // Invalid: bad envJson key
        let bad_env_json_key: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": { "web": { "environments": { "local": { "envJson": { "1BAD-KEY": { "a": 1 } }, "command": "echo hi" } } } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(bad_env_json_key.validate().is_err());

        // Invalid: prerequisite with zero checks
        let empty_prereq: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "prerequisites": { "empty": { "hint": "nothing configured" } },
            "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(empty_prereq.validate().is_err());

        // Invalid: prerequisite referencing unknown service in skipIfReused
        let bad_prereq_svc: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "prerequisites": { "aws": { "command": "aws --version", "skipIfReused": "missing_svc" } },
            "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(bad_prereq_svc.validate().is_err());

        // Selection-only requires validation: valid peer, rejects unknown and self-reference.
        let valid_requires: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "editor": { "environments": { "local": { "command": "echo ed" } } },
                "cutter": { "environments": { "knife": { "command": "echo cut", "requires": ["editor"] } } }
            }
        }))
        .unwrap();
        assert!(valid_requires.validate().is_ok());

        let self_requires: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "cutter": { "environments": { "knife": { "command": "echo cut", "requires": ["cutter"] } } }
            }
        }))
        .unwrap();
        assert!(self_requires.validate().is_err());

        let unknown_requires: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "cutter": { "environments": { "knife": { "command": "echo cut", "requires": ["missing"] } } }
            }
        }))
        .unwrap();
        assert!(unknown_requires.validate().is_err());

        // Valid & invalid worktree.clone paths
        let valid_clone: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "worktree": {
                "clone": ["node_modules", "backend/node_modules"],
            },
            "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
            "presets": { "local": { "web": "local" } }
        }))
        .unwrap();
        assert!(valid_clone.validate().is_ok());

        for bad_path in ["../escape", "/abs/path", ".git", ".git/objects", ""] {
            let bad_clone: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "demo",
                "worktree": { "clone": [bad_path] },
                "services": { "web": { "environments": { "local": { "command": "echo hi" } } } },
                "presets": { "local": { "web": "local" } }
            }))
            .unwrap();
            assert!(
                bad_clone.validate().is_err(),
                "expected invalid clone path: {bad_path}"
            );
        }

        // Age duration parser (`wt gc --stale`)
        assert_eq!(parse_age_duration_secs("0s").unwrap(), 0);
        assert_eq!(parse_age_duration_secs("45s").unwrap(), 45);
        assert_eq!(parse_age_duration_secs("10m").unwrap(), 600);
        assert_eq!(parse_age_duration_secs("24h").unwrap(), 86_400);
        assert_eq!(parse_age_duration_secs("7d").unwrap(), 604_800);
        assert_eq!(parse_age_duration_secs("2w").unwrap(), 1_209_600);
        assert!(parse_age_duration_secs("").is_err());
        assert!(parse_age_duration_secs("5y").is_err());
        assert!(parse_age_duration_secs("-1d").is_err());
        assert!(parse_age_duration_secs("abc").is_err());

        // Continuous health check validation
        let valid_health_inherit: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": {
                    "command": "npm start",
                    "ready": { "http": "http://127.0.0.1:4000/health" },
                    "health": true
                } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(valid_health_inherit.validate().is_ok());

        let valid_health_explicit: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": {
                    "command": "npm start",
                    "health": {
                        "http": "http://127.0.0.1:4000/health",
                        "interval": "10s",
                        "timeout": "2s",
                        "failures": 2,
                        "action": "restart"
                    }
                } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(valid_health_explicit.validate().is_ok());

        // Invalid: health: true without ready
        let bad_health_no_ready: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": { "api": { "environments": { "local": { "command": "npm start", "health": true } } } },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_health_no_ready.validate().is_err());

        // Invalid: interval < 1s
        let bad_health_interval: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": {
                    "command": "npm start",
                    "health": { "http": "http://127.0.0.1:4000/health", "interval": "500ms" }
                } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_health_interval.validate().is_err());

        // Invalid: failures == 0
        let bad_health_failures: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": {
                    "command": "npm start",
                    "health": { "http": "http://127.0.0.1:4000/health", "failures": 0 }
                } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_health_failures.validate().is_err());

        // Dynamic `envCommand:` validation
        let valid_env_cmd: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": {
                    "command": "npm start",
                    "envCommand": {
                        "command": "aws secretsmanager get-secret-value --secret-id dev",
                        "format": "json",
                        "ttl": "10m",
                        "timeout": "10s",
                        "required": false,
                        "hint": "aws sso login"
                    }
                } } }
            },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(valid_env_cmd.validate().is_ok());

        let bad_env_cmd_empty: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": { "api": { "environments": { "local": { "envCommand": "   ", "command": "npm start" } } } },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_env_cmd_empty.validate().is_err());

        let bad_env_cmd_timeout: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": { "api": { "environments": { "local": { "envCommand": { "command": "echo A=1", "timeout": "50ms" }, "command": "npm start" } } } },
            "presets": { "local": { "api": "local" } }
        }))
        .unwrap();
        assert!(bad_env_cmd_timeout.validate().is_err());
    }

    #[test]
    fn validates_compatible_with_and_structured_exports() {
        let valid: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "db": {
                    "environments": {
                        "staging": {
                            "exports": {
                                "urls": { "eu": "https://eu.example.test", "us": "https://us.example.test" },
                                "retries": 3,
                                "tls": true
                            },
                            "compatibleWith": { "api": ["staging", "local"] }
                        },
                        "testing": {
                            "exports": { "host": "127.0.0.1" },
                            "compatibleWith": { "api": "testing" }
                        }
                    }
                },
                "api": {
                    "environments": {
                        "staging": { "url": "https://api-staging.example.test" },
                        "testing": { "url": "https://api-testing.example.test" },
                        "local": { "command": "echo ok", "dependsOn": ["db"] }
                    }
                }
            }
        }))
        .unwrap();
        assert!(
            valid.validate().is_ok(),
            "unexpected error: {:?}",
            valid.validate()
        );

        // Self-reference rejected
        let self_ref: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "staging": { "url": "https://a.example.test", "compatibleWith": { "api": ["staging"] } }
                    }
                }
            }
        }))
        .unwrap();
        assert!(self_ref.validate().is_err());

        // Unknown service rejected
        let unknown_svc: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "staging": { "url": "https://a.example.test", "compatibleWith": { "missing": ["local"] } }
                    }
                }
            }
        }))
        .unwrap();
        assert!(unknown_svc.validate().is_err());

        // Empty list rejected
        let empty_list: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "staging": { "url": "https://a.example.test", "compatibleWith": { "db": [] } }
                    }
                },
                "db": { "environments": { "local": { "exports": { "host": "127.0.0.1" } } } }
            }
        }))
        .unwrap();
        assert!(empty_list.validate().is_err());

        // Unknown environment on target service rejected with available list hint
        let unknown_env: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "staging": { "url": "https://a.example.test", "compatibleWith": { "db": ["prod"] } }
                    }
                },
                "db": { "environments": { "staging": { "exports": { "host": "127.0.0.1" } } } }
            }
        }))
        .unwrap();
        let err = unknown_env.validate().unwrap_err();
        assert_eq!(err.code, "CONFIG_INVALID");
        assert!(err.hint.unwrap_or_default().contains("staging"));
    }

    #[test]
    fn redacts_secrets_through_structured_exports() {
        let mut sensitive = SensitiveValues::default();
        let secret_blob = serde_json::json!({
            "apiToken": "nested-secret-xyz",
            "nested": [{ "password": "array-secret-456" }],
            "dsn": "postgres://admin:dsn-pass-22@db.local:5432/app"
        });
        sensitive.record_secret_json(&secret_blob);
        sensitive.record_secret("outer-key-secret-789");
        // Whitespace-only secrets must never poison redaction of spaces across text.
        sensitive.record_secret("   ");
        assert_eq!(sensitive.redact("hello world + more"), "hello world + more");

        let mut env = BTreeMap::new();
        env.insert("PUBLIC_LABEL".into(), "visible-val".into());
        env.insert("RENAMED_NESTED".into(), "nested-secret-xyz".into());
        env.insert("RENAMED_ARRAY".into(), "array-secret-456".into());
        env.insert("RENAMED_OUTER".into(), "outer-key-secret-789".into());
        env.insert("RENAMED_DSN_PW".into(), "dsn-pass-22".into());
        let empty_taint = std::collections::BTreeSet::new();
        let redacted = sensitive.redact_env(&env, &empty_taint, false);
        assert_eq!(redacted["PUBLIC_LABEL"], "visible-val");
        assert_eq!(redacted["RENAMED_NESTED"], REDACTED);
        assert_eq!(redacted["RENAMED_ARRAY"], REDACTED);
        assert_eq!(redacted["RENAMED_OUTER"], REDACTED);
        assert_eq!(redacted["RENAMED_DSN_PW"], REDACTED);
    }

    #[test]
    fn validates_public_url_templates_and_hardened_config_rules() {
        let base = |url: &str| {
            serde_json::from_value::<RuntreeConfig>(serde_json::json!({
                "version": 1,
                "project": "demo",
                "services": {
                    "api": {
                        "environments": {
                            "remote": { "url": url }
                        }
                    }
                }
            }))
            .unwrap()
        };

        // Prefix `${...}` before a valid `{{ ... }}` must be rejected.
        let err = base("https://${HOST}/{{ services.api.exports.path }}")
            .validate()
            .unwrap_err();
        assert_eq!(err.code, "TEMPLATE_CONTEXT_UNAVAILABLE");

        // Bare/trailing optional ref and `?? null` in `url` return TEMPLATE_INVALID.
        let err = base("{{ services.api?.exports.url }}")
            .validate()
            .unwrap_err();
        assert_eq!(err.code, "TEMPLATE_INVALID");
        let err = base("{{ services.api?.exports.url ?? null }}")
            .validate()
            .unwrap_err();
        assert_eq!(err.code, "TEMPLATE_INVALID");

        // Optional peer export fallback with quoted literal succeeds.
        base(r#"{{ services.api?.exports.url ?? "https://fallback.example.test" }}"#)
            .validate()
            .unwrap();

        // Version check runs before contexts::validate.
        let v2: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 2,
            "project": "demo",
            "contexts": { "bad.id": {} },
            "services": { "api": { "environments": { "local": { "command": "./run" } } } }
        }))
        .unwrap();
        let err = v2.validate().unwrap_err();
        assert!(
            err.message.contains("Unsupported config version 2"),
            "{}",
            err.message
        );

        // Self-dependsOn, templated project, command+blank file, ready.envFrom without command,
        // invalid request header names, and leading-space absolute task.watch are all rejected.
        let bad_cases = vec![
            serde_json::json!({
                "version": 1, "project": "{{ worktree.slug }}",
                "services": { "a": { "environments": { "local": { "command": "./a" } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "demo",
                "services": { "a": { "environments": { "local": { "command": "./a", "dependsOn": ["a"] } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "demo",
                "services": { "a": { "environments": { "local": { "command": "./a" } } } },
                "tasks": { "t": { "command": "echo hi", "file": "" } }
            }),
            serde_json::json!({
                "version": 1, "project": "demo",
                "services": { "a": { "environments": { "local": {
                    "command": "./a",
                    "ready": { "http": "http://127.0.0.1:8080/health", "envFrom": "a" }
                } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "demo",
                "services": { "a": { "environments": { "local": {
                    "command": "./a",
                    "ready": { "http": "http://127.0.0.1:8080/health", "headers": { "Bad Header": "v" } }
                } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "demo",
                "services": { "a": { "environments": { "local": { "command": "./a" } } } },
                "tasks": { "t": { "command": "echo hi", "watch": " /etc/hosts" } }
            }),
        ];
        for (idx, val) in bad_cases.into_iter().enumerate() {
            let cfg: RuntreeConfig = serde_json::from_value(val).unwrap();
            assert!(cfg.validate().is_err(), "case {idx} should fail validation");
        }

        // Schema metadata marks `contexts` as `templates: "no"`.
        let schema = build_runtree_json_schema();
        assert_eq!(
            schema["properties"]["contexts"]["x-runtree"]["templates"],
            "no"
        );
    }

    #[test]
    fn short_or_common_dev_passwords_do_not_corrupt_free_text_while_real_secrets_redact() {
        let mut env: BTreeMap<String, String> = BTreeMap::new();
        env.insert("POSTGRES_PASSWORD".into(), "postgres".into());
        env.insert("DB_PASSWORD".into(), "polar".into());
        env.insert("REDIS_PASSWORD".into(), "dev".into());
        env.insert("ADMIN_PASSWORD".into(), "password".into());
        env.insert("POSTGRES_USER".into(), "postgres".into());
        env.insert("PGDATA".into(), "/var/run/postgresql/data".into());
        env.insert(
            "APP_KEY".into(),
            "base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg=".into(),
        );
        env.insert("API_SECRET".into(), "s3cr3t99".into());
        env.insert(
            "RENAMED_APP_KEY".into(),
            "base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg=".into(),
        );
        env.insert("RENAMED_SHORT_REAL".into(), "s3cr3t99".into());

        let tainted = std::collections::BTreeSet::from([
            "POSTGRES_PASSWORD".to_string(),
            "DB_PASSWORD".to_string(),
            "REDIS_PASSWORD".to_string(),
            "ADMIN_PASSWORD".to_string(),
            "APP_KEY".to_string(),
            "API_SECRET".to_string(),
        ]);
        let mut sensitive = SensitiveValues::default();
        for k in &tainted {
            sensitive.record_secret(&env[k]);
        }

        // Tainted keys in env maps always receive whole-value redaction regardless of value length.
        let redacted_env = sensitive.redact_env(&env, &tainted, false);
        assert_eq!(redacted_env["POSTGRES_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["DB_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["REDIS_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["ADMIN_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["APP_KEY"], REDACTED);
        assert_eq!(redacted_env["API_SECRET"], REDACTED);

        // Specific provenance secrets still redact through renamed variables, JSON, and free text.
        assert_eq!(redacted_env["RENAMED_APP_KEY"], REDACTED);
        assert_eq!(redacted_env["RENAMED_SHORT_REAL"], REDACTED);
        assert_eq!(
            sensitive
                .redact("key=base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg= tok=s3cr3t99"),
            format!("key={REDACTED} tok={REDACTED}")
        );

        // Common dev values must NOT corrupt selections, paths, or non-tainted env vars.
        assert_eq!(redacted_env["POSTGRES_USER"], "postgres");
        assert_eq!(redacted_env["PGDATA"], "/var/run/postgresql/data");
        assert_eq!(
            sensitive.redact("postgres=local polar=local"),
            "postgres=local polar=local"
        );
        assert_eq!(
            sensitive.redact("/var/run/postgresql/socket in dev mode"),
            "/var/run/postgresql/socket in dev mode"
        );
        let mut json = serde_json::json!({
            "service": "postgres",
            "socket": "/var/run/postgresql/.s.PGSQL.5432",
            "leaked": "s3cr3t99"
        });
        assert!(sensitive.redact_json_value(&mut json));
        assert_eq!(json["service"], "postgres");
        assert_eq!(json["socket"], "/var/run/postgresql/.s.PGSQL.5432");
        assert_eq!(json["leaked"], REDACTED);
    }

    #[test]
    fn validates_secret_provenance_config_fields_and_patterns() {
        assert!(is_valid_secret_pattern("API_KEY"));
        assert!(is_valid_secret_pattern("AUTH_*"));
        assert!(is_valid_secret_pattern("db-password"));
        assert!(is_valid_secret_pattern("secret-*"));
        assert!(!is_valid_secret_pattern(""));
        assert!(!is_valid_secret_pattern("*"));
        assert!(!is_valid_secret_pattern("FOO*BAR"));
        assert!(!is_valid_secret_pattern("FOO**"));
        assert!(!is_valid_secret_pattern("BAD KEY"));

        let patterns = vec!["API_KEY".to_string(), "AUTH_*".to_string()];
        assert!(matches_secret_pattern("API_KEY", &patterns));
        assert!(matches_secret_pattern("AUTH_SECRET", &patterns));
        assert!(!matches_secret_pattern("AUTH", &patterns));
        assert!(!matches_secret_pattern("PORT", &patterns));

        let valid: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "server",
                            "envFiles": [
                                ".env",
                                { "path": ".env.secrets", "required": true, "secret": true }
                            ],
                            "envCommand": {
                                "command": "secret-tool dump",
                                "sensitive": false
                            },
                            "secrets": ["APP_KEY", "AUTH_*"]
                        }
                    }
                }
            },
            "tasks": {
                "seed": {
                    "command": "seed-tool",
                    "envFiles": [{ "path": ".env.seed", "secret": true }],
                    "secrets": ["SEED_TOKEN", "AWS_*"]
                }
            }
        }))
        .unwrap();
        valid.validate().unwrap();
        let env = &valid.services["api"].environments["local"];
        assert!(!env.env_files[0].is_secret());
        assert!(env.env_files[1].is_secret());
        assert!(!env.env_command.as_ref().unwrap().is_sensitive());
        assert_eq!(env.secrets, vec!["APP_KEY", "AUTH_*"]);

        // Plain string envCommand defaults to sensitive: true.
        let default_cmd: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "server",
                            "envCommand": "secret-tool dump"
                        }
                    }
                }
            }
        }))
        .unwrap();
        default_cmd.validate().unwrap();
        assert!(
            default_cmd.services["api"].environments["local"]
                .env_command
                .as_ref()
                .unwrap()
                .is_sensitive()
        );

        // Reject invalid wildcard in service or task secrets.
        let bad_svc: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "server",
                            "secrets": ["*"]
                        }
                    }
                }
            }
        }))
        .unwrap();
        assert_eq!(bad_svc.validate().unwrap_err().code, "CONFIG_INVALID");

        let bad_task: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "demo",
            "services": {
                "api": { "environments": { "local": { "command": "server" } } }
            },
            "tasks": {
                "seed": {
                    "command": "seed-tool",
                    "secrets": ["FOO*BAR"]
                }
            }
        }))
        .unwrap();
        assert_eq!(bad_task.validate().unwrap_err().code, "CONFIG_INVALID");
    }

    #[test]
    fn validates_on_demand_service_logs_config_and_schema() {
        // Shorthand, pull-only, stream-only, and full object forms on `url:` environments succeed.
        let valid: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "remotelogs",
            "services": {
                "api": {
                    "environments": {
                        "shorthand": {
                            "url": "https://api.example.test",
                            "logs": "./fetch-logs"
                        },
                        "pullOnly": {
                            "url": "https://api.example.test",
                            "logs": { "command": "./fetch-logs --since $RUNTREE_LOGS_SINCE" }
                        },
                        "streamOnly": {
                            "url": "https://api.example.test",
                            "logs": { "stream": "./tail-logs" }
                        },
                        "full": {
                            "url": "https://api.example.test",
                            "logs": {
                                "command": "./fetch-logs",
                                "stream": "./tail-logs",
                                "shell": "/bin/sh -c",
                                "dir": "scripts",
                                "timeout": "45s",
                                "interpolate": false,
                                "hint": "Verify credentials and retry."
                            }
                        }
                    }
                }
            }
        }))
        .unwrap();
        valid.validate().unwrap();
        let envs = &valid.services["api"].environments;
        assert!(envs["shorthand"].logs.as_ref().unwrap().has_pull());
        assert!(!envs["shorthand"].logs.as_ref().unwrap().has_stream());
        assert!(!envs["streamOnly"].logs.as_ref().unwrap().has_pull());
        assert!(envs["streamOnly"].logs.as_ref().unwrap().has_stream());
        assert!(!envs["full"].logs.as_ref().unwrap().interpolate());

        // Reject `logs:` on `command:` environments, `exports`-only environments, empty objects,
        // empty command/stream/shell, absolute/`..` dir, and invalid/zero timeout.
        let bad_cases = vec![
            serde_json::json!({ "command": "./serve", "logs": "./fetch-logs" }),
            serde_json::json!({ "exports": { "region": "eu" }, "logs": "./fetch-logs" }),
            serde_json::json!({ "url": "https://api.example.test", "logs": {} }),
            serde_json::json!({ "url": "https://api.example.test", "logs": "   " }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "command": "  " } }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "stream": "" } }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "command": "./fetch-logs", "shell": " " } }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "command": "./fetch-logs", "dir": "/etc" } }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "command": "./fetch-logs", "dir": "../escape" } }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "command": "./fetch-logs", "timeout": "0s" } }),
            serde_json::json!({ "url": "https://api.example.test", "logs": { "command": "./fetch-logs", "timeout": "nope" } }),
        ];
        for (idx, env_json) in bad_cases.into_iter().enumerate() {
            let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "remotelogs",
                "services": { "api": { "environments": { "bad": env_json } } }
            }))
            .unwrap();
            let err = cfg
                .validate()
                .expect_err(&format!("case {idx} should fail validation"));
            assert_eq!(err.code, "CONFIG_INVALID", "case {idx}: {err:?}");
            assert_eq!(err.exit_code, ExitCode::InvalidArgs.as_i32());
        }

        // JSON schema exposes `ServiceLogsConfig`, `ServiceLogsObject`, and conditional template metadata.
        let schema = build_runtree_json_schema();
        assert_eq!(
            schema["$defs"]["EnvironmentConfig"]["properties"]["logs"]["x-runtree"]["templates"],
            "nested"
        );
        let obj = &schema["$defs"]["ServiceLogsObject"];
        assert_eq!(obj["additionalProperties"], false);
        assert_eq!(
            obj["properties"]["command"]["x-runtree"]["templates"],
            "conditional"
        );
        assert_eq!(
            obj["properties"]["stream"]["x-runtree"]["templates"],
            "conditional"
        );
        assert!(
            obj["properties"]["command"]["x-runtree"]["context"]
                .as_str()
                .unwrap()
                .contains("RUNTREE_LOGS_*")
        );
    }

    #[test]
    fn validates_task_secret_patterns_and_service_logs_hints() {
        let valid_task: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "tasksec",
            "services": { "api": { "environments": { "local": { "command": "echo ok" } } } },
            "tasks": {
                "migrate": {
                    "command": "echo ok",
                    "secrets": ["API_KEY", "DB_*", "_PRIVATE"]
                }
            }
        }))
        .unwrap();
        assert!(valid_task.validate().is_ok());

        for bad_pat in ["bad-key", "1NUMERIC", "nested.key", ""] {
            let bad_task: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "tasksec",
                "services": { "api": { "environments": { "local": { "command": "echo ok" } } } },
                "tasks": {
                    "migrate": {
                        "command": "echo ok",
                        "secrets": [bad_pat]
                    }
                }
            }))
            .unwrap();
            let err = bad_task.validate().expect_err(bad_pat);
            assert_eq!(err.code, "CONFIG_INVALID");
            assert!(err.hint.is_some(), "missing hint for {bad_pat}");
        }

        // Every `validate_service_logs` failure must return a concrete recovery hint.
        for env_json in [
            serde_json::json!({ "command": "./serve", "logs": "./fetch" }),
            serde_json::json!({ "url": "https://a.test", "logs": {} }),
            serde_json::json!({ "url": "https://a.test", "logs": { "command": " " } }),
            serde_json::json!({ "url": "https://a.test", "logs": { "stream": "" } }),
            serde_json::json!({ "url": "https://a.test", "logs": { "command": "./f", "shell": " " } }),
            serde_json::json!({ "url": "https://a.test", "logs": { "command": "./f", "dir": "../bad" } }),
            serde_json::json!({ "url": "https://a.test", "logs": { "command": "./f", "timeout": "0s" } }),
        ] {
            let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "loghints",
                "services": { "api": { "environments": { "bad": env_json } } }
            }))
            .unwrap();
            let err = cfg.validate().unwrap_err();
            assert!(
                err.hint.as_deref().is_some_and(|h| !h.is_empty()),
                "{err:?}"
            );
        }
    }

    #[test]
    fn parses_byte_sizes_and_validates_new_config_fields() {
        assert_eq!(parse_byte_size("512Mi").unwrap(), 512 * 1024 * 1024);
        assert_eq!(parse_byte_size("2Gi").unwrap(), 2 * 1024 * 1024 * 1024);
        assert_eq!(parse_byte_size("100MB").unwrap(), 100_000_000);
        assert_eq!(parse_byte_size("256k").unwrap(), 256_000);
        assert_eq!(parse_byte_size("64Ki").unwrap(), 64 * 1024);
        assert_eq!(parse_byte_size("1024B").unwrap(), 1024);
        assert!(parse_byte_size("0").is_err());
        assert!(parse_byte_size("0Mi").is_err());
        assert!(parse_byte_size("-5Mi").is_err());
        assert!(parse_byte_size("512Xi").is_err());
        assert!(parse_byte_size("").is_err());
        assert!(parse_byte_size("99999999999999Ti").is_err());

        assert!(valid_public_url_template("https://preview.example.test"));
        assert!(valid_public_url_template("https://{port}-sbx.example.test"));
        assert!(valid_public_url_template(
            "http://preview.example.test:{port}"
        ));
        assert!(valid_public_url_template("https://{host}.example.test"));
        assert!(valid_public_url_template(
            "https://{host}.example.test:{port}"
        ));
        assert!(!valid_public_url_template("https://{unknown}.example.test"));
        assert!(!valid_public_url_template("https://user:pass@example.test"));
        assert!(!valid_public_url_template("ftp://example.test"));
        assert!(!valid_public_url_template("https://example.test/foo bar"));
        assert!(!valid_public_url_template("https://example.test\n"));
        assert!(!valid_public_url_template("https://example.test/{host}"));
        assert!(!valid_public_url_template("https://{port}"));
        assert!(!valid_public_url_template("https://127.{port}"));

        assert!(is_valid_public_domain("preview.acme.dev"));
        assert!(is_valid_public_domain("example.test"));
        assert!(!is_valid_public_domain(" preview.acme.dev"));
        assert!(!is_valid_public_domain("preview.acme.dev "));
        assert!(!is_valid_public_domain("localhost"));
        assert!(!is_valid_public_domain("127.1"));
        assert!(!is_valid_public_domain("*.preview.acme.dev"));
        assert!(!is_valid_public_domain("https://preview.acme.dev"));
        assert!(!is_valid_public_domain("preview.acme.dev:443"));
        assert!(!is_valid_public_domain("preview.acme.dev/path"));
        assert!(!is_valid_public_domain("127.0.0.1"));
        assert!(!is_valid_public_domain(""));

        let valid_machine: MachineConfig = serde_json::from_value(serde_json::json!({
            "policy": { "confirmMode": "tty-only" },
            "limits": { "maxActiveRuns": 4, "idleTimeout": "2h" },
            "runtime": { "allowExternalReuse": false },
            "open": { "trustedSchemes": ["my-editor"], "schemes": { "https": "none" }, "apps": { "Viewer": "AltViewer" } },
            "proxy": { "enabled": false, "url": "http://127.0.0.1:9090", "caCert": "/etc/ca.pem", "noProxy": ".corp" },
            "routing": { "tld": "localhost", "port": 1356, "bind": "127.0.0.1" },
            "worktree": { "baseDir": "~/worktrees/{repo}" }
        }))
        .unwrap();
        valid_machine.validate().unwrap();

        // Explicit nulls for policy/limits/runtime deserialize to defaults cleanly.
        let null_sections: MachineConfig = serde_json::from_value(serde_json::json!({
            "policy": null,
            "limits": null,
            "runtime": null
        }))
        .unwrap();
        null_sections.validate().unwrap();
        assert_eq!(null_sections.policy.confirm_mode, None);
        assert_eq!(null_sections.limits.max_active_runs, None);
        assert_eq!(null_sections.runtime.allow_external_reuse, None);

        for bad_machine in [
            serde_json::json!({ "limits": { "maxActiveRuns": 0 } }),
            serde_json::json!({ "limits": { "idleTimeout": "0s" } }),
            serde_json::json!({ "limits": { "idleTimeout": "never" } }),
            serde_json::json!({ "routing": { "port": 0 } }),
            serde_json::json!({ "routing": { "bind": "not-an-ip" } }),
            serde_json::json!({ "routing": { "cert": "/tmp/a.pem" } }),
            serde_json::json!({ "open": { "trustedSchemes": ["javascript"] } }),
            serde_json::json!({ "open": { "schemes": { "https:": "none" } } }),
            serde_json::json!({ "open": { "schemes": { "https": "  " } } }),
            serde_json::json!({ "open": { "apps": { "": "Viewer" } } }),
            serde_json::json!({ "open": { "apps": { "Viewer": "\n" } } }),
            serde_json::json!({ "proxy": { "url": "ftp://127.0.0.1:9090" } }),
            serde_json::json!({ "proxy": { "url": "http://127.0.0.1:9090 bad" } }),
            serde_json::json!({ "proxy": { "caCert": "   " } }),
            serde_json::json!({ "proxy": { "noProxy": "localhost\n127.0.0.1" } }),
            serde_json::json!({ "worktree": { "baseDir": "   " } }),
            serde_json::json!({ "worktree": { "baseDir": "~alice/worktrees" } }),
            serde_json::json!({ "worktree": { "baseDir": "~/worktrees/{unknown}" } }),
        ] {
            let cfg: MachineConfig = serde_json::from_value(bad_machine.clone()).unwrap();
            assert!(
                cfg.validate().is_err(),
                "expected machine validation error for {bad_machine}"
            );
        }

        let machine_schema = build_machine_json_schema();
        assert_eq!(
            machine_schema["$defs"]["MachineLimitsConfig"]["properties"]["maxActiveRuns"]["minimum"],
            1
        );
        assert!(machine_schema["properties"]["policy"].is_object());
        assert!(machine_schema["properties"]["limits"].is_object());
        assert!(machine_schema["properties"]["runtime"].is_object());
        assert!(machine_schema["properties"]["worktree"].is_object());
        assert!(machine_schema["properties"]["open"].is_object());
        assert!(machine_schema["properties"]["proxy"].is_object());
        assert!(machine_schema["properties"]["routing"].is_object());

        let repo_schema = build_runtree_json_schema();
        assert!(repo_schema["properties"].get("open").is_none());
        assert!(repo_schema["properties"].get("proxy").is_none());
        assert!(
            repo_schema["$defs"]["WorktreeHooksConfig"]["properties"]
                .get("baseDir")
                .is_none()
        );
        assert!(
            repo_schema["$defs"]["RoutingGlobalConfig"]["properties"]["publicDomain"].is_object()
        );

        let personal_schema = build_personal_json_schema();
        assert!(personal_schema["properties"]["open"].is_object());
        assert!(personal_schema["properties"]["proxy"].is_object());
        assert!(personal_schema["properties"].get("runtime").is_none());

        let valid: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "portability",
            "routing": { "publicUrl": "https://{port}-sbx.example.test" },
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "./serve",
                            "stdio": "pipe",
                            "limits": { "maxMemory": "512Mi", "action": "restart" },
                            "beforeStop": ["flush"],
                            "afterStop": ["cleanup"]
                        }
                    }
                }
            },
            "tasks": {
                "flush": { "command": "echo flush" },
                "cleanup": { "command": "echo cleanup" },
                "rebuild": {
                    "command": "echo rebuild",
                    "watch": {
                        "paths": ["src"],
                        "ignore": ["*.log", "generated/**"],
                        "useGitignore": false,
                        "notifyOnly": true
                    }
                }
            }
        }))
        .unwrap();
        valid.validate().unwrap();

        // Reject invalid limits, unknown stop hooks, non-managed process fields, and bad watch.ignore.
        for bad in [
            serde_json::json!({
                "version": 1, "project": "p",
                "routing": { "publicUrl": "https://{unknown}.example.test" },
                "services": { "a": { "environments": { "local": { "command": "./a" } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "routing": { "publicUrl": "https://preview.example.test?token=1" },
                "services": { "a": { "environments": { "local": { "command": "./a" } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "routing": { "publicUrl": "https://preview.example.test#frag" },
                "services": { "a": { "environments": { "local": { "command": "./a" } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "routing": { "publicUrl": "https://preview.example.test:1{port}" },
                "services": { "a": { "environments": { "local": { "command": "./a" } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "services": { "a": { "environments": { "local": { "command": "./a", "limits": { "maxMemory": "0Mi" } } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "services": { "a": { "environments": { "local": { "command": "./a", "beforeStop": ["missing"] } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "services": { "a": { "environments": { "remote": { "url": "https://a.test", "stdio": "pipe" } } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "services": { "a": { "environments": { "local": { "command": "./a" } } } },
                "tasks": { "t": { "command": "echo ok", "watch": { "paths": ["."], "ignore": ["../escape"] } } }
            }),
            serde_json::json!({
                "version": 1, "project": "p",
                "services": { "a": { "environments": { "local": { "command": "./a" } } } },
                "tasks": { "t": { "command": "echo ok", "watch": { "paths": ["."], "ignore": ["/abs"] } } }
            }),
        ] {
            let cfg: RuntreeConfig = serde_json::from_value(bad).unwrap();
            assert!(cfg.validate().is_err(), "expected validation failure");
        }
        // Missing required `maxMemory` fails at deserialization (matching JSON Schema).
        let empty_limits = serde_json::json!({
            "version": 1, "project": "p",
            "services": { "a": { "environments": { "local": { "command": "./a", "limits": {} } } } }
        });
        assert!(serde_json::from_value::<RuntreeConfig>(empty_limits).is_err());
    }

    #[test]
    fn default_stop_timeout_is_15s() {
        let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "p",
            "services": {
                "api": {
                    "environments": {
                        "local": { "command": "./serve" }
                    }
                }
            }
        }))
        .unwrap();
        cfg.validate().unwrap();
        assert_eq!(
            cfg.services["api"].environments["local"].stop_timeout,
            "15s"
        );
    }

    #[test]
    fn verify_accepts_options_method() {
        let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "p",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "./serve",
                            "route": true,
                            "verify": {
                                "cors": {
                                    "http": "{{ origin }}/api",
                                    "method": "OPTIONS",
                                    "status": 204
                                }
                            }
                        }
                    }
                }
            }
        }))
        .unwrap();
        cfg.validate().unwrap();

        let bad: RuntreeConfig = serde_json::from_value(serde_json::json!({
            "version": 1,
            "project": "p",
            "services": {
                "api": {
                    "environments": {
                        "local": {
                            "command": "./serve",
                            "verify": {
                                "bad": {
                                    "http": "http://127.0.0.1:8080/api",
                                    "method": "TRACE"
                                }
                            }
                        }
                    }
                }
            }
        }))
        .unwrap();
        let err = bad.validate().unwrap_err();
        assert!(
            err.message.contains("OPTIONS"),
            "expected OPTIONS in unsupported method error: {}",
            err.message
        );
    }

    #[test]
    fn rejects_dot_git_clone_bypasses_and_dir_traversal_and_duration_overflow() {
        for bad_clone in [".git", "./.git", ".GIT", "sub/.git/hooks", ".", "./", ""] {
            let cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "p",
                "worktree": { "clone": [bad_clone] },
                "services": { "api": { "environments": { "local": { "command": "./serve" } } } }
            }))
            .unwrap();
            let err = cfg
                .validate()
                .expect_err(&format!("clone entry `{bad_clone}` must be rejected"));
            assert_eq!(err.code, "CONFIG_INVALID");
        }

        for bad_dir in ["../escape", "sub/../../escape", "/etc"] {
            let task_cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "p",
                "services": { "api": { "environments": { "local": { "command": "./serve" } } } },
                "tasks": { "t": { "command": "./run", "dir": bad_dir } }
            }))
            .unwrap();
            assert_eq!(task_cfg.validate().unwrap_err().code, "CONFIG_INVALID");

            let svc_cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "p",
                "services": {
                    "api": {
                        "environments": {
                            "local": { "command": "./serve", "dir": bad_dir }
                        }
                    }
                }
            }))
            .unwrap();
            assert_eq!(svc_cfg.validate().unwrap_err().code, "CONFIG_INVALID");

            let logs_cfg: RuntreeConfig = serde_json::from_value(serde_json::json!({
                "version": 1,
                "project": "p",
                "services": {
                    "api": {
                        "environments": {
                            "remote": {
                                "url": "https://api.example.test",
                                "logs": { "command": "./logs", "dir": bad_dir }
                            }
                        }
                    }
                }
            }))
            .unwrap();
            assert_eq!(logs_cfg.validate().unwrap_err().code, "CONFIG_INVALID");
        }

        assert!(parse_duration_ms("18446744073709551s").is_err());
        assert!(parse_duration_ms("525601m").is_err());
        assert_eq!(
            parse_duration_ms("525600m").unwrap(),
            365 * 24 * 60 * 60 * 1000
        );
    }

    #[test]
    fn deep_export_taint_drops_iteratively_without_stack_overflow() {
        let mut node = ExportTaint::Tainted;
        for _ in 0..20_000 {
            node = ExportTaint::Array(vec![node]);
        }
        drop(node);
    }

    #[test]
    fn scan_first_template_matches_scan_templates_across_quoted_and_multiple_tokens() {
        let input = r#"a={{ services.web?.origin ?? '{"k":"}}"}' }}&b={{ services.api.url }}"#;
        let all = template::scan_templates(input);
        assert_eq!(all.len(), 2);

        let first = template::scan_first_template(input).expect("first span");
        assert_eq!(first, all[0]);

        let second_rel = template::scan_first_template(&input[first.end..]).expect("second span");
        assert_eq!(first.end + second_rel.start, all[1].start);
        assert_eq!(first.end + second_rel.end, all[1].end);
        assert_eq!(second_rel.inner, all[1].inner);
        assert!(template::scan_first_template(&input[all[1].end..]).is_none());
    }
}
