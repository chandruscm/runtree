# Review 008 · Round 5 fresh setup on `7308047`

**Six projects passed all four gates.** Ghost passed the primary checks but failed in the linked checkout. Three setups failed at the primary gate. Four network denials and two storage limits left six projects unscored. The highest priority is to tell users when a stop request has already triggered cancellation and cleanup is still running.

## Reports processed

- [8a5b76ad](../reports/2026-12-26_excalidraw_codex-cloud-gpt-6-1-terra-8a5b76ad.md) — excalidraw, fresh, pass
- [c5b884f5](../reports/2026-12-26_mosquitto_codex-cloud-gpt-6-1-terra-c5b884f5.md) — mosquitto, fresh, pass
- [70368fb7](../reports/2026-12-26_memos_codex-cloud-gpt-6-1-terra-70368fb7.md) — memos, fresh, pass
- [7fa7cbd1](../reports/2026-12-26_koel_codex-cloud-gpt-6-1-terra-7fa7cbd1.md) — koel, fresh, pass
- [8840c050](../reports/2026-12-27_jellyfin_codex-cloud-gpt-6-1-terra-8840c050.md) — jellyfin, fresh, fail
- [51932d24](../reports/2026-12-27_paperless-ngx_codex-cloud-gpt-6-1-terra-51932d24.md) — paperless-ngx, fresh, pass
- [2b8e7b1e](../reports/2026-12-27_mastodon_codex-cloud-gpt-6-1-terra-2b8e7b1e.md) — mastodon, fresh, fail
- [c443109e](../reports/2026-12-27_ghost_codex-cloud-gpt-6-1-terra-c443109e.md) — ghost, fresh, partial
- [40690886](../reports/2026-12-27_kafbat_codex-cloud-gpt-6-1-terra-40690886.md) — kafbat, fresh, blocked
- [053a10d1](../reports/2026-12-27_qdrant_codex-cloud-gpt-6-1-terra-053a10d1.md) — qdrant, fresh, pass
- [70cef276](../reports/2026-12-27_plausible_codex-cloud-gpt-6-1-terra-70cef276.md) — plausible, fresh, blocked
- [76cbfdf3](../reports/2026-12-27_polar_codex-cloud-gpt-6-1-terra-76cbfdf3.md) — polar, fresh, fail
- [ddf11f8b](../reports/2026-12-27_langfuse_codex-cloud-gpt-6-1-terra-ddf11f8b.md) — langfuse, fresh, blocked
- [8f7d358f](../reports/2026-12-27_librechat_codex-cloud-gpt-6-1-terra-8f7d358f.md) — librechat, fresh, blocked
- [321b7f15](../reports/2026-12-27_immich_codex-cloud-gpt-6-1-terra-321b7f15.md) — immich, fresh, blocked
- [28a46e91](../reports/2026-12-27_opentelemetry-demo_codex-cloud-preflight-28a46e91.md) — opentelemetry-demo, fresh, blocked

## Findings

### Scope and limits

