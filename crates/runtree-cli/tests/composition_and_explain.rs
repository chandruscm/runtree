mod common;

use common::*;
use serde_json::Value;
use std::fs;
use std::process::Command;
use tempfile::TempDir;

#[test]
fn contexts_resolve_before_inputs_and_preserve_structured_values() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(root.join(".card"), "READ_FROM_FILE=yes\n").unwrap();
    let file = root.join("runtree.yaml");
    let config = r#"
version: 1
project: sample
contexts:
  size:
    card:
      values:
        dims: {w: 100, h: 150, tags: [one, two]}
        key: h
        url: https://card.test
    wide: {}
tasks:
  prepare:
    command: 'echo {{ contexts.size.name }} > prepared'
services:
  device:
    environments:
      desk: {bind: {size: card}, url: "{{ contexts.size.values.url }}"}
      wall: {bind: {size: wide}, exports: {type: wall}}
      free: {bind: {size: null}, exports: {type: any}}
  template:
    environments:
      one: {bind: {size: card}, exports: {type: fixed}}
      two: {bind: {size: wide}, exports: {type: full}, confirm: true}
      guarded: {bind: {size: card}, exports: {type: fixed}, confirm: true}
  view:
    environments:
      local:
        command: sleep 50
        prepare: [prepare]
        envCommand: 'echo called >> count; echo OTHER=1'
        envFiles: [{path: ".{{ contexts.size.name }}", required: true}]
        env:
          SIZE: "{{ contexts.size.name }}"
          TAG: "{{ contexts.size.values.dims.tags.1 }}"
        exports:
          base: "{{ contexts.size.values.dims }}"
        exportsPatch:
          base: {"{{ contexts.size.values.key }}": 200}
        envJson:
          SETTINGS: "{{ services.view.exports.base }}"
        envJsonPatch:
          SETTINGS: {tags: null}
        verify:
          size: {command: 'test "$SIZE" = "{{ contexts.size.name }}"'}
"#;
    fs::write(&file, config.replace("bind: {size: null}, ", "")).unwrap();
    let omitted = run(&["explain", "device=desk"], 2);
    assert_eq!(omitted["error"]["code"], "CONFIG_INVALID");
    assert_eq!(
        omitted["error"]["details"]["field"],
        "services.device.environments.free"
    );
    assert!(omitted["error"]["details"]["line"].is_number());
    assert!(
        omitted["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("size: null")
    );
    fs::write(&file, config).unwrap();
    let independent = run(&["explain", "device=free", "template=one"], 0);
    assert_eq!(
        independent["contexts"]["size"]["boundBy"],
        serde_json::json!(["template=one"])
    );
    for args in [
        &["explain", "view=local"][..],
        &["start", "view=local", "--dry-run"],
        &["doctor", "--services", "--select", "view=local"],
    ] {
        let err = run(args, 2);
        assert_eq!(err["error"]["code"], "INCOMPLETE_SELECTION");
        assert_eq!(
            err["error"]["details"]["missingContexts"]["size"]["providers"],
            serde_json::json!(["device=desk", "template=guarded", "template=one"])
        );
        assert_eq!(
            err["error"]["details"]["missingContexts"]["size"]["protected"],
            serde_json::json!(["template=guarded"])
        );
        assert!(
            err["error"]["message"]
                .as_str()
                .unwrap()
                .contains("template=guarded (Requires confirmation)")
        );
        assert!(
            err["error"]["details"]["fields"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("tasks.prepare.command"))
        );
    }
    let conflict = run(&["start", "device=desk", "template=two", "view=local"], 2);
    assert_eq!(
        conflict["error"]["details"]["conflicts"][0]["binding"]["context"],
        "size"
    );
    assert_eq!(
        conflict["error"]["details"]["suggestions"],
        serde_json::json!(["template=guarded", "template=one"])
    );
    let unavailable = run(&["explain", "view=local", "device=wall"], 2);
    assert_eq!(unavailable["error"]["code"], "CONTEXT_PROPERTY_UNAVAILABLE");
    let plan = run(&["explain", "device=desk", "view=local", "template=one"], 0);
    assert_eq!(
        plan["contexts"]["size"],
        serde_json::json!({"name":"card","boundBy":["device=desk","template=one"]})
    );
    assert!(!plan.to_string().contains("https://card.test"));
    assert!(!root.join("count").exists() && !root.join("prepared").exists());
    let dry = run(
        &[
            "start",
            "template=one",
            "device=desk",
            "view=local",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(dry["contexts"], plan["contexts"]);
    assert_eq!(dry["id"], plan["id"]);
    let env = &dry["services"]["view"]["env"];
    assert_eq!(env["TAG"], "two");
    assert_eq!(env["READ_FROM_FILE"], "yes");
    assert_eq!(env["SETTINGS"], r#"{"h":200,"w":100}"#);
    let live = run(
        &[
            "start",
            "device=desk",
            "view=local",
            "template=one",
            "--compact",
        ],
        0,
    );
    assert_eq!(live["id"], plan["id"]);
    assert_eq!(fs::read_to_string(root.join("prepared")).unwrap(), "card\n");
    let id = live["id"].as_str().unwrap();
    let trace = run(&["env", "view", "--id", id, "--explain", "SETTINGS"], 0);
    let sources = trace["sources"].to_string();
    assert!(
        sources.contains("services.device.environments.desk.bind.size"),
        "{sources}"
    );
    assert!(sources.contains("contexts.size.values.dims"));
    run(&["verify", "--id", id, "--check", "view.size"], 0);
    let file_trace = run(
        &["env", "view", "--id", id, "--explain", "READ_FROM_FILE"],
        0,
    );
    assert!(
        file_trace["sources"]
            .to_string()
            .contains("contexts.size.name")
    );
    run(&["stop", "--id", id], 0);
    fs::write(
        &file,
        config.replace("contexts.size.values.key", "contexts.unknown.values.key"),
    )
    .unwrap();
    let err = run(&["explain", "device=desk"], 2);
    assert_eq!(err["error"]["code"], "CONTEXT_NOT_FOUND");
    assert!(err["error"]["details"]["line"].is_number());
    fs::write(
        &file,
        format!("{config}\npresets: {{broken: {{view: local}}}}\n"),
    )
    .unwrap();
    assert_eq!(
        run(&["explain", "device=desk"], 2)["error"]["code"],
        "INCOMPLETE_PRESET"
    );
}

#[test]
fn environment_explanations_follow_live_bindings_and_redact_overrides() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(
        root.join(".settings"),
        "SETTINGS={}\nPRIVATE_KEY=canary-from-file\n",
    )
    .unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: provenance
routing: {mode: direct}
services:
  data:
    environments:
      one: {exports: {base: {url: 'https://one.test'}, base.url: 'https://override.test'}}
      two: {exports: {base: {url: 'https://two.test'}}}
  api:
    environments:
      net:
        url: "{{ services.data.exports.base.url }}"
        exports: {map: "{{ services.data.exports.base }}"}
        exportsPatch: {map: {host: "{{ hostname }}"}}
  app:
    environments:
      dev:
        command: sleep 50
        route: true
        envFiles: [.settings]
        secrets: [PRIVATE_KEY]
        envCommand: { command: 'echo fetch >> count; echo SETTINGS={}', sensitive: false }
        env: {PORT: '123', ALIAS: '{{ env.PRIVATE_KEY }}', SETTINGS: '{}'}
        envJson: {SETTINGS: "{{ services.api.exports.map }}"}
        envJsonPatch: {SETTINGS: {enabled: true}}
"#,
    )
    .unwrap();
    let result = run(
        &[
            "env",
            "app",
            "--select",
            "app=dev",
            "--select",
            "api=net",
            "--select",
            "data=one",
            "--explain",
            "SETTINGS",
        ],
        0,
    );
    assert_eq!(result["basis"], "currentConfiguration");
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "fetch\n");
    assert!(result["value"].as_str().unwrap().contains("one.test"));
    let sources = result["sources"].to_string();
    for field in [
        ".settings",
        "envCommand.SETTINGS",
        "env.SETTINGS",
        "envJson.SETTINGS",
        "envJsonPatch.SETTINGS",
        "exportsPatch.map/host",
        "services.api.environments.net.url",
        "services.data.environments.one.exports.base/url",
    ] {
        assert!(sources.contains(field), "{field}: {sources}");
    }
    assert!(!result.to_string().contains("canary"));
    let live = run(&["start", "app=dev", "data=one", "api=net", "--compact"], 0);
    let id = live["id"].as_str().unwrap();
    let other = run(&["start", "app=dev", "data=two", "api=net", "--compact"], 0);
    assert_ne!(other["id"], id);
    let err = run(&["env", "app", "--explain", "PORT"], 5);
    assert_eq!(err["error"]["code"], "AMBIGUOUS_RUN");
    let port = run(&["env", "app", "--id", id, "--explain", "PORT"], 0);
    assert_eq!(port["sources"][0]["source"], "live.app.route.PORT");
    assert_eq!(port["value"], live["services"]["app"]["port"].to_string());
    let configured = run(
        &[
            "env",
            "app",
            "--id",
            id,
            "--explain",
            "PORT",
            "--configured",
        ],
        0,
    );
    assert_eq!(configured["value"], "123");
    let alias = run(&["env", "app", "--id", id, "--explain", "ALIAS"], 0);
    assert!(!alias.to_string().contains("canary"));
    assert_eq!(alias["value"], "***REDACTED***");
    let injected = run(
        &["env", "app", "--id", id, "--explain", "RUNTREE_URL_API"],
        0,
    );
    assert!(
        injected["sources"]
            .to_string()
            .contains("services.data.exports.base.url")
    );
    assert_eq!(injected["value"], "https://override.test");
    assert!(!injected["sources"].to_string().contains("exports.base/url"));
    assert_eq!(
        run(&["env", "app", "--id", id, "--explain", "MISSING"], 3)["error"]["code"],
        "ENV_VARIABLE_NOT_FOUND"
    );
    run(&["stop", "--all"], 0);
}

