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
    fn redacts_secrets_in_env_and_text() {
        let mut env = BTreeMap::new();
        env.insert("APP_SECRET".to_string(), "super-secret".to_string());
        env.insert("AWS_S3_ACCESS_KEY_ID".to_string(), "".to_string());
        env.insert("JWT_TOKEN_EXPIRES_IN".to_string(), "30d".to_string());
        env.insert(
            "AUTH_CALLBACK_URL".to_string(),
            "http://app.localhost:1356/cb".to_string(),
        );
        env.insert(
            "AUTH_URL".to_string(),
            "https://user:s3cr3t@auth.example.com".to_string(),
        );
        env.insert(
            "DATABASE_URL".to_string(),
            "postgres://admin:p4ssw0rd@127.0.0.1:5432/app".to_string(),
        );
        env.insert("PORT".to_string(), "3000".to_string());

        let redacted = redact_env_map(&env, false);
        assert_eq!(redacted.get("APP_SECRET").unwrap(), REDACTED);
        assert_eq!(redacted.get("AWS_S3_ACCESS_KEY_ID").unwrap(), "");
        assert_eq!(redacted.get("JWT_TOKEN_EXPIRES_IN").unwrap(), "30d");
        assert_eq!(
            redacted.get("AUTH_CALLBACK_URL").unwrap(),
            "http://app.localhost:1356/cb"
        );
        assert_eq!(
            redacted.get("AUTH_URL").unwrap(),
            "https://user:***REDACTED***@auth.example.com"
        );
        assert_eq!(
            redacted.get("DATABASE_URL").unwrap(),
            "postgres://admin:***REDACTED***@127.0.0.1:5432/app"
        );
        assert_eq!(redacted.get("PORT").unwrap(), "3000");

        let revealed = redact_env_map(&env, true);
        assert_eq!(revealed.get("APP_SECRET").unwrap(), "super-secret");

        let scrubbed = scrub_text("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload");
        assert!(!scrubbed.contains("eyJhbGci"));
        assert!(scrubbed.contains(REDACTED));

        assert!(is_secret_key("SLACK_WEBHOOK_URL"));
        assert!(is_secret_key("DISCORD_WEBHOOK_URL"));
        // Split synthetic prefixes via `concat!` so static secret scanners do not false-positive on test fixtures.
        let fake_input = concat!(
            "pat=",
            "github",
            "_pat",
            "_11FAKE00000000000000000000 ",
            "stripe=",
            "sk_",
            "live",
            "_00000000000000000000 ",
            "gcp=",
            "AI",
            "za",
            "00000000000000000000000000000000000 ",
            "hook=https://",
            "hooks.",
            "slack.com/services/",
            "T000/B000/FAKE0000",
        );
        let token_line = scrub_text(fake_input);
        assert!(!token_line.contains("11FAKE"));
        assert!(!token_line.contains("0000000000000000"));
        assert!(!token_line.contains("FAKE0000"));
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
        let mut exports = BTreeMap::new();
        exports.insert(
            "config".into(),
            serde_json::json!({
                "public": "visible-val",
                "apiToken": "nested-secret-xyz",
                "apiTokenExpiresIn": "3600s",
                "authUrl": "https://auth.example.test",
                "nested": [{ "password": "array-secret-456" }]
            }),
        );
        exports.insert(
            "authSecret".into(),
            serde_json::json!({ "value": "outer-key-secret-789" }),
        );
        sensitive.record_exports(&exports);

        let mut env = BTreeMap::new();
        env.insert("PUBLIC_LABEL".into(), "visible-val".into());
        env.insert("EXPIRY".into(), "3600s".into());
        env.insert(
            "PUBLIC_LOGIN_LINK".into(),
            "https://auth.example.test".into(),
        );
        env.insert("RENAMED_NESTED".into(), "nested-secret-xyz".into());
        env.insert("RENAMED_ARRAY".into(), "array-secret-456".into());
        env.insert("RENAMED_OUTER".into(), "outer-key-secret-789".into());
        let redacted = sensitive.env(&env, false);
        assert_eq!(redacted["PUBLIC_LABEL"], "visible-val");
        assert_eq!(redacted["EXPIRY"], "3600s");
        assert_eq!(redacted["PUBLIC_LOGIN_LINK"], "https://auth.example.test");
        assert_eq!(redacted["RENAMED_NESTED"], REDACTED);
        assert_eq!(redacted["RENAMED_ARRAY"], REDACTED);
        assert_eq!(redacted["RENAMED_OUTER"], REDACTED);
    }

    #[test]
    fn redacts_acronyms_dotted_keys_url_passwords_and_ignores_whitespace_secrets() {
        for key in [
            "APISecret",
            "APIKey",
            "DBPassword",
            "JWTSecret",
            "TLSPrivateKey",
            "db.password",
            "auth.token",
        ] {
            assert!(is_secret_key(key), "expected `{key}` to be secret");
        }
        assert!(!is_secret_key("auth.url"));
        assert!(!is_secret_key("JWTTokenTTL"));

        let mut sensitive = SensitiveValues::default();
        // Whitespace-only secrets must never poison redaction of spaces/+ across text.
        sensitive.record("APP_SECRET", "   ");
        assert_eq!(sensitive.hide("hello world + more"), "hello world + more");

        let mut exports = BTreeMap::new();
        exports.insert("db.password".into(), serde_json::json!("dotted-canary-11"));
        exports.insert(
            "dsn".into(),
            serde_json::json!("postgres://admin:dsn-pass-22@db.local:5432/app"),
        );
        sensitive.record_exports(&exports);

        let mut env = BTreeMap::new();
        env.insert(
            "CFG".into(),
            r#"{"auth":{"tokens":["nested-arr-33"]}}"#.into(),
        );
        env.insert(
            "DATABASE_URL".into(),
            "postgresql://pg:pg@127.0.0.1:5432/isoapp".into(),
        );
        env.insert(
            "SHARED_DB_URL".into(),
            "postgresql://postgres:postgres@127.0.0.1:5432/postgres".into(),
        );
        sensitive.record_env(&env);

        assert_eq!(sensitive.hide("dotted-canary-11"), REDACTED);
        assert_eq!(sensitive.hide("dsn-pass-22"), REDACTED);
        assert_eq!(sensitive.hide("nested-arr-33"), REDACTED);
        let redacted_env = sensitive.env(&env, false);
        assert_eq!(
            redacted_env["DATABASE_URL"],
            format!("postgresql://pg:{REDACTED}@127.0.0.1:5432/isoapp")
        );
        assert_eq!(
            redacted_env["SHARED_DB_URL"],
            format!("postgresql://postgres:{REDACTED}@127.0.0.1:5432/postgres")
        );

        // `error()` and `hide_json()` scrub inline credentials & bearer tokens too.
        let err = sensitive.error(
            RuntreeError::new(
                "PROBE_FAILED",
                "GET https://u:inline-pw@h.test failed: Bearer sk-1234567890abcdef123456",
                ExitCode::GeneralError,
            )
            .with_detail("url", serde_json::json!("https://u:inline-pw@h.test")),
        );
        assert!(!err.message.contains("inline-pw"));
        assert!(!err.message.contains("sk-1234567890abcdef123456"));
        assert!(
            !serde_json::to_string(&err.details)
                .unwrap()
                .contains("inline-pw")
        );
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
    fn url_creds_redaction_stays_within_authority_and_preserves_at_paths() {
        // Paths, queries, and fragments containing `@` after a host:port must not be corrupted.
        for safe_url in [
            "http://localhost:3036/packs-dev/@vite/client",
            "https://cdn.example.com:8443/npm/@scope/pkg@1.2.3/index.js",
            "http://localhost:3000?email=user@example.com",
            "http://localhost:3000#user@example.com",
            "ws://127.0.0.1:5173/@fs/Users/dev/project/src/main.ts",
        ] {
            assert_eq!(
                scrub_text(safe_url),
                safe_url,
                "must not corrupt URL without authority credentials: {safe_url}"
            );
        }

        // Genuine authority credentials are still redacted, even when path also contains `@`.
        assert_eq!(
            scrub_text("https://user:s3cr3t@host.example.test:8443/packs/@vite/client"),
            format!("https://user:{REDACTED}@host.example.test:8443/packs/@vite/client")
        );
        assert_eq!(
            scrub_text("postgres://admin:p4ss:w0rd@127.0.0.1:5432/app"),
            format!("postgres://admin:{REDACTED}@127.0.0.1:5432/app")
        );
    }

    #[test]
    fn expanded_secret_keys_redact_app_key_and_preserve_metadata_suffixes() {
        for secret_key in [
            "APP_KEY",
            "LARAVEL_APP_KEY",
            "appKey",
            "MASTER_KEY",
            "RAILS_MASTER_KEY",
            "masterKey",
            "SECRET_KEY",
            "DJANGO_SECRET_KEY",
            "secretKey",
            "AUTH_KEY",
            "authKey",
            "HMAC_KEY",
            "hmacKey",
            "JWT_KEY",
            "jwtKey",
            "CREDS_KEY",
            "CREDS_IV",
            "APP_CREDS_KEY",
            "APP_CREDS_IV",
            "credsKey",
            "credsIv",
        ] {
            assert!(
                is_secret_key(secret_key),
                "expected `{secret_key}` to be classified as secret"
            );
        }

        // Metadata suffixes and unrelated keys remain non-secret.
        for non_secret in [
            "APP_KEY_PATH",
            "APP_KEY_FILE",
            "APP_KEY_TYPE",
            "MASTER_KEY_FILE",
            "HMAC_KEY_ALGORITHM",
            "JWT_KEY_EXPIRES_IN",
            "CREDS_KEY_PATH",
            "appKeyPath",
            "APP_NAME",
            "PRIMARY_KEY",
            "CACHE_KEY",
        ] {
            assert!(
                !is_secret_key(non_secret),
                "expected `{non_secret}` to remain non-secret"
            );
        }

        let app_key_val = "base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg=";
        let mut env = BTreeMap::new();
        env.insert("APP_KEY".into(), app_key_val.into());
        env.insert("APP_KEY_PATH".into(), "/etc/app/key.txt".into());
        env.insert("RENAMED_KEY".into(), app_key_val.into());

        let mut sensitive = SensitiveValues::default();
        sensitive.record_env(&env);
        let redacted = sensitive.env(&env, false);
        assert_eq!(redacted["APP_KEY"], REDACTED);
        assert_eq!(redacted["APP_KEY_PATH"], "/etc/app/key.txt");
        assert_eq!(redacted["RENAMED_KEY"], REDACTED);
        assert_eq!(
            scrub_text(&format!("APP_KEY={app_key_val} APP_KEY_PATH=/etc/app/key.txt")),
            format!("APP_KEY={REDACTED} APP_KEY_PATH=/etc/app/key.txt")
        );
        assert_eq!(
            scrub_text(&format!("./run --app-key {app_key_val}")),
            format!("./run --app-key {REDACTED}")
        );
    }

    #[test]
    fn short_or_common_dev_passwords_do_not_corrupt_free_text_while_real_secrets_redact() {
        let mut env = BTreeMap::new();
        env.insert("POSTGRES_PASSWORD".into(), "postgres".into());
        env.insert("DB_PASSWORD".into(), "polar".into());
        env.insert("REDIS_PASSWORD".into(), "dev".into());
        env.insert("ADMIN_PASSWORD".into(), "password".into());
        env.insert("UPPER_PASSWORD".into(), "POSTGRES".into());
        env.insert("PIN_SECRET".into(), "12345678".into());
        env.insert("POSTGRES_USER".into(), "postgres".into());
        env.insert("PGDATA".into(), "/var/run/postgresql/data".into());
        env.insert(
            "DATABASE_URL".into(),
            "postgresql://postgres:postgres@127.0.0.1:5432/postgres".into(),
        );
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

        let mut sensitive = SensitiveValues::default();
        sensitive.record_env(&env);

        // Secret keys in env maps always receive whole-value redaction regardless of value.
        let redacted_env = sensitive.env(&env, false);
        assert_eq!(redacted_env["POSTGRES_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["DB_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["REDIS_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["ADMIN_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["UPPER_PASSWORD"], REDACTED);
        assert_eq!(redacted_env["PIN_SECRET"], REDACTED);
        assert_eq!(redacted_env["APP_KEY"], REDACTED);
        assert_eq!(redacted_env["API_SECRET"], REDACTED);

        // Real secrets still redact through renamed variables, JSON, free text, and errors.
        assert_eq!(redacted_env["RENAMED_APP_KEY"], REDACTED);
        assert_eq!(redacted_env["RENAMED_SHORT_REAL"], REDACTED);
        assert_eq!(
            sensitive.hide("key=base64:dGhpc2lzYWZha2VsYXJhdmVsYXBwa2V5MTIzNDU2Nzg= tok=s3cr3t99"),
            format!("key={REDACTED} tok={REDACTED}")
        );

        // Common dev values must NOT corrupt selections, paths, non-secret env vars, or URLs.
        assert_eq!(redacted_env["POSTGRES_USER"], "postgres");
        assert_eq!(redacted_env["PGDATA"], "/var/run/postgresql/data");
        assert_eq!(
            redacted_env["DATABASE_URL"],
            format!("postgresql://postgres:{REDACTED}@127.0.0.1:5432/postgres")
        );
        assert_eq!(sensitive.hide("postgres=local polar=local"), "postgres=local polar=local");
        assert_eq!(
            sensitive.hide("/var/run/postgresql/socket in dev mode"),
            "/var/run/postgresql/socket in dev mode"
        );
        let mut json = serde_json::json!({
            "service": "postgres",
            "socket": "/var/run/postgresql/.s.PGSQL.5432",
            "leaked": "s3cr3t99"
        });
        sensitive.hide_json(&mut json);
        assert_eq!(json["service"], "postgres");
        assert_eq!(json["socket"], "/var/run/postgresql/.s.PGSQL.5432");
        assert_eq!(json["leaked"], REDACTED);

        // Inline KEY=VALUE and CLI option patterns still scrub short dev passwords.
        assert_eq!(
            sensitive.scrub("POSTGRES_PASSWORD=postgres --password polar"),
            format!("POSTGRES_PASSWORD={REDACTED} --password {REDACTED}")
        );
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
}
