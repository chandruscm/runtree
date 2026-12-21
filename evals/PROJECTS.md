# Runtree OSS benchmark: 16 projects

**Coordinator reference.** Follow the [protocol](README.md). In a fresh trial,
only the quoted Turn 2 request goes to the Setup Agent, after its first response.
The design questions below are for judging. Accept any sound solution supported
by the checkout. The four tiers describe different kinds of work, not a score.

## Coverage and revision ledger

| Tier | Project | Technology and capability to investigate | Docker for the listed workflow |
|---|---|---|---|
| 1 | [excalidraw](#excalidraw) | React, Vite, pnpm workspaces; frontend only | No |
| 1 | [memos](#memos) | Go, Connect RPC, SQLite; storage selection | Optional for Postgres |
| 1 | [koel](#koel) | PHP, Laravel, Composer, Vue; HMR and bootstrap | Optional for SQL servers |
| 1 | [mosquitto](#mosquitto) | C, CMake, MQTT; non-HTTP broker | No |
| 2 | [jellyfin](#jellyfin) | C#, ASP.NET Core, FFmpeg; private runtime directories | No |
| 2 | [paperless-ngx](#paperless-ngx) | Django, Celery, Angular, OCR; file ingestion | Optional with native broker |
| 2 | [mastodon](#mastodon) | Rails, Sidekiq, Node streaming; multiple workers | Yes |
| 2 | [ghost](#ghost) | Node, Nx, MySQL, Git submodules; nested overrides | Yes |
| 3 | [kafbat](#kafbat) | Java, Spring Boot, Kafka; broker discovery | Yes |
| 3 | [qdrant](#qdrant) | Rust, vectors, REST and gRPC; named ports | Optional for container variant |
| 3 | [plausible](#plausible) | Elixir/OTP, Phoenix, ClickHouse; LiveView | Yes |
| 3 | [polar](#polar) | FastAPI, Next.js, Dramatiq, S3; mutual origins | Yes |
| 4 | [langfuse](#langfuse) | Next.js, BullMQ, Prisma; four backing stores | Yes |
| 4 | [librechat](#librechat) | MongoDB, Meilisearch; Compose naming and mounts | Yes |
| 4 | [immich](#immich) | NestJS, SvelteKit, Python ML; optional providers | Yes |
| 4 | [opentelemetry-demo](#opentelemetry-demo) | Containerized microservices, traces, metrics; Compose overlays | Yes |

These pins were resolved from upstream Git on 2026-12-20.
Each link identifies the repository and the complete checkout SHA. A reviewed
passing report with replayable YAML can serve as a fixture. Use that report's
SHA for replay even after this ledger changes. For `latest`,
record the actual HEAD and any changed requirements before timing. Change a pin
in a separate review with the old/new SHA, reason, oracle check and report link.
Keep old reports immutable. Check component licenses at the tested SHA.

The [Mosquitto fixture](reports/2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md)
has a [successful replay](reports/2026-12-20_mosquitto_replay-mq02.md).
The [Memos](reports/2026-12-20_memos_codex-cli-gpt-6-1-terra-mm01.md) and
[Langfuse](reports/2026-12-20_langfuse_codex-cli-gpt-6-1-terra-lf01.md)
pilots failed Gate 2. See the [report index](reports/README.md#completed-evaluations-index)
for current coverage and [reviews](reviews/README.md) for replay decisions.

| Project | Pinned commit |
|---|---|
| excalidraw | [9743fa54f920249a594305c9306e8204b6dbeaf7](https://github.com/excalidraw/excalidraw/tree/9743fa54f920249a594305c9306e8204b6dbeaf7) |
| memos | [3f0390d2f876fa0fb08e70809b42e5151d422dfd](https://github.com/usememos/memos/tree/3f0390d2f876fa0fb08e70809b42e5151d422dfd) |
| koel | [daaaeb3ae088d6ef664e6a2b3578f6126983e8da](https://github.com/koel/koel/tree/daaaeb3ae088d6ef664e6a2b3578f6126983e8da) |
| mosquitto | [bc585281971cd97e7830655b57c2af93c8de4a03](https://github.com/eclipse-mosquitto/mosquitto/tree/bc585281971cd97e7830655b57c2af93c8de4a03) |
| jellyfin | [c8635f98cac37ff11f35db4792d554e54716acd2](https://github.com/jellyfin/jellyfin/tree/c8635f98cac37ff11f35db4792d554e54716acd2) |
| paperless-ngx | [75ae37b0a07869634a825215d8011a1c06799fd5](https://github.com/paperless-ngx/paperless-ngx/tree/75ae37b0a07869634a825215d8011a1c06799fd5) |
| mastodon | [404178eb7d9a31ea55464c1811dff2eb26fcafe5](https://github.com/mastodon/mastodon/tree/404178eb7d9a31ea55464c1811dff2eb26fcafe5) |
| ghost | [76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3](https://github.com/TryGhost/Ghost/tree/76f6a366ac67fa2c9809d1c3dd2f63020d5c52b3) |
| kafbat | [8682d6d0d16cfdc7b0d94c4b44923e7866a24074](https://github.com/kafbat/kafka-ui/tree/8682d6d0d16cfdc7b0d94c4b44923e7866a24074) |
| qdrant | [f3b7a4fba9f7876d436d11018c106e1f2f14e926](https://github.com/qdrant/qdrant/tree/f3b7a4fba9f7876d436d11018c106e1f2f14e926) |
| plausible | [5b515a28f137fd97d8dc7b3f3501f80e95645082](https://github.com/plausible/analytics/tree/5b515a28f137fd97d8dc7b3f3501f80e95645082) |
| polar | [ed009e8e55a9773e278a2a80f506f8c39dbdc8b3](https://github.com/polarsource/polar/tree/ed009e8e55a9773e278a2a80f506f8c39dbdc8b3) |
| langfuse | [8c2cdc7bff426524d636f3081d38ab3bcb3bf10a](https://github.com/langfuse/langfuse/tree/8c2cdc7bff426524d636f3081d38ab3bcb3bf10a) |
| librechat | [f445c04b73675af84b80c66b4fa9c62a919620a8](https://github.com/LibreChat-AI/LibreChat/tree/f445c04b73675af84b80c66b4fa9c62a919620a8) |
| immich | [5b14411764a781db201da9f6ae9752f7809ae50e](https://github.com/immich-app/immich/tree/5b14411764a781db201da9f6ae9752f7809ae50e) |
| opentelemetry-demo | [64e6e8d48ea10d91f2e221d62b727f0c74440ef8](https://github.com/open-telemetry/opentelemetry-demo/tree/64e6e8d48ea10d91f2e221d62b727f0c74440ef8) |

**Independent oracles:** perform every listed assertion on the primary alone,
then repeat against both active checkouts. Use observed URLs, ports and native
clients. For stateful probes use a fresh, distinct marker per invocation, verify
its absence in the other checkout and remove the test data. Restrict writes to
trial-owned resources. Confirm methods and payloads at the pin; document any
equivalent probe before running. A weaker substitute cannot pass the same trial.

## Tier 1 — Everyday development and lightweight applications

### excalidraw

[excalidraw/excalidraw](https://github.com/excalidraw/excalidraw) · MIT.
React/TypeScript editor in a pnpm workspace. **Prerequisites:** Node, the
pinned pnpm, a browser for the editor check. Local editing needs no collaboration server.

**What to investigate:** `dir`, `prepare`, route port injection and Vite HMR.
Does the agent keep a standalone UI simple? Check whether the package start
command repeats installs and whether a second Vite server silently picks a new port.

**Turn 2**

> Add an `editor` preset as `defaultPreset` for local drawing without a collaboration backend. Verify `runtree start`.

**Oracle:** load the live editor in a clean browser context, draw a rectangle
and check that selecting it exposes shape controls. Confirm scripts and the HMR
socket use the same checkout. Avoid sharing browser storage between checkouts.

### memos

[usememos/memos](https://github.com/usememos/memos) · MIT.
Go HTTP/Connect RPC API and React/Vite SPA in `web/`. **Prerequisites:** Go
matching `go.mod`, Node and pnpm from `web/package.json`; SQLite for `lite`,
optional Docker/PostgreSQL for `pg`.

**What to investigate:** storage environments, `--port {{ port }}`, peer origins
and worktree data paths. A working direct Go endpoint can hide a misrouted
frontend. Check that the SQLite files resolve to separate paths.

**Turn 2**

> Make `lite` the `defaultPreset` for the working web UI and API with SQLite. If you modeled local Postgres, add `pg` for the same workflow with Postgres. Otherwise add `dev` for the full stack with frontend hot reload. Verify `runtree start` and the second preset.

**Oracle:** require a JSON profile with nonempty server version metadata from
`/api/instance/profile` and a working UI on the default workflow. Check that
the HTML loads the app bundle; the unbuilt embedded placeholder also returns
200. Inspect the UI's actual profile request or repeat it through the Vite
proxy to verify the matching API. Compare the SQLite file identities.

### koel

[koel/koel](https://github.com/koel/koel) · MIT.
Laravel with Vue 3/Vite and SQLite or a SQL server. **Prerequisites:** PHP and
extensions per `composer.json`, Composer, Node, pnpm, optional Docker.
Check the current development entry point: `pnpm dev` only prints a migration
notice at this pin.

**What to investigate:** `wt setup --from-example`, conditional setup and
migrations with `check:`, `APP_URL` and HMR origins. Check key generation
preserves existing secrets and Laravel's `public/hot` tracks each dev server.

**Turn 2**

> Add a `local` preset running the Laravel server, Vite dev server, and local database, set it as `defaultPreset`, and confirm `runtree start` passes.

**Oracle:** fetch the Laravel root (200 HTML), match its asset references to
the live Vite origin, load an asset and check `/api/ping` for the documented
success response.

### mosquitto

[eclipse-mosquitto/mosquitto](https://github.com/eclipse-mosquitto/mosquitto) ·
EPL-2.0 OR BSD-3-Clause. Native MQTT broker and command-line clients.
**Prerequisites:** C compiler, CMake 3.24+ or Make on Linux, cJSON, other selected libraries
and `mosquitto_pub` / `mosquitto_sub` (can be built from source).

**What to investigate:** `prepare`, named TCP `ports`, TCP readiness and
command verification with no HTTP route. Check bind addresses, generated
configuration, retained messages and cleanup of long-running subscribers.

**Turn 2**

> Make `broker` the `defaultPreset` for local MQTT development. Verify `runtree start` and show how to publish and subscribe.

**Oracle:** connect a subscriber to the observed loopback listener. Wait for
subscription acknowledgement, publish a unique payload on a trial topic and
require exact delivery within a bounded wait. Use the same topic on both
brokers to detect cross-delivery. Close subscribers even on timeout.

## Tier 2 — Full-stack applications and background processing

### jellyfin

[jellyfin/jellyfin](https://github.com/jellyfin/jellyfin) · GPL-2.0 family.
ASP.NET Core media server with SQLite and FFmpeg. **Prerequisites:** .NET SDK
per checkout, Jellyfin-compatible FFmpeg. API-only development can use
`--nowebclient` without a separate `jellyfin-web` build.

**What to investigate:** `prepare` vs `ready.timeout`, per-run data,
configuration and cache directories, and child process shutdown. Check
listener configuration and discovery traffic without using personal media.

**Turn 2**

> Add a `server` preset as `defaultPreset` for backend development without the web client. Start it and verify the API.

**Oracle:** require healthy `/health` and a valid Jellyfin product name,
version and server ID at `/System/Info/Public`. Compare server IDs across
checkouts and check for surviving trial-owned .NET/FFmpeg processes after stop.

### paperless-ngx

[paperless-ngx/paperless-ngx](https://github.com/paperless-ngx/paperless-ngx) ·
GPL-3.0 family. Django, Celery, directory consumer, OCR and Angular.
**Prerequisites:** Python/uv, Node/pnpm, SQLite, Redis-compatible broker
(native or Docker), document processing libraries and Tesseract per development docs.

**What to investigate:** `beforeStart` migrations, independent workers,
`env` paths, broker prefixes and `verify` on asynchronous work. Look for
one consumer processing another checkout's files or migrations on every start.

**Turn 2**

> Make `ingest` the `defaultPreset` for the UI, API, worker, broker and document consumer. Verify `runtree start` and explain where to drop a local document.

**Oracle:** load Angular and the API. Drop a synthetic supported document with
a unique title into the trial consumption directory. Using a disposable local
account, poll the documents API to a deadline for the indexed document and its
expected text. Check the worker and consumer remain running.

### mastodon

[mastodon/mastodon](https://github.com/mastodon/mastodon) · AGPL-3.0 family.
Rails/Puma, Sidekiq, Node streaming and Vite. **Prerequisites:** Ruby/Bundler,
Node/Yarn, native media dependencies, Docker with PostgreSQL and Redis.

**What to investigate:** independent `Procfile.dev` processes, shared
infrastructure, `{{ worktree.dbSlug }}`, queue namespaces, proxy Host and
WebSocket handling. Keep federation and outbound mail off for the trial.

**Turn 2**

> Add a `full` preset as `defaultPreset` for local web, assets, jobs and streaming, plus `web-only` for UI edits without the background worker. Verify the default.

**Oracle:** check `/health`, public instance metadata at `/api/v2/instance`,
the streaming server's `/api/v1/streaming/health` and a rendered page with
working assets. Confirm Sidekiq registers with the intended Redis namespace.

### ghost

[TryGhost/Ghost](https://github.com/TryGhost/Ghost) · MIT.
Node.js core, Admin, Portal and Comments in a pnpm/Nx monorepo with Git
submodules. **Prerequisites:** Node, pnpm, Git access to theme submodules,
Docker with MySQL 8 and Redis as required by the pin.

**What to investigate:** MySQL readiness, `links`, checked submodule
initialization and `nconf` overrides (`server__port`, `database__connection__database`,
`url`). Check `git submodule status` in the new checkout before applying repairs.

**Turn 2**

> Add a `dev` preset running Ghost core, Admin, and MySQL as `defaultPreset`.

**Oracle:** fetch `/` (200, rendered theme) and `/ghost/` (200, Admin shell).
Use MySQL schema or connection metadata to establish which database each
application actually uses.

## Tier 3 — Specialized infrastructure and distributed systems

### kafbat

[kafbat/kafka-ui](https://github.com/kafbat/kafka-ui) · Apache-2.0.
Spring Boot API and React/Vite dashboard for Kafka. **Prerequisites:** JDK per
Gradle toolchain, Gradle wrapper, Node 22 and pnpm 10 per `frontend/`, Docker
with a local Kafka broker and a Kafka client.

**What to investigate:** `envJson` / `envJsonPatch` for Spring configuration,
named TCP listeners, broker readiness and cross-network addresses. A successful
bootstrap connection can still yield unreachable advertised listeners.

**Turn 2**

> Add a `dev` preset as `defaultPreset` with the dashboard, API and a local broker. Verify that I can inspect a topic.

**Oracle:** create a trial topic using an independent Kafka client and publish
a marker. Require `/actuator/health` to report `UP`, then use the dashboard
to find the correct cluster, topic and message. Check the reported broker
addresses from the application side.

### qdrant

[qdrant/qdrant](https://github.com/qdrant/qdrant) · Apache-2.0.
Rust vector search server with HTTP, gRPC and local storage.
**Prerequisites:** Cargo, Rust, protoc, native dependencies per development
docs, gRPC client with the pinned protocol definitions; Docker for the optional variant.

**What to investigate:** `prepare` cold builds, `ready.timeout`, HTTP `route`
plus `ports: { grpc: auto }`, private storage and snapshot paths. Compare native
and container variants only in explicitly separate trials.

**Turn 2**

> Add `local` as the `defaultPreset` for a single-node server with REST and gRPC. Start it and show both addresses.

**Oracle:** require `/readyz` success, create a tiny two-dimensional collection,
upsert a tagged point via REST with acknowledgement and retrieve it via gRPC.
Use the same collection name with different data across checkouts.

### plausible

[plausible/analytics](https://github.com/plausible/analytics) · AGPL-3.0 core.
Phoenix LiveView, Ecto, ClickHouse events and Node assets. **Prerequisites:**
Elixir/OTP, Mix, Node, npm, Docker with PostgreSQL and ClickHouse.

**What to investigate:** checked Mix and Ecto setup, both schemas,
`SECRET_KEY_BASE` handling, `{{ hostname }}` and `{{ origin }}`. Check
WebSocket Origin forwarding against Phoenix's configured host and base URL.

**Turn 2**

> Create a `local` preset as `defaultPreset` and verify the Phoenix app and LiveView endpoints work.

**Oracle:** require `/api/system/health/ready` to confirm both stores, then
load `/register` or `/login`. Observe a successful `/live/websocket` upgrade
and working LiveView session using the page's actual origin and cookies.

### polar

[polarsource/polar](https://github.com/polarsource/polar) · Apache-2.0.
FastAPI in `server/`, Dramatiq and a Next.js client. **Prerequisites:**
Python/uv, Node/pnpm, Docker with PostgreSQL, Redis and MinIO.

**What to investigate:** CoW `worktree.clone` of relocatable dependencies,
`afterReady` bucket creation, `routing.shareCookies` and mutual origins.
Check CORS, absolute paths in virtual environments and optional Stripe/GitHub
prerequisites. Never use production credentials.

**Turn 2**

> Add a `dev` preset with all local services including the worker as `defaultPreset`, plus an `api` preset for backend-only work.

**Oracle:** check FastAPI `/healthz` for database and Redis access. Fetch
Next.js `/` (200) and inspect a browser request or public client configuration
to confirm the API target and allowed frontend origin agree.

## Tier 4 — Complex applications and container orchestration

### langfuse

[langfuse/langfuse](https://github.com/langfuse/langfuse) · MIT core; separate
enterprise terms. Next.js, Express/BullMQ and shared Prisma/TS packages in
a pnpm/Turborepo workspace. **Prerequisites:** Node and pnpm per the root
manifest, Docker with PostgreSQL, ClickHouse, Redis and MinIO.

**What to investigate:** `dependsOn`, dual `beforeStart` migrations,
`exports` and shared connection inputs. Audit `docker-compose.dev.yml` for
explicit container, network and volume names. Keep optional socket-mounting
profiles off. Check whether a restart resets existing data or repeats migrations.

**Turn 2**

> Add a `dev` preset running web, worker, and all four local backing stores as `defaultPreset`.

**Oracle:** require healthy JSON at `/api/public/health?failIfDatabaseUnavailable=true`
and a 200 sign-in page at `/auth/sign-in`. Confirm the worker remains live,
query both SQL stores independently, ping Redis and check the trial S3 bucket.
Record logical data/queue isolation even when infrastructure is shared.

### librechat

[LibreChat-AI/LibreChat](https://github.com/LibreChat-AI/LibreChat) · MIT core.
Node/React chat application, MongoDB and Meilisearch. **Prerequisites:** Docker
Compose, application images or the pinned Node toolchain, local signing material.
Leave RAG, paid providers and external tools out of the base trial.

**What to investigate:** Compose application and datastore ownership,
`prerequisites`, `envFiles`, bind mounts and published ports. Check all fixed
`container_name` entries, including optional services. A project prefix alone
cannot disambiguate them. Verify the app image corresponds to the tested code.

**Turn 2**

> Make `local` the `defaultPreset` for the containerized app with MongoDB and search. Verify startup and local login without a paid inference key.

**Oracle:** check `/health`, `/api/config` JSON and the login page, then use a
disposable local account to establish a session. Probe Meilisearch health and
confirm trial account storage in the matching MongoDB instance. Send no prompts
to external models.

### immich

[immich-app/immich](https://github.com/immich-app/immich) · AGPL-3.0.
NestJS API/jobs, Python ML, SvelteKit and generated OpenAPI SDK.
**Prerequisites:** Node and pinned package manager, Python/uv for native ML,
Docker with the required vector-enabled Postgres, Redis-compatible cache and
optional CPU ML image.

**What to investigate:** `tasks` with `watch` for SDK generation, optional
ML selection, upload paths using `{{ run.id }}` or the worktree directory,
extension availability and generated tracked files. Use synthetic media only.

**Turn 2**

> Create a `dev` preset running server, web, database, redis, and ML locally (or containerized ML if safer) as `defaultPreset`, and a `no-ml` preset when I don't need machine learning.

**Oracle:** require `{"res":"pong"}` at `/api/server/ping`, valid fields at
`/api/server/version` and a 200 UI using that API. Probe the selected ML
service's documented health endpoint in `dev`. Check the upload roots differ.

### opentelemetry-demo

[open-telemetry/opentelemetry-demo](https://github.com/open-telemetry/opentelemetry-demo)
· Apache-2.0. Astronomy Shop is a reference application with polyglot services,
an HTTP proxy, RPC, Valkey and OpenTelemetry Collector. **Prerequisites:**
Docker Compose, Make and enough resources for two copies of the chosen overlays.
Check availability of all images on the host architecture before timing.

**What to investigate:** Compose builds, profiles, networking and cleanup;
`ready`, `verify` and `links` across several listeners. Inspect fixed names,
mounted paths and image tags. Track each overlay and distinguish local services
from containers supervised as one Compose command.

**Turn 2**

> Set `shop` as `defaultPreset` for the containerized storefront with local tracing. Add `full` for the Kafka-backed services as well. Verify the shop and show how to find a trace.

**Oracle:** load the storefront through its proxy, request a product with a
fresh trace identifier and find the corresponding frontend and downstream
spans in the local tracing backend. Verify Kafka-backed consumers when testing
`full`. Record trace IDs privately and report only the observed service chain.

## Reserve projects

Use focused follow-ups for [Docmost](https://github.com/docmost/docmost)
(collaborative editing), [Maybe](https://github.com/maybe-finance/maybe)
(archived Procfile baseline), [Hatchet](https://github.com/hatchet-dev/hatchet)
(gRPC/TLS), [Windmill](https://github.com/windmill-labs/windmill) (SQLx),
[Tolgee](https://github.com/tolgee/tolgee-platform) (Kotlin),
[Twenty](https://github.com/twentyhq/twenty) (GraphQL generation),
[Outline](https://github.com/outline/outline) (source-available, OAuth) and
[Lemmy](https://github.com/lemmyNet/lemmy) (HJSON). Define the revision,
developer request and independent checks before timing a reserve project.