#[test]
fn live_computed_keys_are_isolated_across_selections_and_visible_to_tasks() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let yaml = r#"
version: 1
project: bindings
services:
  region:
    environments:
      east: {exports: {key: east}}
      west: {exports: {key: west}}
  app:
    environments:
      dev:
        command: sleep 50
        ports: [stream]
        beforeStart: [record]
        exports:
          addresses: {stale: true}
        exportsPatch:
          addresses:
            "worker-{{ ports.stream }}": "{{ run.id }}"
            "${RUNTREE_TEST_UNUSED:-stale}": null
        envJson: {MAP: "{{ services.app.exports.addresses }}"}
tasks:
  record:
    envJson:
      ROW: {"{{ services.region.exports.key }}": "{{ services.app.exports.addresses }}"}
    envJsonPatch:
      ROW: {"{{ services.region.exports.key }}": {seen: true}}
    command: 'printf "%s" "$ROW" > "{{ run.id }}.json"'
"#;
    fs::write(&file, yaml).unwrap();
    let err = run(&["explain", "app=dev"], 2);
    assert!(err["error"].to_string().contains("region"));
    let mut runs = vec![];
    for region in ["east", "west"] {
        let pair = format!("region={region}");
        let preview = run(&["start", "app=dev", &pair, "--dry-run"], 0);
        let live = run(&["start", &pair, "app=dev", "--compact"], 0);
        assert_eq!(live["id"], preview["id"]);
        let id = live["id"].as_str().unwrap();
        let port = live["services"]["app"]["ports"]["stream"].as_u64().unwrap();
        let row: Value =
            serde_json::from_slice(&fs::read(root.join(format!("{id}.json"))).unwrap()).unwrap();
        assert_eq!(
            row,
            serde_json::json!({(region): {(format!("worker-{port}")): id, "seen": true}})
        );
        runs.push(live);
    }
    assert_ne!(runs[0]["id"], runs[1]["id"]);
    assert_ne!(
        runs[0]["services"]["app"]["ports"],
        runs[1]["services"]["app"]["ports"]
    );
    for live in runs {
        let id = live["id"].as_str().unwrap();
        let port = live["services"]["app"]["ports"]["stream"].as_u64().unwrap();
        let trace = run(&["env", "app", "--id", id, "--explain", "MAP"], 0);
        assert_eq!(trace["value"], format!(r#"{{"worker-{port}":"{id}"}}"#));
        run(&["stop", "--id", id], 0);
    }
    let preparation = yaml
        .split_once("\ntasks:")
        .unwrap()
        .0
        .replace("beforeStart", "prepare");
    fs::write(file, format!("{preparation}\ntasks:\n  record:\n    command: true-command\n    envJson:\n      ROW: {{\"{{{{ services.region.exports.key }}}}\": 42}}\n")).unwrap();
    let err = run(&["explain", "app=dev", "region=east"], 2);
    assert_eq!(err["error"]["code"], "INVALID_PREPARATION");
}

#[test]
fn computed_export_names_resolve_before_their_consumers_and_preserve_sibling_independence() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let yaml = r#"
version: 1
project: names
services:
  region:
    environments:
      us: {exports: {id: us, number: 2}}
      eu: {exports: {id: eu, number: 2}}
  settings:
    environments:
      dev:
        envCommand: { command: 'echo fetch >> count; echo VALUE=us; echo PRIVATE_KEY=canary-key', sensitive: false }
        secrets: [PRIVATE_KEY]
        exports:
          code: "{{ services.region.exports.id }}"
          urls:
            eu: https://eu.test
            us: https://us.test
          names:
            - "slot-{{ services.region.exports.number }}": "{{ services.settings.exports.code }}"
          extra:
            "{{ env.VALUE }}": "{{ services.settings.exports.extra.eu }}"
            eu: 42
          hidden:
            "{{ env.PRIVATE_KEY }}": true
          collision:
            "{{ services.settings.exports.code }}": {a: 1}
            us: {b: 2}
          reverse:
            us: {b: 2}
            "{{ services.settings.exports.code }}": {a: 1}
        exportsPatch:
          urls:
            "{{ services.settings.exports.names.0.slot-2 }}": "{{ services.api.origin }}"
  api:
    environments:
      dev: {url: "{{ services.settings.exports.urls.eu }}"}
  app:
    environments:
      dev:
        command: sleep 50
        envJson:
          MAP: "{{ services.settings.exports.urls }}"
          EXTRA: "{{ services.settings.exports.extra.us }}"
          A: "{{ services.settings.exports.collision.us }}"
          B: "{{ services.settings.exports.reverse.us }}"
          PRIVATE_ALIAS: "{{ services.settings.exports.hidden }}"
"#;
    fs::write(&file, yaml).unwrap();
    run(
        &["explain", "app=dev", "region=us", "settings=dev", "api=dev"],
        0,
    );
    assert!(!root.join("count").exists());
    let result = run(
        &[
            "start",
            "app=dev",
            "region=us",
            "settings=dev",
            "api=dev",
            "--dry-run",
        ],
        0,
    );
    assert_eq!(fs::read_to_string(root.join("count")).unwrap(), "fetch\n");
    let env = &result["services"]["app"]["env"];
    assert_eq!(
        env["MAP"],
        r#"{"eu":"https://eu.test","us":"https://eu.test"}"#
    );
    assert_eq!(env["EXTRA"], "42");
    assert_eq!(env["A"], r#"{"b":2}"#);
    assert_eq!(env["B"], r#"{"a":1}"#);
    assert!(!result.to_string().contains("canary-key"));
    for (variable, expected) in [("MAP", "replace"), ("B", "overwrite")] {
        let trace = run(
            &[
                "env",
                "app",
                "--select",
                "region=us",
                "--select",
                "settings=dev",
                "--select",
                "app=dev",
                "--select",
                "api=dev",
                "--explain",
                variable,
            ],
            0,
        );
        assert!(trace["sources"].to_string().contains("~name"));
        assert!(trace["sources"].to_string().contains("region.exports.id"));
        assert!(trace["sources"].to_string().contains(expected));
        assert!(!trace.to_string().contains("canary-key"));
    }
    let err = run(
        &["explain", "app=dev", "region=eu", "settings=dev", "api=dev"],
        2,
    );
    assert_eq!(err["error"]["code"], "CYCLIC_DEPENDENCY");
    let replaced = |key| {
        fs::write(
            &file,
            yaml.replace("{{ services.settings.exports.names.0.slot-2 }}", key),
        )
        .unwrap()
    };
    replaced("worker-{{ env.PRIVATE_KEY }}");
    run(
        &["explain", "app=dev", "region=us", "settings=dev", "api=dev"],
        0,
    );
    replaced("${PRIVATE_KEY:-canary}");
    let err = run(
        &["explain", "app=dev", "region=us", "settings=dev", "api=dev"],
        2,
    );
    assert_eq!(err["error"]["code"], "TEMPLATE_CONTEXT_UNAVAILABLE");
    assert!(!err.to_string().contains("canary"));
    assert_eq!(
        fs::read_to_string(root.join("count")).unwrap(),
        "fetch\nfetch\nfetch\n"
    );
}

#[test]
fn structured_environment_keys_follow_selection_and_patch_order() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(
        root.join(".settings"),
        "PRIVATE_KEY=canary-key\nDOC={\"${MISSING}\":true,\"drop\":1}\n",
    )
    .unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: names
services:
  region:
    environments:
      us: {exports: {id: us}}
  app:
    environments:
      dev:
        command: sleep 50
        envFiles: [.settings]
        secrets: [PRIVATE_KEY]
        env: {NAME: us}
        envJson:
          LIST:
            - us: {first: true}
              "{{ services.region.exports.id }}": {second: 2}
            - "{{ env.NAME }}": 1
              us: false
          HIDDEN: {"alias-{{ env.PRIVATE_KEY }}": true}
        envJsonPatch:
          DOC:
            "${RUNTREE_TEST_MISSING:-drop}": null
            "api-{{ environment }}-{{ env.NAME }}": [1, true]
"#,
    )
    .unwrap();
    let err = run(&["explain", "app=dev"], 2);
    assert!(err.to_string().contains("envJson.LIST"));
    let result = run(&["start", "app=dev", "region=us", "--dry-run"], 0);
    let env = &result["services"]["app"]["env"];
    assert_eq!(env["LIST"], r#"[{"us":{"second":2}},{"us":false}]"#);
    assert_eq!(env["DOC"], r#"{"${MISSING}":true,"api-dev-us":[1,true]}"#);
    assert_eq!(env["HIDDEN"], "***REDACTED***");
    assert!(!result.to_string().contains("canary-key"));
    let trace = run(
        &[
            "env",
            "app",
            "--select",
            "region=us",
            "--select",
            "app=dev",
            "--explain",
            "LIST",
        ],
        0,
    );
    assert!(trace["sources"].to_string().contains("region.exports.id"));
    assert!(trace["sources"].to_string().contains("overwrites"));
    let trace = run(
        &[
            "env",
            "app",
            "--select",
            "region=us",
            "--select",
            "app=dev",
            "--explain",
            "DOC",
        ],
        0,
    );
    for op in ["remove", "add"] {
        assert!(trace["sources"].to_string().contains(op));
    }
}

#[test]
fn walkthrough_and_advanced_example_deliver_selected_values_to_the_client() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let install_example = |section| {
        let doc = runtree_core::docs::render_doc_section(section).unwrap();
        let yaml = doc
            .split_once("```yaml\n")
            .unwrap()
            .1
            .split_once("```")
            .unwrap()
            .0;
        fs::write(root.join("runtree.yaml"), yaml).unwrap();
    };
    install_loopback_server(root);
    for tool in ["serve-api", "serve-client"] {
        fs::write(
            root.join(tool),
            r#"#!/usr/bin/env python3
import http.server, json, os, sys
from loopback import serve
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.end_headers()
        settings = os.getenv("ENDPOINTS") or json.dumps({"api": os.getenv("API_URL")})
        self.wfile.write((settings if self.path == "/settings" else "{}").encode())
serve(int(sys.argv[2]), Handler)
"#,
        )
        .unwrap();
        assert!(
            Command::new("chmod")
                .current_dir(root)
                .args(["+x", tool])
                .status()
                .unwrap()
                .success()
        );
    }
    let run = |args: &[&str]| cli_json(root, &state, args, 0);
    install_example("walkthrough");
    let missing = cli_json(root, &state, &["explain", "client=local"], 2);
    assert_eq!(missing["error"]["code"], "INCOMPLETE_SELECTION");
    let mut ids = Vec::new();
    for api in ["api=hosted", "api=local"] {
        let dry = run(&["start", "client=local", api, "--dry-run"]);
        let live = run(&["start", "client=local", api, "--compact"]);
        assert_eq!(dry["id"], live["id"]);
        assert_eq!(live["verify"]["passed"], 1);
        let id = live["id"].as_str().unwrap();
        let trace = run(&["env", "client", "--id", id, "--explain", "API_URL"]);
        let expected = if api == "api=hosted" {
            "https://api.example.test".to_owned()
        } else {
            format!("http://127.0.0.1:{}", live["services"]["api"]["port"])
        };
        assert_eq!(trace["value"], expected);
        ids.push(id.to_owned());
    }
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        assert_eq!(
            run(&["verify", "--id", &id, "--check", "client.settings"])["passed"],
            1
        );
        run(&["stop", "--id", &id]);
    }
    install_example("templates");
    for (slot, key) in [("slot=first", "primary"), ("slot=second", "secondary")] {
        let dry = run(&["start", "api=local", slot, "client=local", "--dry-run"]);
        let live = run(&["start", "client=local", "api=local", slot, "--compact"]);
        assert_eq!(dry["id"], live["id"]);
        assert_eq!(live["verify"]["passed"], 1);
        let id = live["id"].as_str().unwrap();
        let trace = run(&["env", "client", "--id", id, "--explain", "ENDPOINTS"]);
        let mut expected = serde_json::json!({"primary":"https://one.example.test","secondary":"https://two.example.test"});
        expected[key] = format!("http://127.0.0.1:{}", live["services"]["api"]["port"]).into();
        assert_eq!(
            serde_json::from_str::<Value>(trace["value"].as_str().unwrap()).unwrap(),
            expected
        );
        assert_eq!(
            run(&["verify", "--id", id, "--check", "client.settings"])["passed"],
            1
        );
        run(&["stop", "--id", id]);
    }
}

