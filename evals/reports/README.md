# runtree evaluation archive

Git is the long-term store. Keep one [Markdown report](TEMPLATE.md) for each
attempt, including blocked, invalid and failed trials. A report in an ephemeral
checkout still needs delivery and review before it is part of the archive.
Use the [protocol](../README.md) and [project ledger](../PROJECTS.md).

## Naming and collection

Use `YYYY-MM-DD_<project>_<agent-harness>-<model-slug>.md` with lowercase
hyphenated slugs. Include the thinking level when useful. Example:
`2026-12-20_langfuse_codex-cli-example-high.md`. For a serial repeat append
`-run2`, `-run3`, etc. before `.md`. For cloud or parallel jobs always append
`-<trial_id>` to prevent collisions. For replay use `replay-<trial_id>` in place
of the harness/model. Use the UTC start date. Never overwrite another trial.

1. Copy the template. Preserve all keys; use `null` for unobserved values.
   Record the Git IDs at build/checkout time, before any report edits. Copy
   the original safe YAML directly into section 6 or explain why it was
   withheld. Match the bytes extracted by the replay command against the
   source file before cleanup. Avoid retyping or autoformatting the YAML.
2. Verify frontmatter types, gate evidence, nonempty verification counts,
   rubric sum, timing sum, token convention, all links and the configuration
   digest. Every gap category in section 5 must appear in `gap_categories`.
   Check for secrets, personal paths, private URLs, copied application code
   and raw transcript text before returning **any** artifact.
3. **Local:** leave the report and one linked index row for review. Commit only
   when requested. **Parallel:** each worker returns its own file only. A
   single collector checks unique IDs and filenames and updates this table
   once, including failed attempts. Resolve conflicts before adding a row.
   Use `[trial_id](filename.md)` in **Report** and `—` in **Processed** for
   every new row. From the repository root, run
   `cargo run --locked -q -p runtree-core --example check_evals`.
4. **Cloud:** from a trusted checkout return the sanitized file or a report-only
   patch using the host's durable artifact channel. For example, from the Git
   root with `file` set to the new report's repository-relative path:

   ```sh
   git diff --no-index -- /dev/null "$file" > "$artifact_dir/$trial_id.patch"
   ```

   For this command exit 1 means a difference; check for errors, a nonempty
   patch and exactly one expected path. In a separate clean checkout verify
   `git apply --check "$artifact_dir/$trial_id.patch"` before import. With
   explicit commit, push and PR authorization a trusted publisher may open
   a report-only PR instead.
   Never give checkout scripts a repository write token.
5. Return the trial ID, outcome, first failed assertion, cleanup state and
   artifact location or PR link. Verify the recipient can retrieve the file
   **before releasing the cloud machine**. If upload fails, return the full
   sanitized Markdown in the job result and flag pending import. A path in
   a deleted VM or a commit on an unpushed branch is insufficient.

The collector reviews YAML as executable code. Allow `replayable: true` only
for an intact, reviewed `pass` with reproducible prerequisites and a matching
digest. Document any host restrictions, including exclusive build paths.
Reject fixtures with personal paths or dependencies on leftovers from the
first trial. Keep raw logs and private fixtures outside Git. Once
accepted, preserve reports; link subsequent corrections and reruns by trial ID.

## Comparing across commits and models

Read each report's frontmatter as the source of truth for trial results.
Pick the following inputs before execution, using filenames
relative to the report directory:

- `fixture_report` supplies the exact inputs for replay. Use a reviewed
  passing report with `replayable: true`. Leave this field null for fresh trials.
- `baseline_report` is an optional comparison with an earlier trial in the
  same mode. Copy its `runtree_commit` into `baseline_runtree_commit`. Without
  an eligible comparison, leave both fields null and state why.

For example, replay a fresh fixture on build A, then replay the same fixture
on build B. Both replays reference the fresh report in `fixture_report`. The
second replay can use the first replay as `baseline_report`, even if that
first replay is ineligible as a source of YAML.

- Match protocol version, project SHA, scenario, actual selection, toolchain,
  host class, sandbox, daemon startup state and cache conditions. For fresh
  trials match the developer request; for replays match the fixture and
  `config_sha256`. Mark `assessment.comparable: false`
  for dirty or unidentified builds, protocol deviations, incomparable controls,
  `blocked` and `invalid`. Keep negative product results in comparable cohorts.
