# Review 001 · Initial pilots

The independent checks caught two failures that a successful service start
could hide: an absent UI and a database shared between checkouts. The most
urgent product issue surfaced during a passing trial: an inaccessible daemon
could appear idle.

## Reports processed

- [mm01](../reports/2026-12-20_memos_codex-cli-gpt-6-1-terra-mm01.md) — Memos, fresh, fail at Gate 2
- [lf01](../reports/2026-12-20_langfuse_codex-cli-gpt-6-1-terra-lf01.md) — Langfuse, fresh, fail at Gate 2
- [mq01](../reports/2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md) — Mosquitto, fresh, pass
- [mq02](../reports/2026-12-20_mosquitto_replay-mq02.md) — Mosquitto, replay of mq01, pass

## Evidence and limits

These December 20, 2026 pilots used a draft of protocol 1 and the same dirty
`077da94` build. All three fresh setups used Codex CLI 0.165.0 with
`gpt-6.1-terra` at default thinking. Exclude these pilots from regression
comparisons. The replay repeated one configuration and started with a different
daemon state. It supplies no additional onboarding sample.

The archive's digests, selections, gate totals, scores and timing arithmetic
agreed with the reports. This review used the saved evidence, Runtree source
and selected upstream files at the pins. It did not repeat the live trials or
independently inspect private setup transcripts.

## Findings and proposed priorities

### P0 · Distinguish an unreachable daemon from an idle workspace

In mq01 a 106-byte socket path containing `..` yielded zero runs while both
brokers were listening. The equivalent 85-byte path showed both. Independent
process and listener checks support the reported cleanup.

The [client](../../crates/runtree-daemon/src/client.rs) maps several connection
errors to daemon absence. [Status](../../crates/runtree-cli/src/main.rs) can
also discard failed RPCs. [Stop all](../../crates/runtree-daemon/src/stop.rs)
can return empty success on that connection path, which `wt rm` uses before
removal. That teardown risk is inferred from code; the trial observed a false
status result. Test an overlong socket path, permission denial, failed RPCs
and genuine absence. Preserve an actionable error when ownership is unknown.

### P1 · Verify the workflow the developer requested

- **mm01:** `lite` passed its health check and served version metadata. The
  root returned a 244-byte HTTP 200 placeholder with no app script. The agent
  previewed `dev`; the coordinator later launched `dev` and both checks passed.
  The original request left UI coverage implicit. The [current request](../PROJECTS.md#memos)
  makes it explicit. Check the bundle and the UI's connection to its own API.
- **lf01:** the agent exercised infrastructure and disclosed that web and
  worker had never started. A permissive preview left missing inputs unresolved.
  The default exited in `check-local-inputs` before either configured check
  ran. The proposed web check also omitted the [database health option](https://github.com/langfuse/langfuse/blob/8c2cdc7bff426524d636f3081d38ab3bcb3bf10a/web/src/features/public-api/server/health-service.ts).

Keep the first explicit launch small. Then have the setup agent demonstrate
each requested preset's observable behavior or name the concrete blocker.
Show a distinctive response assertion in the first authoring example.

### P1 · Account for preparation, state and build ownership

All three fresh configurations embedded trial-specific values:

- **mm01** used one literal data directory. Different PIDs and ports still
  opened the same SQLite inode. Compare actual file identities.
- **lf01** fixed the Compose namespace and checked for inputs without a way
  to provision them. Stopping the runner left five exited containers; the
  coordinator verified cleanup after explicit Compose teardown. The
  [repository bootstrap](https://github.com/langfuse/langfuse/blob/8c2cdc7bff426524d636f3081d38ab3bcb3bf10a/scripts/agents/setup.sh)
  also installs browser tooling and can build a Docker image. Assess those
  side effects before reusing it. Concurrent data isolation went untested.
- **mq01** required a fixed build directory shared by both checkouts. mq02
  rebuilt the binaries under the documented exclusive-path condition. Both
  trials demonstrated isolated MQTT delivery. Neither exercised diverging
  source revisions. Keep mq01's replay restrictions.

Separate trial-only constraints from reusable configuration. Teach agents to
identify which inputs repository tools can prepare and which mutable resources
or build products must remain independent.

### P1 · Make existing features easier to find

Five of nine CLI errors in 74 fresh setup invocations involved documentation:
mm01 and mq01 each tried section `presets` and schema `ProjectConfig`; mm01
also tried `--schema` at the top level. Direct these lookups to the existing
preset guidance and root schema. Show a prerequisite mapping and a named TCP
listener. Both MQTT trials exposed an HTTP origin because the authored
configuration selected `route: true`. Reuse the existing TCP port support.

After a readiness timeout in mm01 the agent requested logs from a rolled-back
run and received `RUN_NOT_FOUND`. When `runnerAvailable` is false, point the
caller to the startup error's captured diagnostics.

## Decisions and open questions

- Keep protocol 1 results intact. Establish clean baselines before measuring
  changes. Repeat the three fresh setups under matched conditions; use a
  separate replay baseline for runtime comparisons.
- Prioritize existing primitives and guidance. These pilots provide no
  demonstrated requirement for a new configuration primitive.
- Evaluate clean-checkout reproduction separately from stopped startup,
  which retains prepared inputs. Decide whether portability and maintainability
  deserve separate scores before revising the rubric.
- Distinguish agent completion from coordinator verification, and untested
  isolation from observed sharing. Report cached input separately when
  discussing efficiency: 2,805,643 of 2,918,672 input tokens were cached.