#[test]
fn derived_endpoints_are_validated_offline_and_used_live() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let config = r#"
version: 1
project: derived
services:
  inputs:
    environments:
      dev:
        exports:
          hosts: {api: "https://data.example.org:8443/path"}
          sibling: "{{ services.api.origin }}"
          alias: "{{ services.inputs.exports.hosts.api }}"
  api:
    environments:
      net:
        url: "{{ services.inputs.exports.alias }}"
  app:
    environments:
      dev:
        command: sleep 30
        env: {SOCKET: "{{ services.api.wsOrigin }}"}
        verify:
          url:
            command: 'test "$SOCKET" = wss://data.example.org:8443 && test "$RUNTREE_URL_API" = https://data.example.org:8443/path'
"#;
    for (value, code) in [
        ("{{ env.SECRET }}", "TEMPLATE_CONTEXT_UNAVAILABLE"),
        ("{{ services.api.origin }}", "CYCLIC_DEPENDENCY"),
        (
            "{{ services.inputs.exports.missing }}",
            "SERVICE_PROPERTY_UNAVAILABLE",
        ),
        ("ftp://data.example.org/path", "INVALID_RESOLVED_URL"),
        (
            "https://user:canary@data.example.org",
            "INVALID_RESOLVED_URL",
        ),
    ] {
        fs::write(
            &file,
            config.replace("https://data.example.org:8443/path", value),
        )
        .unwrap();
        let res = run(&["explain", "api=net", "inputs=dev"], 2);
        assert_eq!(res["error"]["code"], code, "{res}");
        assert!(!res.to_string().contains("canary"));
    }
    fs::write(&file, config).unwrap();
    let missing = run(&["explain", "api=net"], 2);
    assert_eq!(missing["error"]["code"], "INCOMPLETE_SELECTION");
    assert_eq!(
        missing["error"]["details"]["field"],
        "services.api.environments.net.url"
    );
    let plan = run(&["explain", "api=net", "inputs=dev"], 0);
    assert_eq!(plan["services"]["api"]["readsFrom"][0], "inputs");
    assert_eq!(plan["services"]["api"]["waitsFor"], serde_json::json!([]));
    let dry = run(
        &["start", "api=net", "inputs=dev", "app=dev", "--dry-run"],
        0,
    );
    assert_eq!(
        dry["services"]["api"]["url"],
        "https://data.example.org:8443/path"
    );
    let live = run(
        &["start", "inputs=dev", "app=dev", "api=net", "--compact"],
        0,
    );
    assert_eq!(live["id"], dry["id"]);
    assert_eq!(live["verify"]["passed"], 1);
    assert_eq!(
        live["services"]["api"]["url"],
        dry["services"]["api"]["url"]
    );
}

#[test]
fn export_patches_publish_final_native_values_and_order_only_related_leaves() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    let file = root.join("runtree.yaml");
    let config = r#"
version: 1
project: patches
services:
  source:
    environments:
      dev:
        secrets: [secret]
        exports:
          defaults: {a: {keep: true, drop: 2}, items: [1,2], url: "https://old.test"}
          secret: canary-never-print
  adapter:
    environments:
      dev:
        exports:
          settings: "{{ services.source.exports.defaults }}"
          scalar: 42
        exportsPatch:
          scalar: false
          settings:
            a: {drop: null, count: 3}
            items: [5]
            url: https://new.test
            peer: "{{ services.client.exports.host }}"
            renamed: "{{ services.source.exports.secret }}"
  client:
    environments:
      dev:
        url: "{{ services.adapter.exports.settings.url }}"
        exports: {host: "{{ hostname }}"}
        env:
          CHECK: "{{ services.adapter.exports.settings.peer }}"
          PRIVATE_ALIAS: "{{ services.adapter.exports.settings.renamed }}"
        envJson:
          MAP: "{{ services.adapter.exports.settings.a }}"
          ITEMS: "{{ services.adapter.exports.settings.items }}"
          ORIGINAL: "{{ services.source.exports.defaults }}"
          FLAG: "{{ services.adapter.exports.scalar }}"
"#;
    let args = [
        "start",
        "--dry-run",
        "client=dev",
        "adapter=dev",
        "source=dev",
    ];
    fs::write(&file, config).unwrap();
    let result = run(&args, 0);
    assert!(!result.to_string().contains("canary-never-print"));
    let svc = &result["services"]["client"];
    assert_eq!(svc["url"], "https://new.test");
    let env = &svc["env"];
    assert_eq!(env["CHECK"], "new.test");
    assert_eq!(env["FLAG"], "false");
    assert_eq!(env["ITEMS"], "[5]");
    assert_eq!(env["MAP"], r#"{"count":3,"keep":true}"#);
    assert!(env["ORIGINAL"].as_str().unwrap().contains("old.test"));
    for (from, to, code) in [
        (
            "scalar: false",
            "typo: false",
            "EXPORT_PATCH_TARGET_NOT_FOUND",
        ),
        (
            "settings.peer",
            "settings.a.drop",
            "SERVICE_PROPERTY_UNAVAILABLE",
        ),
        ("settings.url", "settings.peer", "CYCLIC_DEPENDENCY"),
    ] {
        fs::write(&file, config.replace(from, to)).unwrap();
        let res = run(&args, 2);
        assert_eq!(res["error"]["code"], code, "{res}");
        assert!(!res.to_string().contains("canary-never-print"));
    }
}

#[test]
fn renamed_exports_remain_private_in_json_commands_and_diagnostics() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        root.join(".env.keys"),
        "PRIVATE_KEY=canary-export-value\nHIDDEN=do-not-export\n",
    )
    .unwrap();
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: privacy
services:
  material:
    environments:
      dev:
        envFiles: [{ path: .env.keys, secret: true }]
        exports: {alias: "{{ env.PRIVATE_KEY }}"}
  app:
    environments:
      local:
        command: 'echo "{{ services.material.exports.alias }}" && sleep 30'
        env: {RENAMED: "{{ services.material.exports.alias }}"}
        envJson: {PUBLIC: {field: "{{ env.RENAMED }}"}}
        links: {test: "https://example.test/{{ env.RENAMED }}"}
tasks:
  show:
    envFrom: app
    command: 'echo "{{ services.material.exports.alias }}"; exit 1'
presets: {dev: {app: local, material: dev}}
defaultPreset: dev
"#,
    )
    .unwrap();
    let private = |args: &[&str], code| {
        let payload = cli_json(root, &state, args, code);
        assert!(
            !payload.to_string().contains("canary-export-value"),
            "{args:?}"
        );
        payload
    };
    for args in [
        &["start", "--dry-run"][..],
        &["start", "--dry-run", "--compact"],
        &["exec", "-s", "app", "--dry-run", "--", "printenv", "PUBLIC"],
        &["exec", "-s", "app", "--", "printenv", "RENAMED"],
        &["run", "show", "--dry-run"],
        &["env", "app"],
        &["start"],
        &["status"],
        &["logs", "app"],
        &["url"],
        &["open", "--list"],
    ] {
        private(args, 0);
    }
    let env = cli_json(root, &state, &["env", "app", "--reveal"], 0);
    assert_eq!(env["variables"]["RENAMED"], "canary-export-value");
    assert!(env["variables"].get("HIDDEN").is_none());
    private(&["run", "show"], 7);
}

