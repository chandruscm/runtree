# Reviewing evaluation reports

The [report index](../reports/README.md#completed-evaluations-index) is the
review queue. A report is **processed** once a saved review covers it and the
row links back to that review. The recommendations may still be open. Trial
outcomes, fixture approval and comparison eligibility are independent of this
queue.

## Find new evidence

Find pending rows by looking for `—` under **Processed**.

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
4. Confirm the remaining queue matches your scope. If reviews overlap, reconcile
   them before merging. Reruns and corrections get new trial IDs and enter the
   queue independently.

## Reviews

No reviews recorded yet.