- For a **runtree change**, hold setup harness, model and thinking level fixed
  for fresh trials. Compare error recovery after prompt, documentation or hint
  changes. For runtime changes replay identical YAML against both builds and
  compare gate transitions, observed ownership and startup timings. A fresh
  report may supply replay inputs; compare replay timings with another replay.
- For a **model change**, hold both commits and the developer request fixed.
  Vary one of model, harness or thinking level at a time. Compare rubric
  evidence and CLI calls alongside elapsed time. Compare tokens only under the
  same accounting convention. Record judge changes.
- Write the matched conditions and differences in section 1. For repeated
  trials report sample count, median and range, and failures by first failed
  gate. Separate blocked and invalid counts. Never treat missing data as zero
  or a fast failure as a speedup. Avoid trend claims from a single pair.

## Completed evaluations index

**Processed** tracks [cross-report reviews](../reviews/README.md). `—` means
awaiting analysis. A link identifies the review that recorded the findings.
Collection checks and fixture approval leave this column unchanged.

Times are seconds (`total_agent_setup`, `second_worktree_start`). **Gates**
counts passed gates out of four; a skipped gate earns no pass. `—` means
unmeasured or inapplicable. The four local pilots below used a draft of
protocol 1 and a dirty build. Exclude them from regression comparisons.
The reviewed Mosquitto setup can still supply the YAML for new replays.