#[test]
fn incomplete_selections_report_all_required_providers_before_side_effects() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: explicit
services:
  app:
    environments:
      dev:
        command: touch started
        envCommand: touch fetched
        dependsOn: [cache]
        envFiles: [".env.{{ services.api.environment }}"]
        env: {REGION: "{{ services.settings.exports.region }}"}
        ready: {command: "true", envFrom: probe}
        beforeStart: [setup]
        verify:
          check: {command: "echo {{ services.verify.environment }}"}
  cache: &one {environments: {local: {command: sleep 10}}}
  api: {environments: {dev: {command: sleep 10}, remote: {url: https://example.test}}}
  settings: {environments: {local: {exports: {region: local}}}}
  probe: *one
  verify: *one
  task: *one
  other: {environments: {dev: {command: sleep 10, dependsOn: [cache]}}}
tasks:
  setup: {command: touch setup, envFrom: task}
"#,
    )
    .unwrap();
    for args in [
        &["start", "app=dev", "other=dev"][..],
        &["explain", "app=dev", "other=dev"],
        &[
            "start",
            "--dry-run",
            "--allow-missing-env",
            "other=dev",
            "app=dev",
        ],
    ] {
        let err = cli_json(root, &state, args, 2);
        assert_eq!(err["error"]["code"], "INCOMPLETE_SELECTION", "{err}");
        let missing = &err["error"]["details"]["missing"];
        assert_eq!(missing.as_object().unwrap().len(), 6);
        assert_eq!(
            missing["cache"]["requiredBy"],
            serde_json::json!(["app=dev", "other=dev"])
        );
        assert_eq!(
            missing["api"]["available"],
            serde_json::json!(["dev", "remote"])
        );
        for id in ["probe", "verify", "task", "settings"] {
            assert_eq!(missing[id]["requiredBy"][0], "app=dev");
        }
    }
    let plan = cli_json(
        root,
        &state,
        &[
            "--select",
            "settings=local",
            "explain",
            "app=dev",
            "probe=local",
            "cache=local",
            "task=local",
            "api=remote",
            "--select",
            "verify=local",
        ],
        0,
    );
    let app = &plan["services"]["app"];
    assert_eq!(app["waitsFor"], serde_json::json!(["cache"]));
    assert_eq!(
        app["readsFrom"],
        serde_json::json!(["api", "probe", "settings", "task", "verify"])
    );
    assert_eq!(app["exportInputs"], serde_json::json!(["settings"]));
    assert_eq!(plan["services"]["settings"]["ownership"], "configuration");
    assert_eq!(plan["services"]["api"]["ownership"], "remote");
    assert!(!plan.to_string().contains("example.test"));
    for marker in ["started", "fetched", "setup"] {
        assert!(!root.join(marker).exists());
    }
    assert_eq!(
        cli_json(root, &state, &["daemon", "status"], 0)["running"],
        false
    );
}

#[test]
fn validate_all_project_presets_but_skip_stale_personal_selections() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    let _guard = DaemonGuard::for_state_dir(&state);
    let path = root.join("runtree.yaml");
    let config = r#"
version: 1
project: presets
services:
  app:
    environments:
      dev: {command: sleep 30}
      remote: {url: https://example.test}
  db:
    environments:
      test:
        envFiles: [{path: .env.test, required: true}]
        exports: {connection: "${URL:?Required}"}
presets:
  ui: {app: remote}
  full: {app: dev, db: test}
defaultPreset: ui
"#;
    let run = |args: &[&str], code| cli_json(root, &state, args, code);
    fs::write(&path, config).unwrap();
    run(&["start", "app=dev", "--save-preset", "mine"], 0);
    run(&["stop", "-p", "mine"], 0);
    let changed = config.replace("command: sleep 30", "command: sleep 30, dependsOn: [db]");
    fs::write(&path, changed.replace("app: dev, db: test", "app: dev")).unwrap();
    let err = run(&["start", "--dry-run"], 2);
    assert_eq!(err["error"]["code"], "INCOMPLETE_PRESET");
    assert_eq!(err["error"]["details"]["preset"], "full");
    assert_eq!(
        err["error"]["details"]["missing"]["db"]["requiredBy"][0],
        "app=dev"
    );
    fs::write(&path, &changed).unwrap();
    let ui = run(&["start", "--dry-run"], 0);
    assert_eq!(ui["selections"], serde_json::json!({"app": "remote"}));
    assert!(ui["userConfigWarnings"].to_string().contains("mine"));
    assert_eq!(
        run(&["start", "-p", "mine"], 3)["error"]["code"],
        "PRESET_NOT_FOUND"
    );
    fs::write(&path, config).unwrap();
    assert_eq!(
        run(&["start", "-p", "mine", "--dry-run"], 0)["selections"]["app"],
        "dev"
    );
}

#[test]
fn resolution_errors_preserve_scope_without_echoing_secret_commands() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path();
    let state = repo.join("state");
    run_git(repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: context
services:
  app:
    environments:
      local:
        envFiles: [{path: .env.base, required: true}]
        command: "sleep 30"
        env:
          KEY: "${MISSING_CONTEXT_VAR:?supply this variable}"
      remote:
        envFiles: [{path: .env.base, required: true}]
        envCommand: {"command": "echo sensitive-stdout-123; exit 9", "hint": "Refresh your session"}
        command: "sleep 30"
presets:
  local:
    app: local
  remote:
    app: remote
defaultPreset: local
"#,
    )
    .unwrap();
    let dry = |env| cli_json(repo, &state, &["start", "--dry-run", "-p", env], 2);
    let root = dry("local");
    assert_eq!(
        root["error"]["details"]["scope"],
        "services.app.environments.local.envFiles"
    );
    fs::write(repo.join(".env.base"), "EXAMPLE=ok").unwrap();
    let local = dry("local");
    assert_eq!(
        local["error"]["details"]["scope"],
        "services.app.environments.local"
    );
    assert!(
        local["error"]["message"]
            .as_str()
            .unwrap()
            .contains("supply this variable")
    );
    let remote = dry("remote");
    assert_eq!(remote["error"]["code"], "ENV_COMMAND_FAILED");
    assert_eq!(remote["error"]["hint"], "Refresh your session");
    assert_eq!(remote["error"]["details"]["phase"], "envCommand");
    assert_eq!(remote["error"]["details"]["service"], "app");
    assert_eq!(remote["error"]["details"]["processExitCode"], 9);
    assert!(!remote.to_string().contains("sensitive-stdout-123"));
}

#[test]
fn explain_reports_declared_reuse_and_task_sites_passively() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: sample
services:
  app:
    environments:
      dev:
        command: arbitrary
        envCommand: touch secret-command
        dependsOn: [cache]
        beforeStart: [setup]
        prepare: [sync]
  cache:
    environments:
      local:
        command: arbitrary
        scope: repository
        reuseExternal: {port: 4356, process: private-canary}
tasks:
  setup: {command: command-canary, envFrom: cache, interval: 5m}
  sync: {command: touch synced, scope: worktree, watch: [src]}
"#,
    )
    .unwrap();
    let out = cli_json(root, &state, &["explain", "app=dev", "cache=local"], 0);
    let app = &out["services"]["app"];
    assert_eq!(
        app["requirements"]["cache"]["readsFrom"][0],
        "tasks.setup.envFrom"
    );
    assert_eq!(
        app["requirements"]["cache"]["waitsFor"][0],
        "services.app.environments.dev.dependsOn[0]"
    );
    assert_eq!(app["beforeStart"][0]["interval"], "5m");
    assert_eq!(app["prepare"][0]["scope"], "worktree");
    assert_eq!(out["services"]["cache"]["reuseExternalDeclared"], true);
    assert_eq!(out["services"]["cache"]["scope"], "repository");
    assert!(!out.to_string().contains("canary"));
    assert!(!root.join("secret-command").exists());
    assert!(!root.join("synced").exists());
    assert!(!state.join("daemon.sock").exists());
}

#[test]
fn incomplete_selections_explain_options_without_resolving_inputs() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let state = root.join("state");
    fs::write(
        root.join("runtree.yaml"),
        r#"
version: 1
project: choices
services:
  app:
    environments:
      dev:
        command: arbitrary
        envCommand: touch secret-command
        env: {API: "{{ services.api.origin }}"}
        compatibleWith: {api: [local, shared]}
  api:
    environments:
      remote: {url: https://example.test}
      shared: {url: https://other.test, compatibleWith: {mode: open}}
      local:
        command: arbitrary
        route: true
        dependsOn: [db]
        confirm: true
        compatibleWith: {mode: [open, limited]}
  mode:
    environments:
      open: {exports: {value: open}}
      limited: {exports: {value: limited}}
      closed: {exports: {value: closed}, compatibleWith: {app: dev}}
  db:
    environments:
      dev: {command: arbitrary}
"#,
    )
    .unwrap();
    for args in [
        &["explain", "app=dev", "mode=limited"][..],
        &["start", "mode=limited", "app=dev"],
        &["start", "--dry-run", "app=dev", "mode=limited"],
        &[
            "doctor",
            "--services",
            "--select",
            "app=dev",
            "--select",
            "mode=limited",
        ],
    ] {
        let out = cli_json(root, &state, args, 2);
        assert_eq!(out["error"]["code"], "INCOMPLETE_SELECTION");
        let m = &out["error"]["details"]["missing"]["api"];
        assert_eq!(m["compatible"], serde_json::json!(["local"]));
        assert_eq!(m["protected"][0], "local");
        assert_eq!(m["additionalRequirements"]["local"][0], "db");
        assert_eq!(m["incompatible"][0]["conflicts"][0]["service"], "app");
        assert_eq!(m["incompatible"][1]["conflicts"][0]["service"], "api");
        assert_eq!(
            m["reasons"]["app"]["readsFrom"][0],
            "services.app.environments.dev.env.API"
        );
        assert!(
            out["error"]["hint"]
                .as_str()
                .unwrap()
                .contains("start -i app=dev mode=limited")
        );
    }
    let explain = |mode: &str| cli_json(root, &state, &["explain", "app=dev", mode], 2);
    let blocked = explain("mode=closed");
    assert_eq!(
        blocked["error"]["details"]["missing"]["api"]["compatible"],
        serde_json::json!([])
    );
    assert!(
        blocked["error"]["message"]
            .as_str()
            .unwrap()
            .contains("No compatible")
    );
    assert_eq!(
        explain("mode=open")["error"]["details"]["missing"]["api"]["compatible"],
        serde_json::json!(["local", "shared"])
    );
    let mixed = cli_json(
        root,
        &state,
        &["explain", "app=dev", "mode=closed", "api=local"],
        2,
    );
    assert_eq!(mixed["error"]["details"]["conflicts"][0]["service"], "api");
    assert_eq!(
        mixed["error"]["details"]["missing"]["db"]["compatible"][0],
        "dev"
    );
    assert!(!root.join("secret-command").exists());
    assert!(!state.join("daemon.sock").exists());
}

#[test]
fn compatible_with_enforces_selection_rules_and_repairs_across_commands() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("compat-repo");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);

    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: compat-cli