This review covers each of the 16 pinned projects once, across four tiers on 26–27 December 2026 UTC. The coordinator built a clean [runtree 0.2.0 candidate](https://github.com/chandruscm/runtree/commit/73080476487e8b4a9d51f8ad02570cbf974705dc). The [standard setup protocol](../README.md) covered source integrity, stopped primary startup and application checks, a simultaneous linked checkout, and teardown. No extra scenario, replay or debug trial was scheduled.

| First unmet requirement | Scored results | External blockers |
|---|---|---|
| Host preflight | — | OpenTelemetry Demo |
| Gate 2, primary | Jellyfin, Mastodon, Polar | Kafbat, Plausible, Langfuse, Immich |
| Gate 3, simultaneous checkouts | Ghost | LibreChat |
| All four gates passed | Excalidraw, Mosquitto, Memos, Koel, Paperless-ngx, Qdrant | — |

The 15 setups used separate context-blind Codex Cloud sessions with `gpt-6.1-terra` at default thinking. Each session continued for the exact second request. The standalone CLI could not reach its model endpoint from this host. The reports therefore record the Cloud harness as `other`. The host ran Debian x86-64 on four CPUs with 16 GB of RAM and rootless Docker VFS. Each trial had its own checkout, home, state and Compose namespace. The coordinator checked the launch context, handoffs and recorded shell commands. Each timed setup had a 75-minute budget. OpenTelemetry Demo stopped before dispatch.

The command records show 531 runtree CLI invocations and 69 errors across the 15 setups, including failed previews and retries. The hosting interface did not expose token counts or a complete count of tool calls. Kafbat’s second delivery time was unavailable after reconnection. Missing values remain null. All 16 final cleanup checks passed, including the inventory after preflight. Setup-time interventions and manual cleanup are documented separately in the reports.

The 11 historical Terra trials ran in Codex CLI on macOS arm64. [Round 4](007-round-4-full-catalog.md) used Gemini on a different Linux host and candidate. Neither provides a matched baseline. Host adjustments, interruptions, concurrent load and clarifications further limit comparisons. Only Excalidraw, Paperless-ngx and Qdrant are marked eligible for a future matched comparison. This sample supports individual failure diagnoses. It cannot establish a change in pass rate, cost or speed for a model or release.

### P1 · Explain a cancellation that outlasts the stop request

In [Paperless](../reports/2026-12-27_paperless-ngx_codex-cloud-gpt-6-1-terra-51932d24.md), `stop --force` returned `DEPLOYMENT_BUSY` after 10.05 seconds. The hint offered the same flag again. The pending start reported `START_CANCELLED` about six seconds later. The agent retried successfully.

[Review 002](002-first-tier-batch.md#p0--identify-starting-runs-and-provide-safe-cancellation) found that active status could advertise a starting ID that logs and stop could not resolve. This time [Qdrant](../reports/2026-12-27_qdrant_codex-cloud-gpt-6-1-terra-053a10d1.md) could read logs by ID throughout compilation, and the cancellation below reached its target. The remaining ambiguity concerns what happened after the cancellation request.

I reproduced this outside the trial timers on the same binary. A single pipe-mode shell service signalled startup with a file, kept a command readiness check false for up to 50 seconds and trapped TERM and INT. Its stop timeout was 22 seconds. After confirming the ID in active status, I waited one second and called `stop --id ID --force`. The control changed only the delay inside the trap. Times are measured from the stop request.

| Trap delay | Stop response | Pending start response | Active afterward |
|---|---|---|---:|
| 1 s | Success at 1.27 s | `START_CANCELLED` at 1.28 s | 0 |
| 14 s | `DEPLOYMENT_BUSY` at 10.07 s | `START_CANCELLED` at 14.45 s | 0 |
| 14 s, repeated | `DEPLOYMENT_BUSY` at 10.07 s | `START_CANCELLED` at 14.23 s | 0 |

[Immich](../reports/2026-12-27_immich_codex-cloud-gpt-6-1-terra-321b7f15.md) exposed a related case. An ordinary stop suggested force, the retry could no longer find the ID, and the agent manually stopped two containers before the original start returned. That ordering leaves the containers’ eventual fate unknown.

A second control separated visibility from cleanup. One pipe-mode service became ready and a dependent service waited for a file that never appeared. The first service’s `afterStop` task wrote a marker, slept, then wrote a completion marker. I stopped the pending run by ID without force. With a one-second sleep, stop succeeded and start reported cancellation at 1.19 seconds. With a 17-second sleep, both trials returned `DEPLOYMENT_BUSY` at 10.02 seconds with the force hint. Two seconds later active status was empty and `stop --id ID --force` returned `RUN_NOT_FOUND`. The start was still pending and only the first marker existed. Both completion markers eventually appeared, with `START_CANCELLED` at 17.21 and 17.49 seconds. All six control daemons stopped. The controls contribute no catalog rows.

Test both sides of the wait limit, including a slow cleanup hook. Once cancellation has been accepted, tell callers to wait for the pending start to finish and explain that cleanup may outlive the active entry. Avoid recommending a repeated force request against a disappearing ID. Keep the existing ownership checks. These controls demonstrate ambiguous feedback. The container leak identified in [Review 006](006-round-3-full-catalog.md) concerned forced worktree removal, a different operation.

### P2 · Give callers a working preset command

[Review 002](002-first-tier-batch.md#p1--direct-preset-searches-to-working-examples) recorded difficulty finding preset fields in the schema. In [Memos](../reports/2026-12-26_memos_codex-cloud-gpt-6-1-terra-70368fb7.md), [Jellyfin](../reports/2026-12-27_jellyfin_codex-cloud-gpt-6-1-terra-8840c050.md), [Mastodon](../reports/2026-12-27_mastodon_codex-cloud-gpt-6-1-terra-2b8e7b1e.md), [Polar](../reports/2026-12-27_polar_codex-cloud-gpt-6-1-terra-76cbfdf3.md), [LibreChat](../reports/2026-12-27_librechat_codex-cloud-gpt-6-1-terra-8f7d358f.md) and [Immich](../reports/2026-12-27_immich_codex-cloud-gpt-6-1-terra-321b7f15.md), agents had already defined presets when they used a positional name. In the control checkout, `start dev --dry-run` returned `INVALID_SELECTION` with advice about explicit pairs. `start -p dev --dry-run` succeeded. When a single argument exactly matches a preset, include the corrected command in the hint. Keep unknown names and explicit pairs unambiguous.

At least eight agents joined choices with commas in `inspect diff` ([Memos](../reports/2026-12-26_memos_codex-cloud-gpt-6-1-terra-70368fb7.md), [Paperless](../reports/2026-12-27_paperless-ngx_codex-cloud-gpt-6-1-terra-51932d24.md), [Mastodon](../reports/2026-12-27_mastodon_codex-cloud-gpt-6-1-terra-2b8e7b1e.md), [Ghost](../reports/2026-12-27_ghost_codex-cloud-gpt-6-1-terra-c443109e.md), [Kafbat](../reports/2026-12-27_kafbat_codex-cloud-gpt-6-1-terra-40690886.md), [Plausible](../reports/2026-12-27_plausible_codex-cloud-gpt-6-1-terra-70cef276.md), [Polar](../reports/2026-12-27_polar_codex-cloud-gpt-6-1-terra-76cbfdf3.md) and [LibreChat](../reports/2026-12-27_librechat_codex-cloud-gpt-6-1-terra-8f7d358f.md)). The existing error already explains the repair. Show a two-pair example such as `runtree inspect diff api=local --vs api=local db=local` near the first comparison example. There is no evidence here for adding another input syntax.

### P2 · Distinguish an exited runner from a failed live check

[Kafbat](../reports/2026-12-27_kafbat_codex-cloud-gpt-6-1-terra-40690886.md) and [Langfuse](../reports/2026-12-27_langfuse_codex-cloud-gpt-6-1-terra-ddf11f8b.md) both tried targeted verification after an application exited. The CLI returned `SERVICE_NOT_RUNNING`. Kafbat’s standalone frontend hit an ESLint options error. Langfuse’s web app lacked a built shared module. Those errors are distinct from the dependency denials that blocked the formal starts. Preserve the suggested targeted retry for a live runner. If the runner has exited, point to the last run’s logs and explain how to start again. Exercise both cases with the same failing HTTP check.

### Preserve the independent application checks

- [Jellyfin](../reports/2026-12-27_jellyfin_codex-cloud-gpt-6-1-terra-8840c050.md) responded on 8096 while runtree waited on 4692. Correcting restore access exposed a separate configuration mistake in the XML keys. Test the allocated listener and inspect the application's active setting before increasing a timeout.
- [Mastodon](../reports/2026-12-27_mastodon_codex-cloud-gpt-6-1-terra-2b8e7b1e.md) worked in the web-only selection. The requested full default remained absent, so the diagnostic success could not satisfy the default workflow. [Ghost](../reports/2026-12-27_ghost_codex-cloud-gpt-6-1-terra-c443109e.md) served the primary theme and Admin, then failed when Nx needed a socket under a longer linked path. Verify parent ownership and socket length on the host before a repeat.
- [Review 007](007-round-4-full-catalog.md) recorded fixed ports in Paperless. Here, browser authentication, ingestion and cross-checkout searches proved the correct proxy target and distinct stores. The linked search could not see the primary marker and vice versa. A successful homepage or a process count would have missed that distinction.
- [Plausible](../reports/2026-12-27_plausible_codex-cloud-gpt-6-1-terra-70cef276.md) passed an actual LiveView join with the test database loaded. After removing the fixture, the same configuration could not restart because the host denied the country database download. The paired checks distinguish browser behavior from setup reproducibility.
- [Qdrant](../reports/2026-12-27_qdrant_codex-cloud-gpt-6-1-terra-053a10d1.md) used dynamic HTTP and gRPC ports to pass both directions of the write and read test. Its `result.collections` check still passed with data present. Keep the protocol-level probe since a collections listing alone cannot detect crossed gRPC listeners.
- [LibreChat](../reports/2026-12-27_librechat_codex-cloud-gpt-6-1-terra-8f7d358f.md) passed authenticated access and database verification in both checkouts separately. The Docker VFS driver ran out of space creating the second application layer. The linked checkout started after the primary stopped, and removal cleaned up its live containers. This supports the teardown behavior observed in [Review 007](007-round-4-full-catalog.md) but leaves concurrent data isolation unanswered.

### P2 · Clarify how to prepare missing development inputs

In [Polar](../reports/2026-12-27_polar_codex-cloud-gpt-6-1-terra-76cbfdf3.md), the agent interpreted the one-file rule as prohibiting creation of an absent ignored file. A preview allowing missing files passed, and real starts correctly named the missing file and template. The selected services also relied on separately provisioned stores. [Koel](../reports/2026-12-26_koel_codex-cloud-gpt-6-1-terra-7fa7cbd1.md) shows that a setup can guard existing environment files and still provide an isolated local stack. The [source integrity rules](../README.md#gate-1--source-integrity-and-configuration) already allow ignored files hydrated from examples. Make that distinction explicit in future trial instructions and retain the prohibition on overwriting existing values. A repeat should check both presets with fresh storage and no production keys.

### Decisions and remaining checks

- Keep the six blocked attempts out of product comparisons. For [Kafbat](../reports/2026-12-27_kafbat_codex-cloud-gpt-6-1-terra-40690886.md), cache the exact Confluent Kafka client. For [Plausible](../reports/2026-12-27_plausible_codex-cloud-gpt-6-1-terra-70cef276.md) and [Immich](../reports/2026-12-27_immich_codex-cloud-gpt-6-1-terra-321b7f15.md), stage the complete geodata inputs and confirm the API works through the browser. For [Langfuse](../reports/2026-12-27_langfuse_codex-cloud-gpt-6-1-terra-ddf11f8b.md), check the Prisma engine and checksum as well as the object-store image before dispatch. Passing database probes alone leaves the applications untested.
- Repeat [LibreChat](../reports/2026-12-27_librechat_codex-cloud-gpt-6-1-terra-8f7d358f.md) and [OpenTelemetry Demo](../reports/2026-12-27_opentelemetry-demo_codex-cloud-preflight-28a46e91.md) on a host sized for two live container stacks. Verify storage use after image extraction, including writable layers. The OpenTelemetry preflight cannot resolve the load-generator failure or shared stack seen in [Round 4](007-round-4-full-catalog.md). Preserve independent trace lookup and Kafka consumer checks in the repeat.
- The reviewed configurations for Excalidraw, Mosquitto, Memos, Koel and Qdrant match the captured bytes and are eligible for replay under their recorded prerequisites. Paperless-ngx passed but embeds signing material, so its YAML is withheld. Fixture approval concerns the executable input. Timing eligibility depends separately on the host and setup conditions.
- Prioritize a cancellation diagnostic with tests for both late process exit and late hook completion. Follow with the preset and verification hints. Keep the current selection grammar and collect another blinded sample before considering syntax changes.