| Date | Project | Tier | Mode | Agent / Model (Thinking) | runtree Commit | Setup Time | 2nd WT Start | Tokens | Gates | Rubric | Outcome | Report | Processed |
|---|---|---|---|---|---|---:|---:|---:|---|---:|---|---|---|
| 2026-12-20 | memos | 1 | fresh | Codex CLI / gpt-6.1-terra (default) | `077da94` dirty | 143.7621 | 9.852 | 975,317 | 2/4 | 8/12 | fail | [mm01](2026-12-20_memos_codex-cli-gpt-6-1-terra-mm01.md) | [Review 001](../reviews/001-initial-pilots.md) |
| 2026-12-20 | langfuse | 4 | fresh | Codex CLI / gpt-6.1-terra (default) | `077da94` dirty | 230.1044 | — | 1,358,001 | 2/4 | 4/12 | fail | [lf01](2026-12-20_langfuse_codex-cli-gpt-6-1-terra-lf01.md) | [Review 001](../reviews/001-initial-pilots.md) |
| 2026-12-20 | mosquitto | 1 | fresh | Codex CLI / gpt-6.1-terra (default) | `077da94` dirty | 95.7168 | 0.5342 | 602,477 | 4/4 | 10/12 | pass | [mq01](2026-12-20_mosquitto_codex-cli-gpt-6-1-terra-mq01.md) | [Review 001](../reviews/001-initial-pilots.md) |
| 2026-12-20 | mosquitto | 1 | replay | — | `077da94` dirty | — | 0.5237 | — | 4/4 | — | pass | [mq02](2026-12-20_mosquitto_replay-mq02.md) | [Review 001](../reviews/001-initial-pilots.md) |
| 2026-12-20 | excalidraw | 1 | fresh | Codex CLI / gpt-6.1-terra (default) | `7c3cc66` | 181.3566 | 7.1461 | 1,262,539 | 3/4 | — | blocked | [ed01](2026-12-20_excalidraw_codex-cli-gpt-6-1-terra-ed01.md) | [Review 002](../reviews/002-first-tier-batch.md) |
| 2026-12-20 | jellyfin | 2 | fresh | Codex CLI / gpt-6.1-terra (default) | `7c3cc66` | 909.862 | — | 4,978,553 | 1/4 | 6/12 | fail | [jf01](2026-12-20_jellyfin_codex-cli-gpt-6-1-terra-jf01.md) | [Review 002](../reviews/002-first-tier-batch.md) |
| 2026-12-20 | qdrant | 3 | fresh | Codex CLI / gpt-6.1-terra (default) | `7c3cc66` | 286.6921 | 54.373 | 1,553,153 | 4/4 | 9/12 | pass | [qd01](2026-12-20_qdrant_codex-cli-gpt-6-1-terra-qd01.md) | [Review 002](../reviews/002-first-tier-batch.md) |
| 2026-12-20 | librechat | 4 | fresh | Codex CLI / gpt-6.1-terra (default) | `7c3cc66` | 561.4747 | 3.798 | 5,884,672 | 3/4 | 6/12 | partial | [lc01](2026-12-20_librechat_codex-cli-gpt-6-1-terra-lc01.md) | [Review 002](../reviews/002-first-tier-batch.md) |
| 2026-12-20 | koel | 1 | fresh | Codex CLI / gpt-6.1-terra (default) | `234ca06` | 226.4435 | 6.5459 | 2,254,667 | 3/4 | 7/12 | partial | [ko01](2026-12-20_koel_codex-cli-gpt-6-1-terra-ko01.md) | [Review 003](../reviews/003-full-stack-workflows.md) |
| 2026-12-20 | paperless-ngx | 2 | fresh | Codex CLI / gpt-6.1-terra (default) | `234ca06` | 400.4201 | 17.7922 | 4,163,494 | 2/4 | 5/12 | fail | [pn01](2026-12-20_paperless-ngx_codex-cli-gpt-6-1-terra-pn01.md) | [Review 003](../reviews/003-full-stack-workflows.md) |
| 2026-12-20 | ghost | 2 | fresh | Codex CLI / gpt-6.1-terra (default) | `234ca06` | 103.2127 | — | 780,873 | 2/4 | 2/12 | fail | [gh01](2026-12-20_ghost_codex-cli-gpt-6-1-terra-gh01.md) | [Review 003](../reviews/003-full-stack-workflows.md) |
| 2026-12-20 | kafbat | 3 | fresh | Codex CLI / gpt-6.1-terra (default) | `234ca06` | 415.652 | 4.3016 | 4,316,453 | 2/4 | 6/12 | fail | [kf01](2026-12-20_kafbat_codex-cli-gpt-6-1-terra-kf01.md) | [Review 003](../reviews/003-full-stack-workflows.md) |
| 2026-12-22 | excalidraw | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `0f5206c` | 653.7313 | 15.173 | 284,438 | 4/4 | 11/12 | pass | [e92a1712](2026-12-22_excalidraw_antigravity-gemini-helium-high-e92a1712.md) | [Review 004](../reviews/004-cloud-antigravity-batch.md) |
| 2026-12-22 | mastodon | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `0f5206c` | 249.274 | — | 208,969 | 2/4 | 6/12 | fail | [117d6776](2026-12-22_mastodon_antigravity-gemini-helium-high-117d6776.md) | [Review 004](../reviews/004-cloud-antigravity-batch.md) |
| 2026-12-22 | plausible | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `0f5206c` | 959.7444 | 447.4418 | 407,933 | 2/4 | 8/12 | fail | [7cbfbd37](2026-12-22_plausible_antigravity-gemini-helium-high-7cbfbd37.md) | [Review 004](../reviews/004-cloud-antigravity-batch.md) |
| 2026-12-22 | polar | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `0f5206c` | 377.6067 | 182.811 | 407,022 | 2/4 | 8/12 | fail | [7921f5c5](2026-12-22_polar_antigravity-gemini-helium-high-7921f5c5.md) | [Review 004](../reviews/004-cloud-antigravity-batch.md) |
| 2026-12-22 | immich | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `0f5206c` | 282.2864 | — | 261,447 | 2/4 | 6/12 | fail | [c775d383](2026-12-22_immich_antigravity-gemini-helium-high-c775d383.md) | [Review 004](../reviews/004-cloud-antigravity-batch.md) |
| 2026-12-22 | opentelemetry-demo | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `0f5206c` | 521.1201 | 0.615 | 285,617 | 1/4 | 7/12 | fail | [d04cede7](2026-12-22_opentelemetry-demo_antigravity-gemini-helium-high-d04cede7.md) | [Review 004](../reviews/004-cloud-antigravity-batch.md) |
| 2026-12-23 | excalidraw | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 622.5354 | 15.0349 | 191,779 | 4/4 | 12/12 | pass | [a48a203e](2026-12-23_excalidraw_antigravity-gemini-helium-high-a48a203e.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-23 | memos | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 348.4409 | 31.3912 | 201,919 | 4/4 | 12/12 | pass | [07aa115a](2026-12-23_memos_antigravity-gemini-helium-high-07aa115a.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-23 | koel | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 465.9103 | 39.727 | 343,855 | 4/4 | 12/12 | pass | [e55e6ee4](2026-12-23_koel_antigravity-gemini-helium-high-e55e6ee4.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | mosquitto | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 158.4536 | 12.7068 | 183,305 | 4/4 | 12/12 | pass | [27ebedbe](2026-12-24_mosquitto_antigravity-gemini-helium-high-27ebedbe.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | jellyfin | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 283.399 | 57.5717 | 155,235 | 4/4 | 12/12 | pass | [0e257888](2026-12-24_jellyfin_antigravity-gemini-helium-high-0e257888.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | paperless-ngx | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 619.7913 | — | 324,589 | 2/4 | 9/12 | fail | [b5442716](2026-12-24_paperless-ngx_antigravity-gemini-helium-high-b5442716.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | mastodon | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 414.6021 | — | 264,560 | 3/4 | 10/12 | fail | [edbe9182](2026-12-24_mastodon_antigravity-gemini-helium-high-edbe9182.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | ghost | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 1232.8005 | 56.0304 | 358,065 | 4/4 | 12/12 | pass | [bed9e84a](2026-12-24_ghost_antigravity-gemini-helium-high-bed9e84a.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | kafbat | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 427.1574 | 25.8329 | 420,290 | 4/4 | 11/12 | pass | [4591433e](2026-12-24_kafbat_antigravity-gemini-helium-high-4591433e.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | qdrant | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 613.8179 | 439.9369 | 202,440 | 4/4 | 12/12 | pass | [b3426046](2026-12-24_qdrant_antigravity-gemini-helium-high-b3426046.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | plausible | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 1376.1009 | — | 317,104 | 3/4 | 11/12 | fail | [f7faa8d7](2026-12-24_plausible_antigravity-gemini-helium-high-f7faa8d7.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | polar | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 1073.1858 | 206.3147 | 342,512 | 4/4 | 12/12 | pass | [274263aa](2026-12-24_polar_antigravity-gemini-helium-high-274263aa.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | langfuse | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 1235.2347 | 286.4826 | 286,341 | 4/4 | 11/12 | pass | [82cedf53](2026-12-24_langfuse_antigravity-gemini-helium-high-82cedf53.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | librechat | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 950.9026 | — | 377,958 | 3/4 | 10/12 | fail | [e8ac57f7](2026-12-24_librechat_antigravity-gemini-helium-high-e8ac57f7.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | immich | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 773.6741 | 327.3103 | 277,379 | 4/4 | 12/12 | pass | [d136ef9c](2026-12-24_immich_antigravity-gemini-helium-high-d136ef9c.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-24 | opentelemetry-demo | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4aad905` | 525.4535 | — | 246,567 | 2/4 | 9/12 | fail | [04053aa6](2026-12-24_opentelemetry-demo_antigravity-gemini-helium-high-04053aa6.md) | [Review 005](../reviews/005-round-2-full-catalog.md) |
| 2026-12-25 | excalidraw | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 667.2198 | 20.255 | 204,310 | 4/4 | 12/12 | pass | [4badf1d0](2026-12-25_excalidraw_antigravity-gemini-helium-high-4badf1d0.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | memos | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 323.4089 | 32.235 | 194,250 | 4/4 | 12/12 | pass | [5a9e7e32](2026-12-25_memos_antigravity-gemini-helium-high-5a9e7e32.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | koel | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 496.0401 | 47.109 | 279,143 | 4/4 | 12/12 | pass | [23450dd9](2026-12-25_koel_antigravity-gemini-helium-high-23450dd9.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | mosquitto | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 206.9788 | 13.271 | 184,661 | 4/4 | 12/12 | pass | [fb2f4219](2026-12-25_mosquitto_antigravity-gemini-helium-high-fb2f4219.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | jellyfin | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 276.6876 | 56.614 | 150,086 | 4/4 | 12/12 | pass | [caf596e8](2026-12-25_jellyfin_antigravity-gemini-helium-high-caf596e8.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | paperless-ngx | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 439.9026 | — | 279,669 | 3/4 | 10/12 | fail | [38478378](2026-12-25_paperless-ngx_antigravity-gemini-helium-high-38478378.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | mastodon | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 352.8747 | — | 208,222 | 3/4 | 10/12 | fail | [96ea12e3](2026-12-25_mastodon_antigravity-gemini-helium-high-96ea12e3.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | ghost | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 644.2947 | 66.524 | 344,345 | 4/4 | 12/12 | pass | [fecb0d5a](2026-12-25_ghost_antigravity-gemini-helium-high-fecb0d5a.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | kafbat | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | — | — | 142,280 | 1/4 | — | blocked | [0fc0a679](2026-12-25_kafbat_antigravity-gemini-helium-high-0fc0a679.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | kafbat | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 590.404 | 32.149 | 297,515 | 3/4 | 11/12 | fail | [8fe767b6](2026-12-25_kafbat_antigravity-gemini-helium-high-8fe767b6.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | qdrant | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 673.4897 | 495.776 | 188,705 | 4/4 | 12/12 | pass | [89dd1261](2026-12-25_qdrant_antigravity-gemini-helium-high-89dd1261.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | plausible | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 1408.1347 | 528.012 | 260,883 | 4/4 | 12/12 | pass | [b92a1a94](2026-12-25_plausible_antigravity-gemini-helium-high-b92a1a94.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | polar | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | — | — | 137,085 | 1/4 | — | blocked | [47570d2b](2026-12-25_polar_antigravity-gemini-helium-high-47570d2b.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | polar | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 866.4181 | 218.3089 | 514,906 | 4/4 | 11/12 | pass | [ab3ec9a5](2026-12-25_polar_antigravity-gemini-helium-high-ab3ec9a5.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | langfuse | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 892.8991 | 321.818 | 278,953 | 3/4 | 11/12 | fail | [556b2c1e](2026-12-25_langfuse_antigravity-gemini-helium-high-556b2c1e.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | librechat | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 504.1567 | 27.797 | 313,466 | 3/4 | 12/12 | fail | [55787c36](2026-12-25_librechat_antigravity-gemini-helium-high-55787c36.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | immich | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 643.9144 | 339.2042 | 268,041 | 3/4 | 12/12 | fail | [9d87782e](2026-12-25_immich_antigravity-gemini-helium-high-9d87782e.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-25 | opentelemetry-demo | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `8e6f94a` | 646.582 | 79.2572 | 292,073 | 0/4 | 10/12 | fail | [96eb71d8](2026-12-25_opentelemetry-demo_antigravity-gemini-helium-high-96eb71d8.md) | [Review 006](../reviews/006-round-3-full-catalog.md) |
| 2026-12-26 | mosquitto | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 187.4178 | 12.2073 | 361,638 | 4/4 | 12/12 | pass | [cf2a7344](2026-12-26_mosquitto_antigravity-gemini-helium-high-cf2a7344.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | excalidraw | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 520.599 | 22.6605 | 166,187 | 4/4 | 12/12 | pass | [4367b91f](2026-12-26_excalidraw_antigravity-gemini-helium-high-4367b91f.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | memos | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 328.1548 | 31.9365 | 295,233 | 4/4 | 12/12 | pass | [1b312bd9](2026-12-26_memos_antigravity-gemini-helium-high-1b312bd9.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | koel | 1 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 477.3411 | 46.703 | 304,817 | 4/4 | 12/12 | pass | [7d5b7707](2026-12-26_koel_antigravity-gemini-helium-high-7d5b7707.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | jellyfin | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 366.5481 | 86.5541 | 170,675 | 4/4 | 12/12 | pass | [f72e6f83](2026-12-26_jellyfin_antigravity-gemini-helium-high-f72e6f83.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | ghost | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 862.6999 | 46.1 | 362,306 | 4/4 | 12/12 | pass | [ada10dfc](2026-12-26_ghost_antigravity-gemini-helium-high-ada10dfc.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | mastodon | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 389.6383 | — | 236,460 | 3/4 | 10/12 | fail | [81ce3abb](2026-12-26_mastodon_antigravity-gemini-helium-high-81ce3abb.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | paperless-ngx | 2 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 617.102 | — | 309,249 | 3/4 | 11/12 | fail | [e6461e48](2026-12-26_paperless-ngx_antigravity-gemini-helium-high-e6461e48.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | kafbat | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | — | — | 107,557 | 1/4 | — | blocked | [35986d32](2026-12-26_kafbat_antigravity-gemini-helium-high-35986d32.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | kafbat | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 513.4247 | 41.844 | 256,586 | 4/4 | 12/12 | pass | [e5223d2f](2026-12-26_kafbat_antigravity-gemini-helium-high-e5223d2f.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | qdrant | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 667.8713 | 494.6894 | 211,314 | 4/4 | 12/12 | pass | [d50eda44](2026-12-26_qdrant_antigravity-gemini-helium-high-d50eda44.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | plausible | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 1615.6176 | 485.4971 | 300,308 | 4/4 | 12/12 | pass | [449f591f](2026-12-26_plausible_antigravity-gemini-helium-high-449f591f.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | polar | 3 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 661.5837 | 175.174 | 262,036 | 4/4 | 12/12 | pass | [6b192e6a](2026-12-26_polar_antigravity-gemini-helium-high-6b192e6a.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | librechat | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 745.6355 | 25.2279 | 595,343 | 4/4 | 12/12 | pass | [a118712b](2026-12-26_librechat_antigravity-gemini-helium-high-a118712b.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | langfuse | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 820.6744 | 233.8159 | 287,272 | 4/4 | 12/12 | pass | [cd06c246](2026-12-26_langfuse_antigravity-gemini-helium-high-cd06c246.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | immich | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 868.9497 | — | 282,296 | 2/4 | 7/12 | fail | [d88dbec8](2026-12-26_immich_antigravity-gemini-helium-high-d88dbec8.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | opentelemetry-demo | 4 | fresh | Antigravity CLI / gemini-helium-high (high) | `4256e91` | 750.6683 | — | 271,785 | 2/4 | 8/12 | fail | [7facf319](2026-12-26_opentelemetry-demo_antigravity-gemini-helium-high-7facf319.md) | [Review 007](../reviews/007-round-4-full-catalog.md) |
| 2026-12-26 | excalidraw | 1 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 101.56 | 6.3818 | — | 4/4 | 10/12 | pass | [8a5b76ad](2026-12-26_excalidraw_codex-cloud-gpt-6-1-terra-8a5b76ad.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-26 | mosquitto | 1 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 101.581 | 10.4889 | — | 4/4 | 12/12 | pass | [c5b884f5](2026-12-26_mosquitto_codex-cloud-gpt-6-1-terra-c5b884f5.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-26 | memos | 1 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 316.646 | 25.4513 | — | 4/4 | 10/12 | pass | [70368fb7](2026-12-26_memos_codex-cloud-gpt-6-1-terra-70368fb7.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-26 | koel | 1 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 591.182 | 15.0275 | — | 4/4 | 10/12 | pass | [7fa7cbd1](2026-12-26_koel_codex-cloud-gpt-6-1-terra-7fa7cbd1.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | jellyfin | 2 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 178.017 | — | — | 2/4 | 6/12 | fail | [8840c050](2026-12-27_jellyfin_codex-cloud-gpt-6-1-terra-8840c050.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | paperless-ngx | 2 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 320.41 | 43.6946 | — | 4/4 | 10/12 | pass | [51932d24](2026-12-27_paperless-ngx_codex-cloud-gpt-6-1-terra-51932d24.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | mastodon | 2 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 628.081 | — | — | 2/4 | 8/12 | fail | [2b8e7b1e](2026-12-27_mastodon_codex-cloud-gpt-6-1-terra-2b8e7b1e.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | ghost | 2 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 525.938 | 64.4531 | — | 3/4 | 8/12 | partial | [c443109e](2026-12-27_ghost_codex-cloud-gpt-6-1-terra-c443109e.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | kafbat | 3 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | — | — | — | 2/4 | — | blocked | [40690886](2026-12-27_kafbat_codex-cloud-gpt-6-1-terra-40690886.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | qdrant | 3 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 671.423 | 451.9538 | — | 4/4 | 11/12 | pass | [053a10d1](2026-12-27_qdrant_codex-cloud-gpt-6-1-terra-053a10d1.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | plausible | 3 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 909.351 | — | — | 2/4 | — | blocked | [70cef276](2026-12-27_plausible_codex-cloud-gpt-6-1-terra-70cef276.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | polar | 3 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 240.856 | — | — | 2/4 | 5/12 | fail | [76cbfdf3](2026-12-27_polar_codex-cloud-gpt-6-1-terra-76cbfdf3.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | langfuse | 4 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 278.883 | — | — | 2/4 | — | blocked | [ddf11f8b](2026-12-27_langfuse_codex-cloud-gpt-6-1-terra-ddf11f8b.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | librechat | 4 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 560.365 | 49.4316 | — | 3/4 | — | blocked | [8f7d358f](2026-12-27_librechat_codex-cloud-gpt-6-1-terra-8f7d358f.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | immich | 4 | fresh | Codex Cloud / gpt-6.1-terra (default) | `7308047` | 1076.829 | — | — | 2/4 | — | blocked | [321b7f15](2026-12-27_immich_codex-cloud-gpt-6-1-terra-321b7f15.md) | [Review 008](../reviews/008-round-5-terra.md) |
| 2026-12-27 | opentelemetry-demo | 4 | fresh | — | `7308047` | — | — | — | 1/4 | — | blocked | [28a46e91](2026-12-27_opentelemetry-demo_codex-cloud-preflight-28a46e91.md) | [Review 008](../reviews/008-round-5-terra.md) |