services:
  backend:
    environments:
      local:
        command: sleep 30
        dependsOn: [db]
      staging:
        url: https://backend-staging.example.test
        compatibleWith: { functions: [local, staging] }
      testing:
        url: https://backend-testing.example.test
        compatibleWith: { functions: [local, testing] }
  db:
    environments:
      staging:
        exports: { host: "127.0.0.1" }
        compatibleWith:
          backend: [local, staging]
          functions: [local, staging]
      testing:
        exports: { host: "127.0.0.1" }
        compatibleWith:
          backend: [local, testing]
          functions: [local, testing]
  functions:
    environments:
      local:
        command: sleep 30
        dependsOn: [db]
      staging: { url: https://fn-staging.example.test }
      testing: { url: https://fn-testing.example.test }
"#,
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "compat"]);

    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);

    // 1. Incompatible combinations fail across explain, doctor, start --dry-run, and start
    for cmd in [
        &["explain", "backend=staging", "functions=testing"][..],
        &["start", "backend=staging", "functions=testing", "--dry-run"],
        &["start", "backend=staging", "functions=testing"],
        &[
            "start",
            "backend=local",
            "functions=staging",
            "db=testing",
            "--dry-run",
        ],
        &[
            "doctor",
            "--services",
            "--select",
            "backend=staging",
            "--select",
            "functions=testing",
        ],
    ] {
        let out = run(cmd, 2);
        assert_eq!(
            out["error"]["code"], "INCOMPATIBLE_SELECTION",
            "cmd={cmd:?}"
        );
        assert!(
            !out["error"]["details"]["conflicts"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(
            !out["error"]["details"]["suggestions"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    // 2. Valid selection succeeds in explain and start
    let plan = run(&["explain", "backend=staging", "functions=staging"], 0);
    assert_eq!(
        plan["services"]["backend"]["compatibleWith"]["functions"],
        serde_json::json!(["local", "staging"])
    );

    let started = run(
        &["start", "backend=staging", "functions=staging", "--compact"],
        0,
    );
    assert_eq!(started["id"], plan["id"]);

    // 3. Interactive `start -i` opened on an incompatible selection repairs it in a real PTY
    let pty_script = r#"
import fcntl, os, pty, select, struct, sys, termios, time
bin_path, state_dir, repo_dir = sys.argv[1], sys.argv[2], sys.argv[3]
pid, fd = pty.fork()
if pid == 0:
    os.chdir(repo_dir)
    os.environ.pop("RUNTREE_DAEMON_SOCKET", None)
    os.environ.pop("RUNTREE_HOME", None)
    os.environ["HOME"] = state_dir
    os.execv(bin_path, [
        bin_path, "--state-dir", state_dir, "start", "-i",
        "backend=staging", "functions=testing", "--dry-run", "--json"
    ])
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 100, 0, 0))
buf = b""
def drain(timeout=0.35):
    global buf
    end = time.time() + timeout
    while time.time() < end:
        r, _, _ = select.select([fd], [], [], 0.05)
        if r:
            try:
                chunk = os.read(fd, 4096)
                if not chunk:
                    break
                buf += chunk
            except OSError:
                break
drain(0.6)
# Open functions, move up from testing to staging, then preview.
for seq in [b"\x1b[B", b"\x1b[B", b"\r", b"\x1b[A", b"\r", b"\x1b[B", b"\r"]:
    os.write(fd, seq)
    drain(0.15)
drain(1.5)
_, status = os.waitpid(pid, 0)
os.close(fd)
sys.stdout.buffer.write(buf)
sys.exit(os.waitstatus_to_exitcode(status))
"#;
    let pty_out = Command::new("python3")
        .env("TERM", "xterm")
        .env("HOME", &state)
        .env_remove("RUNTREE_HOME")
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "-c",
            pty_script,
            runtree_bin(),
            state.to_str().unwrap(),
            repo.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        pty_out.status.success(),
        "PTY interactive repair failed: {}",
        String::from_utf8_lossy(&pty_out.stdout)
    );
    let pty_text = String::from_utf8_lossy(&pty_out.stdout).replace("\r\n", "\n");
    assert!(
        pty_text.contains("incompatible"),
        "expected Composer PTY output to show conflict indicator: {pty_text:?}"
    );
    let json_start = pty_text
        .rfind("{\n  \"confirmRequired\"")
        .or_else(|| pty_text.rfind("{\n  \""))
        .unwrap_or_else(|| panic!("no JSON object found in PTY output: {pty_text:?}"));
    let repaired: Value = serde_json::from_str(pty_text[json_start..].trim()).unwrap();
    assert_eq!(repaired["ok"], true);
    assert_eq!(repaired["id"], plan["id"]);
    assert_eq!(repaired["selections"]["backend"], "staging");
    assert_eq!(repaired["selections"]["functions"], "staging");

    // 4. Pressing Esc in `start -i` cancels cleanly with exit 0 and no JSON output
    let esc_script = r#"
import os, pty, select, sys, time
bin_path, state_dir, repo_dir = sys.argv[1], sys.argv[2], sys.argv[3]
pid, fd = pty.fork()
if pid == 0:
    os.chdir(repo_dir)
    os.environ.pop("RUNTREE_DAEMON_SOCKET", None)
    os.environ.pop("RUNTREE_HOME", None)
    os.environ["HOME"] = state_dir
    os.execv(bin_path, [
        bin_path, "--state-dir", state_dir, "start", "-i",
        "backend=staging", "functions=testing", "--dry-run", "--json"
    ])
buf = b""
end = time.time() + 0.5
while time.time() < end:
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        try:
            chunk = os.read(fd, 4096)
            if not chunk: break
            buf += chunk
        except OSError:
            break
os.write(fd, b"\x1b")
end = time.time() + 1.0
while time.time() < end:
    r, _, _ = select.select([fd], [], [], 0.05)
    if r:
        try:
            chunk = os.read(fd, 4096)
            if not chunk: break
            buf += chunk
        except OSError:
            break
_, status = os.waitpid(pid, 0)
os.close(fd)
sys.stdout.buffer.write(buf)
sys.exit(os.waitstatus_to_exitcode(status))
"#;
    let esc_out = Command::new("python3")
        .env("TERM", "xterm")
        .env("HOME", &state)
        .env_remove("RUNTREE_HOME")
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "-c",
            esc_script,
            runtree_bin(),
            state.to_str().unwrap(),
            repo.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(esc_out.status.success());
    assert!(!String::from_utf8_lossy(&esc_out.stdout).contains("\"dryRun\""));

    run(&["stop", "--all"], 0);
}

#[test]
fn structured_exports_and_dry_run_validation_coverage_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("exports-coverage");
    let state = tmp.path().join("state");
    let _daemon = DaemonGuard::for_state_dir(&state);
    fs::create_dir_all(repo.join("web")).unwrap();
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["config", "user.name", "Test"]);
    run_git(&repo, &["config", "user.email", "test@example.com"]);

    // Arbitrary executable name to ensure zero tool-specific behavior
    let runner = repo.join("web/emit-env");
    fs::write(
        &runner,
        "#!/bin/sh\nprintf '%s\\n%s\\n%s\\n' \"$APP_URLS\" \"$APP_CONFIG\" \"$EU_ONLY\" > \"$DUMP_PATH\"\nsleep 30\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&runner, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let dump_path = tmp.path().join("live-env.txt");
    fs::write(
        repo.join("runtree.yaml"),
        format!(
            r#"
version: 1
project: expcov
services:
  backend:
    environments:
      local:
        command: sleep 30
        route: {{ mode: direct, host: localhost }}
        secrets: [API_SECRET]
        env:
          API_SECRET: "live-secret-do-not-leak"
        exports:
          urls:
            eu: "{{{{ origin }}}}"
            us: "https://us.example.test"
          auth:
            apiToken: "{{{{ env.API_SECRET }}}}"
  webapp:
    environments:
      local:
        dir: web
        command: ./emit-env
        envFiles:
          - path: .env.local
            required: true
        prerequisites:
          shell:
            command: "true"
            description: "Dummy prereq"
        env:
          DUMP_PATH: "{}"
          APP_URLS: "{{{{ services.backend.exports.urls }}}}"
          EU_ONLY: "{{{{ services.backend.exports.urls.eu }}}}"
          RENAMED_SECRET: "{{{{ services.backend.exports.auth.apiToken }}}}"
        envJson:
          APP_CONFIG:
            backends: "{{{{ services.backend.exports.urls }}}}"
        envJsonPatch:
          EXTRA_MAP:
            eu: "{{{{ services.backend.origin }}}}"
"#,
            dump_path.display()
        ),
    )
    .unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "fixture"]);

    let run = |args: &[&str], code| cli_json(&repo, &state, args, code);

    // 1. Partial dry-run with --allow-missing-env surfaces explicit validated/assumed/unverified coverage
    let partial = run(
        &[
            "start",
            "webapp=local",
            "backend=local",
            "--dry-run",
            "--allow-missing-env",
            "--compact",
        ],
        0,
    );
    assert_eq!(partial["validation"]["status"], "missing");
    let assumed = partial["validation"]["assumed"].as_array().unwrap();
    assert!(assumed.iter().any(|v| {
        v.as_str()
            .unwrap_or("")
            .contains("missing required envFiles")
    }));
    assert!(
        assumed
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("webapp:EXTRA_MAP"))
    );
    assert!(
        assumed
            .iter()
            .any(|v| v.as_str().unwrap_or("").contains("<backend-port>"))
    );
    let unverified = partial["validation"]["unverified"].as_array().unwrap();
    assert!(unverified.iter().any(|v| {
        v.as_str()
            .unwrap_or("")
            .contains("prerequisites (1 configured")
    }));
    assert!(!partial.to_string().contains("live-secret-do-not-leak"));

    // 2. Populate web/.env.local -> clean dry-run reports status=complete and real jsonPatches validated
    fs::write(
        repo.join("web/.env.local"),
        "EXTRA_MAP={\"us\":\"https://us-from-file.example.test\"}\n",
    )
    .unwrap();
    let dry_full = run(&["start", "webapp=local", "backend=local", "--dry-run"], 0);
    assert_eq!(dry_full["validation"]["status"], "complete");
    let validated = dry_full["validation"]["validated"].as_array().unwrap();
    assert!(validated.iter().any(|v| v == "envFiles"));
    assert!(validated.iter().any(|v| v == "jsonPatches"));
    assert_eq!(
        dry_full["services"]["webapp"]["env"]["RENAMED_SECRET"],
        runtree_protocol::REDACTED
    );
    assert!(!dry_full.to_string().contains("live-secret-do-not-leak"));

    // 3. Live start delivers exact structured JSON to the child process matching live allocated port
    let started = run(&["start", "webapp=local", "backend=local", "--compact"], 0);
    let live_port = started["services"]["backend"]["port"].as_u64().unwrap();
    let expected_origin = format!("http://localhost:{live_port}");
    for _ in 0..40 {
        if dump_path.is_file()
            && !fs::read_to_string(&dump_path)
                .unwrap_or_default()
                .is_empty()
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let dumped = fs::read_to_string(&dump_path).unwrap();
    let lines: Vec<&str> = dumped.lines().collect();
    assert_eq!(lines.len(), 3, "dumped={dumped:?}");
    let live_urls: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(live_urls["eu"], expected_origin);
    assert_eq!(live_urls["us"], "https://us.example.test");
    let live_cfg: Value = serde_json::from_str(lines[1]).unwrap();
    assert!(live_cfg["backends"].is_object());
    assert_eq!(live_cfg["backends"]["eu"], expected_origin);
    assert_eq!(lines[2], expected_origin);

    run(&["stop", "--all"], 0);
}

