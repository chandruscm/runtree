# Reviewing evaluation reports

The [report index](../reports/README.md#completed-evaluations-index) is the
review queue. A report is **processed** once a saved review covers it and the
row links back to that review. The recommendations may still be open. Trial
outcomes, fixture approval and comparison eligibility are independent of this
queue.

## Find new evidence

Run the [archive checker](../../crates/runtree-core/examples/check_evals/main.rs)
from the repository root:

```sh
cargo run --locked -q -p runtree-core --example check_evals -- --unprocessed
```

This prints one repository-relative path per pending report. Successful empty
output means the queue is clear. A nonzero exit indicates an archive error.
You can also find pending rows by looking for `—` under **Processed**.

Audit those reports by default. Check their evidence and redaction against the
[protocol](../README.md). Read earlier reviews to identify recurring issues.
For a recurrence, cite the original finding and describe what the new trial
adds, including any counterevidence. Keep blocked and invalid attempts visible
and apply the [comparison rules](../reports/README.md#comparing-across-commits-and-models).

## Mark reports processed

1. Save a review as `evals/reviews/NNN-short-title.md` using the next unused
   number, padded to at least three digits. Under `## Reports processed`, list
   each newly audited report once. Use one bullet per report:

   ```md
   ## Reports processed

   - [trialid](../reports/filename.md) — project, mode and outcome

   ## Findings
   ```

   Link historical comparisons and other supporting material outside this
   list. A trial belongs to one review, even when later reviews cite it.
2. Record the evidence, its limitations, proposed priorities, decisions and
   remaining questions. A review with no new findings can explain what the
   trials confirmed. Apply the report redaction rules to the review too.
3. In the same change, replace `—` in **Processed** for just those rows with
   `[Review NNN](../reviews/NNN-short-title.md)`. Leave the reports untouched.
   Add a short entry below so the next reviewer can find related work.
4. Run `cargo run --locked -q -p runtree-core --example check_evals`.
   Confirm the remaining queue matches your scope. If reviews overlap, reconcile
   them before merging. Reruns and corrections get new trial IDs and enter the
   queue independently.

The checker reads Markdown and YAML frontmatter locally. It checks report
identity, index and review links, duplicate processing, timing and rubric
totals, verification counts, replay inputs and archived configuration digests.
It never runs the commands in reports. CI runs the same check and allows
pending reports. Evidence, redaction and fixture safety still require human
or coordinator review.

## Reviews

- [Review 008 · Round 5 fresh setup on `7308047`](008-round-5-terra.md) —
  16 pinned projects, 15 Terra setups and one preflight block. Six passed,
  one was partial, three failed and six were blocked. Controlled cancellation
  tests distinguish a pending cleanup hook from a missing run.
- [Review 007 · Round 4 full 16-project catalog on `4256e91` (`v0.2.0`)](007-round-4-full-catalog.md) —
  full 16-project fresh sweep on `v0.2.0` (`12/16` formal 4/4 pass — all-time
  high, `16/16` Gate 4 clean teardown, `12/16` perfect `12/12` rubric, `12/14`
  passing `runtree ci` OSS smoke probes), verification of Round 3 P0
  `wt rm --force` orphan-container fix (`kafbat`, `librechat`, `langfuse` all
  flipped to 4/4), organic `v0.2.0` adoption (`{{ worktree.dataDir }}`,
  `{{ run.dir }}`, `afterStop`), P1 Linux `ProcessTreeSampler` per-TID RSS
  overcount, P1 fixed-port `TIME_WAIT` `PORT_IN_USE` false positive, and
  cross-reference to Debug Review 002.
- [Review 006 · Round 3 full 16-project catalog on `8e6f94a`](006-round-3-full-catalog.md) —
  full 16-project fresh sweep (13/16 passed Gates 1–3, 9/16 formal 4/4 pass;
  `-38.0%` CLI errors, `-13.4%` setup time, `11.44/12` mean rubric), empirical
  validation of Review 005 fixes (`x-*` anchors, `sharedIdentityHazard`,
  pre-`prepare` fail-fast), P0 `wt rm --force` `SIGKILL` container-orphan bug
  (5/5 controlled A/B reproductions), `5s` default `stopTimeout`, `OPTIONS`
  verify method, and cross-reference to Debug Review 001.
- [Review 005 · Round 2 full 16-project catalog on `4aad905`](005-round-2-full-catalog.md) —
  full 16-project fresh sweep (11/16 pass), matched `0f5206c` → `4aad905` deltas,
  `scope: repository` + `worktree.*` identity hazard, pre-`prepare` port checks,
  `x-*` YAML anchor & `prerequisites`/`links` schema ergonomics, and cold-compile
  verify timeouts.
- [Review 004 · Cloud Antigravity batch across all four tiers](004-cloud-antigravity-batch.md) —
  IPv6 loopback TCP readiness, redaction false positives, pre-launch port checks,
  dotenv fidelity, link origins and setup verification discipline.
- [Review 003 · Full-stack development workflows](003-full-stack-workflows.md) —
  verification ownership, preview redaction, prerequisites and browser access.
- [Review 002 · First batch across all four tiers](002-first-tier-batch.md) —
  pending starts, listener safety, Compose ownership and preset lookup.
- [Review 001 · Initial pilots](001-initial-pilots.md) — daemon connectivity,
  workflow verification, state and build isolation, documentation discovery.