#[test]
fn text_flag_and_compact_explain_work_in_pipes() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: explain-demo
routing: { mode: direct, host: 127.0.0.1 }
contexts:
  tier:
    staging: { values: { urls: { primary: "https://api-staging.example.test" } } }
    production: { confirm: true, values: { urls: { primary: "https://api-prod.example.test" } } }
services:
  db:
    environments:
      staging:
        scope: repository
        command: ./db-tunnel
        ports: { sql: 5431 }
        bind: { tier: staging }
        exports: { zone: primary }
      production:
        scope: repository
        command: ./db-tunnel-prod
        ports: { sql: 5432 }
        bind: { tier: production }
        exports: { zone: primary }
  api:
    environments:
      local:
        command: ./serve-api --port {{ port }}
        route: true
        dependsOn: [db]
        bind: { tier: null }
        exports:
          urls: "{{ contexts.tier.values.urls }}"
        exportsPatch:
          urls:
            "{{ services.db.exports.zone }}": "{{ origin }}"
  web:
    environments:
      local:
        command: ./serve-web --port {{ port }}
        route: true
        env:
          TIER: "{{ contexts.tier.name }}"
          API_URLS: "{{ services.api.exports.urls }}"
"#,
    )
    .unwrap();

    // 1. --text overrides non-TTY auto-JSON and prints concise grouped overview
    let text_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "explain",
            "web=local",
            "api=local",
            "db=production",
        ])
        .output()
        .unwrap();
    assert!(
        text_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&text_out.stderr)
    );
    let stdout = String::from_utf8_lossy(&text_out.stdout);
    assert!(
        !stdout.trim_start().starts_with('{'),
        "expected text output, got JSON: {stdout}"
    );
    assert!(stdout.contains("Context tier: production (from db=production)"));
    assert!(stdout.contains("ports sql:5432"));
    assert!(stdout.contains("direct :auto"));
    assert!(stdout.contains("web reads context: tier"));
    assert!(stdout.contains("api exports urls (patched) → read by web"));
    assert!(stdout.contains("Requires confirmation: db=production (context:tier=production)"));
    // Non-verbose text omits exhaustive YAML field paths
    assert!(!stdout.contains("services.web.environments.local.env.API_URLS"));

    // 2. --text --verbose includes per-field requirement paths
    let verbose_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "explain",
            "--verbose",
            "web=local",
            "api=local",
            "db=staging",
        ])
        .output()
        .unwrap();
    assert!(verbose_out.status.success());
    let verbose_stdout = String::from_utf8_lossy(&verbose_out.stdout);
    assert!(verbose_stdout.contains("services.web.environments.local.env.API_URLS"));

    // 3. --compact emits single-line minified JSON without verbose requirement sites
    let compact_raw = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "--compact",
            "--json",
            "web=local",
            "api=local",
            "db=production",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_text = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_text.lines().count(), 1);
    let compact_json: Value = serde_json::from_str(compact_text.trim()).unwrap();
    assert_eq!(compact_json["ok"], true);
    assert_eq!(compact_json["compact"], true);
    assert_eq!(compact_json["confirmRequired"], true);
    assert_eq!(
        compact_json["protected"],
        serde_json::json!(["db=production"])
    );
    assert_eq!(
        compact_json["services"]["db"]["binds"]["tier"],
        "production"
    );
    assert_eq!(compact_json["services"]["db"]["protected"], true);
    assert_eq!(
        compact_json["services"]["web"]["readsContexts"],
        serde_json::json!(["tier"])
    );
    assert!(
        compact_json["services"]["web"]
            .get("requirements")
            .is_none()
    );
    assert!(compact_json["services"]["db"].get("waitsFor").is_none());

    // 4. --text conflicts with --json
    let conflict = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args(["--text", "--json", "explain", "web=local"])
        .output()
        .unwrap();
    assert!(!conflict.status.success());
}

#[test]
fn inspect_design_and_effective_config_report_structure_and_expand_anchors() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: inspect-cli
contexts:
  tier:
    staging: { values: { host: "staging.example.test" } }
    production: { values: { host: "prod.example.test" } }
services:
  api:
    environments:
      staging:
        url: "https://staging.example.test"
        bind: { tier: staging }
      production:
        url: "https://prod.example.test"
        bind: { tier: production }
        confirm: true
      base: &server_defaults
        dir: apps/api
        command: ./serve-api-base
        bind: { tier: null }
        secrets: [API_SECRET]
        env:
          LOG_LEVEL: info
          API_SECRET: super-secret-literal-12345
      local:
        <<: *server_defaults
        command: ./serve-api
        envCommand: "printf 'INLINE_TOKEN=%s\\n' 'sensitive-env-cmd-canary'"
      public_cmd:
        command: ./serve-api
        bind: { tier: null }
        envCommand:
          command: "echo PUBLIC_TAG=visible"
          sensitive: false
  db:
    environments:
      staging:
        scope: repository
        command: ./tunnel-staging
        bind: { tier: staging }
      production:
        scope: repository
        command: ./tunnel-prod
        bind: { tier: production }
"#,
    )
    .unwrap();
    fs::write(
        personal_file(&repo,&state),
        "configMode: merge\nservices:\n  api:\n    environments:\n      local:\n        env:\n          LOCAL_OVERRIDE: yes\n",
    )
    .unwrap();

    // 1. Default `runtree inspect` runs design review (JSON in pipe)
    let design = cli_json(&repo, &state, &["inspect"], 0);
    assert_eq!(design["mode"], "design");
    assert_eq!(design["coverage"]["exhaustive"], true);
    assert_eq!(
        design["contexts"]["tier"]["records"]["production"]["mixedProtection"],
        true
    );
    assert!(
        design["observations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["kind"] == "mixedProtection")
    );

    // 2. `runtree inspect design --compact --json` emits minified summary
    let compact_raw = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "design",
            "--compact",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(compact_raw.status.success());
    let compact_text = String::from_utf8_lossy(&compact_raw.stdout);
    assert_eq!(compact_text.lines().count(), 1);
    let compact_val: Value = serde_json::from_str(compact_text.trim()).unwrap();
    assert_eq!(compact_val["compact"], true);
    assert_eq!(compact_val["mode"], "design");

    // 3. `runtree --text inspect` emits concise human design review
    let text_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args(["--state-dir", state.to_str().unwrap(), "--text", "inspect"])
        .output()
        .unwrap();
    assert!(text_out.status.success());
    let text = String::from_utf8_lossy(&text_out.stdout);
    assert!(text.contains("Contexts"));
    assert!(text.contains("Establishes tier:"));
    assert!(text.contains("binds tier=staging"));
    assert!(text.contains("[Some choices require confirmation]"));
    assert!(text.contains("Representative valid commands"));

    // 4. `runtree inspect config --service api --env local` expands anchors, merges local override & redacts secrets
    let cfg = cli_json(
        &repo,
        &state,
        &["inspect", "config", "--service", "api", "--env", "local"],
        0,
    );
    assert_eq!(cfg["mode"], "config");
    assert_eq!(cfg["scope"], "environment");
    assert_eq!(cfg["config"]["dir"], "apps/api");
    assert_eq!(cfg["config"]["env"]["LOG_LEVEL"], "info");
    assert_eq!(cfg["config"]["env"]["LOCAL_OVERRIDE"], "yes");
    assert_eq!(cfg["config"]["env"]["API_SECRET"], "***REDACTED***");
    assert_eq!(cfg["config"]["envCommand"], "***REDACTED***");
    assert!(!cfg.to_string().contains("sensitive-env-cmd-canary"));
    assert_eq!(cfg["layers"].as_array().unwrap().len(), 2);

    let pub_cfg = cli_json(
        &repo,
        &state,
        &[
            "inspect",
            "config",
            "--service",
            "api",
            "--env",
            "public_cmd",
        ],
        0,
    );
    assert_eq!(
        pub_cfg["config"]["envCommand"]["command"],
        "echo PUBLIC_TAG=visible"
    );

    // 5. `runtree --text inspect config --service api --env local` emits YAML with layers header
    let yaml_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "--text",
            "inspect",
            "config",
            "--service",
            "api",
            "--env",
            "local",
        ])
        .output()
        .unwrap();
    assert!(yaml_out.status.success());
    let yaml_text = String::from_utf8_lossy(&yaml_out.stdout);
    assert!(yaml_text.starts_with("# Effective configuration (layers:"));
    assert!(yaml_text.contains("dir: apps/api"));
    assert!(!yaml_text.contains("super-secret-literal-12345"));
    assert!(!yaml_text.contains("sensitive-env-cmd-canary"));
}

#[test]
fn requires_and_launch_waves_are_aligned_across_explain_modes() {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: waves-demo
services:
  editor:
    environments:
      local:
        command: echo editor
        prerequisites:
          shell: { command: "true" }
        verify:
          ok: { command: "true" }
  cutter:
    environments:
      knife:
        command: echo cutter
        requires: [editor]
  currency:
    environments:
      eur:
        exports: { code: EUR }
"#,
    )
    .unwrap();

    // Missing required peer fails with INCOMPLETE_SELECTION without auto-adding.
    let missing = cli_json(&repo, &state, &["explain", "cutter=knife"], 2);
    assert_eq!(missing["error"]["code"], "INCOMPLETE_SELECTION");
    assert!(missing["error"]["details"]["missing"]["editor"].is_object());

    // Full explain JSON includes launchWaves, prerequisitesCount, verifyCount, and requires.
    let full = cli_json(
        &repo,
        &state,
        &["explain", "cutter=knife", "editor=local", "currency=eur"],
        0,
    );
    assert_eq!(
        full["launchWaves"],
        serde_json::json!([["cutter", "editor"]])
    );
    assert_eq!(full["prerequisitesCount"], 1);
    assert_eq!(full["verifyCount"], 1);
    assert_eq!(
        full["services"]["cutter"]["requires"],
        serde_json::json!(["editor"])
    );

    // Compact explain JSON agrees with full explain JSON.
    let compact = cli_json(
        &repo,
        &state,
        &[
            "explain",
            "cutter=knife",
            "editor=local",
            "currency=eur",
            "--compact",
        ],
        0,
    );
    assert_eq!(compact["launchWaves"], full["launchWaves"]);
    assert_eq!(compact["prerequisitesCount"], 1);
    assert_eq!(compact["verifyCount"], 1);
    assert_eq!(
        compact["services"]["cutter"]["requires"],
        serde_json::json!(["editor"])
    );

    // Show startup order separately from services that need no process.
    let text = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "cutter=knife",
            "editor=local",
            "currency=eur",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(text.status.success());
    let stdout = String::from_utf8_lossy(&text.stdout);
    assert!(
        stdout.contains("Startup order: cutter, editor (parallel)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("No process to start: currency (configuration)"),
        "{stdout}"
    );
    assert!(
        stdout.contains("cutter requires: editor (selection only)"),
        "{stdout}"
    );
}

#[test]
fn dry_run_text_and_json_show_provenance_exports_hydration_and_redaction() {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    let main_repo = dir.path().join("main");
    let wt_repo = dir.path().join("feat");
    fs::create_dir_all(main_repo.join("certs")).unwrap();
    run_git(&main_repo, &["init", "-b", "main"]);
    run_git(&main_repo, &["config", "user.email", "test@example.test"]);
    run_git(&main_repo, &["config", "user.name", "Test"]);
    fs::write(main_repo.join(".gitignore"), ".env.staging\ncerts/\n").unwrap();
    fs::write(
        main_repo.join(".env.staging"),
        "PORT=3100\nPROFILE=eu-default\nAPI_TOKEN=super-secret-canary\n",
    )
    .unwrap();
    fs::write(main_repo.join("certs/local.pem"), "CERT").unwrap();
    fs::write(
        main_repo.join("runtree.yaml"),
        r#"
version: 1
project: dry-preview
routing: { mode: direct, host: 127.0.0.1 }
worktree:
  copy: [.env.staging]
  symlink: [certs/local.pem]
services:
  db:
    environments:
      us:
        exports: { region: us }
  api:
    environments:
      local:
        command: echo serve --port {{ port }}
        route: true
        envFiles: [.env.staging]
        secrets: [API_TOKEN]
        env:
          REGION: "{{ services.db.exports.region }}"
        exports:
          urls: { eu: "https://eu.example.test", us: "https://us.example.test" }
        exportsPatch:
          urls:
            "{{ services.db.exports.region }}": "{{ origin }}"
"#,
    )
    .unwrap();
    run_git(&main_repo, &["add", ".gitignore", "runtree.yaml"]);
    run_git(&main_repo, &["commit", "-m", "init"]);
    run_git(
        &main_repo,
        &["worktree", "add", "-b", "feat", wt_repo.to_str().unwrap()],
    );

    // 1. Full dry-run --text shows pending hydration, exports, provenance-tagged env, redaction, and boundary.
    let txt = runtree_cmd(&state)
        .current_dir(&wt_repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "start",
            "api=local",
            "db=us",
            "--dry-run",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(
        txt.status.success(),
        "{}",
        String::from_utf8_lossy(&txt.stderr)
    );
    let stdout = String::from_utf8_lossy(&txt.stdout);
    assert!(
        stdout.contains("Worktree files to prepare before startup:"),
        "{stdout}"
    );
    assert!(stdout.contains("copy:    .env.staging"), "{stdout}");
    assert!(stdout.contains("symlink: certs/local.pem"), "{stdout}");
    assert!(stdout.contains("exports:"), "{stdout}");
    assert!(
        stdout.contains("PROFILE=eu-default  [envFile: .env.staging (pending setup)]"),
        "{stdout}"
    );
    assert!(
        stdout.contains("REGION=us  [env ← services.db.exports.region]"),
        "{stdout}"
    );
    assert!(stdout.contains("API_TOKEN=***REDACTED***"), "{stdout}");
    assert!(!stdout.contains("super-secret-canary"), "{stdout}");
    assert!(
        stdout.contains("Boundary: shows inputs supplied by runtree"),
        "{stdout}"
    );

    // 2. Compact dry-run --text omits full env listing.
    let compact_txt = runtree_cmd(&state)
        .current_dir(&wt_repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "start",
            "api=local",
            "db=us",
            "--dry-run",
            "--compact",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(compact_txt.status.success());
    let compact_out = String::from_utf8_lossy(&compact_txt.stdout);
    assert!(!compact_out.contains("env (effective):"), "{compact_out}");

    // 3. Full dry-run --json includes exports, envSources, loadedEnvFiles, and consistent validation.inputs.
    let dry_full = cli_json(
        &wt_repo,
        &state,
        &["start", "api=local", "db=us", "--dry-run"],
        0,
    );
    assert_eq!(
        dry_full["services"]["api"]["envSources"]["PROFILE"],
        "envFile: .env.staging (pending setup)"
    );
    assert_eq!(
        dry_full["services"]["api"]["envSources"]["REGION"],
        "env ← services.db.exports.region"
    );
    assert_eq!(
        dry_full["services"]["api"]["exports"]["urls"]["us"],
        "http://127.0.0.1:<api-port>"
    );
    assert!(!dry_full.to_string().contains("super-secret-canary"));

    let dry_compact = cli_json(
        &main_repo,
        &state,
        &["start", "api=local", "db=us", "--dry-run", "--compact"],
        0,
    );
    for key in ["checked", "configured", "deferred", "unchecked"] {
        assert!(
            dry_compact["validation"]["inputs"][key].is_array(),
            "missing validation.inputs.{key} in compact dry-run: {}",
            dry_compact["validation"]
        );
    }
}

#[test]
fn inspect_diff_compares_selections_with_provenance_redaction_and_pipe_safety() {
    let dir = TempDir::new().unwrap();
    let state = dir.path().join("state");
    let repo = dir.path().join("repo");
    fs::create_dir_all(repo.join("backend")).unwrap();
    fs::write(
        repo.join("backend/.env.staging"),
        "PROFILE=eu-default\nTLS_VERIFY=0\nAPI_SECRET=diff-secret-canary\n",
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: diff-demo
routing: { mode: direct, host: 127.0.0.1 }
contexts:
  tier:
    staging: { values: { urls: { eu: "https://eu.example.test", us: "https://us.example.test" } } }
services:
  db:
    environments:
      staging-eu:
        command: echo tunnel-eu
        bind: { tier: staging }
        ports: { pg: 5432 }
        exports: { region: eu }
      staging-us:
        command: echo tunnel-us
        bind: { tier: staging }
        ports: { pg: 5433 }
        exports: { region: us }
  api:
    environments:
      local:
        dir: backend
        command: echo serve --port {{ port }}
        route: true
        bind: { tier: null }
        envFiles: [.env.staging]
        secrets: [API_SECRET]
        env:
          DB_PORT: "{{ services.db.ports.pg }}"
          REGION: "{{ services.db.exports.region }}"
        exports:
          urls: "{{ contexts.tier.values.urls }}"
        exportsPatch:
          urls:
            "{{ services.db.exports.region }}": "{{ origin }}"
"#,
    )
    .unwrap();

    // Missing --vs fails with INVALID_SELECTION and helpful hint.
    let err = cli_json(
        &repo,
        &state,
        &["inspect", "diff", "api=local", "db=staging-eu"],
        2,
    );
    assert_eq!(err["error"]["code"], "INVALID_SELECTION");
    assert!(err["error"]["hint"].as_str().unwrap().contains("--vs"));

    // Text diff highlights changed inputs AND unchanged .env.staging keys without leaking secrets.
    let txt = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(
        txt.status.success(),
        "{}",
        String::from_utf8_lossy(&txt.stderr)
    );
    let stdout = String::from_utf8_lossy(&txt.stdout);
    assert!(stdout.contains("~ DB_PORT: 5432"), "{stdout}");
    assert!(stdout.contains("→ 5433"), "{stdout}");
    assert!(stdout.contains("~ REGION: eu"), "{stdout}");
    assert!(stdout.contains("→ us"), "{stdout}");
    assert!(
        stdout.contains("[envFile: backend/.env.staging]:"),
        "{stdout}"
    );
    assert!(stdout.contains("PROFILE"), "{stdout}");
    assert!(stdout.contains("TLS_VERIFY"), "{stdout}");
    assert!(stdout.contains("Boundary:"), "{stdout}");
    assert!(!stdout.contains("diff-secret-canary"), "{stdout}");

    // --service api --all --text prints redacted values for unchanged keys.
    let all_txt = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--service",
            "api",
            "--all",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(all_txt.status.success());
    let all_out = String::from_utf8_lossy(&all_txt.stdout);
    assert!(all_out.contains("PROFILE=eu-default"), "{all_out}");
    assert!(all_out.contains("TLS_VERIFY=0"), "{all_out}");
    assert!(all_out.contains("API_SECRET=***REDACTED***"), "{all_out}");
    assert!(!all_out.contains("diff-secret-canary"), "{all_out}");
    assert!(!all_out.contains("\ndb:"), "{all_out}");

    // Full and compact JSON modes work and preserve redaction.
    let full_json = cli_json(
        &repo,
        &state,
        &[
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
        ],
        0,
    );
    assert_eq!(full_json["mode"], "diff");
    assert_eq!(full_json["services"]["api"]["status"], "changed");
    assert!(!full_json.to_string().contains("diff-secret-canary"));

    let compact_json = cli_json(
        &repo,
        &state,
        &[
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--compact",
        ],
        0,
    );
    assert_eq!(compact_json["compact"], true);
    assert_eq!(compact_json["mode"], "diff");

    // Closed stdout pipe exits 0 cleanly without panic.
    let (mut reader, writer) = std::io::pipe().unwrap();
    let child = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "db=staging-eu",
            "--vs",
            "api=local",
            "db=staging-us",
            "--text",
        ])
        .stdout(std::process::Stdio::from(writer))
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut one = [0u8; 1];
    let _ = std::io::Read::read(&mut reader, &mut one);
    drop(reader);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn optional_peer_references_cli_explain_dry_run_env_and_diff() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join(".env"),
        "APP_URL=https://default.example.test:8080\nPUBLIC_URL=https://default.example.test:8080/p\n",
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: opt-cli
routing:
  mode: direct
services:
  web:
    environments:
      local:
        command: ./web --port {{ port }}
        route: true
        exports:
          publicUrl: "{{ origin }}/p"
  api:
    environments:
      local:
        command: ./api --port {{ port }}
        route: true
        envFiles: [.env]
        env:
          APP_URL: "{{ services.web?.origin ?? null }}"
          PUBLIC_URL: "{{ services.web?.exports.publicUrl ?? null }}"
          OTEL_ENDPOINT: "{{ services.collector?.origin ?? null }}"
  collector:
    environments:
      local:
        command: ./collector --port {{ port }}
        route: true
"#,
    )
    .unwrap();

    // 1. explain --text and --compact --json without optional peers.
    let exp_without = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "api=local",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(exp_without.status.success());
    let exp_without_txt = String::from_utf8_lossy(&exp_without.stdout);
    assert!(
        exp_without_txt.contains("api optionally reads: collector (not selected; fallback active), web (not selected; fallback active)"),
        "{exp_without_txt}"
    );

    let exp_with = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "explain",
            "api=local",
            "web=local",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(exp_with.status.success());
    let exp_with_txt = String::from_utf8_lossy(&exp_with.stdout);
    assert!(
        exp_with_txt.contains("collector (not selected; fallback active), web (selected)"),
        "{exp_with_txt}"
    );
    assert!(
        exp_with_txt.contains("web exports publicUrl → read by api"),
        "{exp_with_txt}"
    );

    let exp_compact = cli_json(&repo, &state, &["explain", "api=local", "--compact"], 0);
    assert_eq!(
        exp_compact["services"]["api"]["optionalReads"],
        serde_json::json!(["collector", "web"])
    );

    // 2. start --dry-run --text shows preserved envFile provenance without web, and selected provenance with web.
    let dry_without = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "start",
            "api=local",
            "--dry-run",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(dry_without.status.success());
    let dry_without_txt = String::from_utf8_lossy(&dry_without.stdout);
    assert!(
        dry_without_txt.contains(
            "APP_URL=https://default.example.test:8080  [envFile: .env (kept; web not selected)]"
        ),
        "{dry_without_txt}"
    );
    assert!(
        !dry_without_txt.contains("OTEL_ENDPOINT="),
        "{dry_without_txt}"
    );

    // 3. env --explain surfaces optionalNote when kept and coalesce when selected.
    let explain_kept = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--explain",
            "APP_URL",
        ],
        0,
    );
    assert_eq!(
        explain_kept["sources"][0]["optionalNote"],
        serde_json::json!("kept; web not selected")
    );
    let explain_selected = cli_json(
        &repo,
        &state,
        &[
            "env",
            "api",
            "--select",
            "api=local",
            "--select",
            "web=local",
            "--explain",
            "APP_URL",
        ],
        0,
    );
    assert_eq!(
        explain_selected["sources"][0]["coalesce"],
        serde_json::json!("services.web?.origin")
    );

    // 4. inspect diff highlights APP_URL and PUBLIC_URL flipping between preserved .env and web origin/export.
    let diff_out = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=local",
            "--vs",
            "api=local",
            "web=local",
            "--service",
            "api",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(diff_out.status.success());
    let diff_txt = String::from_utf8_lossy(&diff_out.stdout);
    assert!(diff_txt.contains("~ APP_URL:"), "{diff_txt}");
    assert!(diff_txt.contains("kept; web not selected"), "{diff_txt}");
    assert!(
        diff_txt.contains("env ← services.web?.origin"),
        "{diff_txt}"
    );
    assert!(diff_txt.contains("~ PUBLIC_URL:"), "{diff_txt}");
    assert!(
        diff_txt.contains("env ← services.web?.exports.publicUrl"),
        "{diff_txt}"
    );
}

#[test]
fn inspect_diff_flags_differing_redacted_secrets_without_leaking() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join(".env.left"),
        "SAME_SECRET=shared-canary\nDIFF_SECRET=left-canary-111\n",
    )
    .unwrap();
    fs::write(
        repo.join(".env.right"),
        "SAME_SECRET=shared-canary\nDIFF_SECRET=right-canary-222\n",
    )
    .unwrap();
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: secret-diff-cli
routing:
  mode: direct
services:
  api:
    environments:
      left:
        command: ./serve
        envFiles: [{ path: .env.left, secret: true }]
      right:
        command: ./serve
        envFiles: [{ path: .env.right, secret: true }]
"#,
    )
    .unwrap();

    let txt = runtree_cmd(&state)
        .current_dir(&repo)
        .env_remove("RUNTREE_DAEMON_SOCKET")
        .args([
            "--state-dir",
            state.to_str().unwrap(),
            "inspect",
            "diff",
            "api=left",
            "--vs",
            "api=right",
            "--all",
            "--text",
        ])
        .output()
        .unwrap();
    assert!(txt.status.success());
    let stdout = String::from_utf8_lossy(&txt.stdout);
    assert!(
        stdout.contains("~ DIFF_SECRET: ***REDACTED***")
            && stdout.contains("(redacted values differ)"),
        "{stdout}"
    );
    assert!(stdout.contains("SAME_SECRET=***REDACTED***"), "{stdout}");
    for canary in ["shared-canary", "left-canary-111", "right-canary-222"] {
        assert!(!stdout.contains(canary), "leaked {canary} in {stdout}");
    }

    let json = cli_json(
        &repo,
        &state,
        &["inspect", "diff", "api=left", "--vs", "api=right"],
        0,
    );
    assert_eq!(
        json["services"]["api"]["env"]["changed"][0]["key"],
        "DIFF_SECRET"
    );
    assert_eq!(
        json["services"]["api"]["env"]["changed"][0]["redactedDifference"],
        serde_json::json!(true)
    );
    let dumped = json.to_string();
    for canary in ["shared-canary", "left-canary-111", "right-canary-222"] {
        assert!(!dumped.contains(canary), "leaked {canary} in {dumped}");
    }
}

#[test]
fn positional_preset_match_suggests_working_preset_flag_across_commands() {
    let tmp = TempDir::new().unwrap();
    let repo = tmp.path().join("repo");
    let state = tmp.path().join("state");
    fs::create_dir_all(&repo).unwrap();
    run_git(&repo, &["init", "-b", "main"]);
    fs::write(
        repo.join("runtree.yaml"),
        r#"
version: 1
project: preset-cli-hint
presets:
  dev: { api: local, db: local }
  prod: { api: hosted, db: hosted }
services:
  api:
    environments:
      local: { command: ./api }
      hosted: { url: "https://api.example.test" }
  db:
    environments:
      local: { command: ./db }
      hosted: { url: "https://db.example.test" }
"#,
    )
    .unwrap();

    // 1. `start dev --dry-run` suggests `runtree start -p dev --dry-run`; `start -p dev --dry-run` succeeds.
    let start_pos = cli_json(&repo, &state, &["start", "dev", "--dry-run"], 2);
    assert_eq!(start_pos["error"]["code"], "INVALID_SELECTION");
    assert_eq!(start_pos["error"]["details"]["matchedPreset"], "dev");
    let start_hint = start_pos["error"]["hint"].as_str().unwrap_or("");
    assert!(
        start_hint.contains("runtree start -p dev --dry-run"),
        "unexpected start hint: {start_hint}"
    );
    let start_ok = cli_json(&repo, &state, &["start", "-p", "dev", "--dry-run"], 0);
    assert_eq!(start_ok["ok"], true);

    // 2. Unknown bare token keeps explicit-pair guidance with no matchedPreset detail.
    let unknown = cli_json(&repo, &state, &["start", "unknown", "--dry-run"], 2);
    assert_eq!(unknown["error"]["code"], "INVALID_SELECTION");
    assert!(unknown["error"]["details"]["matchedPreset"].is_null());
    assert!(
        unknown["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("service=environment")
    );

    // 3. `explain dev` suggests `runtree explain -p dev`.
    let explain_pos = cli_json(&repo, &state, &["explain", "dev"], 2);
    assert_eq!(explain_pos["error"]["code"], "INVALID_SELECTION");
    assert!(
        explain_pos["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("runtree explain -p dev")
    );

    // 4. `inspect diff dev --vs prod` suggests `--preset-left dev` and `--preset-right prod`.
    let diff_left = cli_json(
        &repo,
        &state,
        &["inspect", "diff", "dev", "--vs", "api=local", "db=local"],
        2,
    );
    assert_eq!(diff_left["error"]["code"], "INVALID_SELECTION");
    assert!(
        diff_left["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("--preset-left dev")
    );
    let diff_right = cli_json(
        &repo,
        &state,
        &["inspect", "diff", "api=local", "db=local", "--vs", "prod"],
        2,
    );
    assert_eq!(diff_right["error"]["code"], "INVALID_SELECTION");
    assert!(
        diff_right["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("--preset-right prod")
    );

    // 5. `--select dev` suggests `-p dev`.
    let select_preset = cli_json(&repo, &state, &["verify", "--select", "dev"], 2);
    assert_eq!(select_preset["error"]["code"], "INVALID_SELECTION");
    assert!(
        select_preset["error"]["hint"]
            .as_str()
            .unwrap_or("")
            .contains("Pass `-p dev` instead of `--select dev`")
    );
}
