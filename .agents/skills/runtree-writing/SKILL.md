---
name: runtree-writing
description: Use when adding, editing or reviewing runtree prompts, CLI help and output, TUI labels, diagnostics, documentation or generated guides.
---

# Write for someone new to runtree

Assume the reader knows their project and Git. Start with what they want to do.
Read the code that handles the action first. Check what it reads, writes, runs
and skips, including when a file already exists or a check fails.

## Write the interaction

- Ask one question per decision. Skip questions the user has already answered.
  Start with the question and label each action with a short verb phrase.
- Explain the outcome in one short sentence, occasionally two. Say whether
  runtree will copy a prompt, create a file, check the project or start services.
  Put paths on separate lines immediately below the corresponding description.
- Use the actual filename, including `.yml`. Distinguish **this project's
  `runtree.yaml`**, **your personal `runtree.local.yaml`**, **the main checkout's
  `runtree.yaml`** and **this worktree's `runtree.yaml`**. Use **the current
  runtree configuration** for settings considered together.
- Describe only the steps that apply. A linked worktree may bring over files
  from the main checkout. On the main checkout, mention missing `.env` files
  only if templates exist. If only checks apply, say “Check this project for
  setup issues.”
- Name the target of an overwrite or launch. Show why confirmation is required.
  Keep the safe default and a clear way to cancel. Collapse completed choices
  into short summaries like `Preset › dev`.
- Report observed results. Distinguish previews, skipped work and completed
  actions. Include a useful next step. For errors, name the affected item,
  explain what went wrong and give a specific way to recover.

## Example: replacing a project file

```text
   ○ Replace runtree.yaml
     Overwrite the existing runtree.yaml with a starter template.
     ./runtree.yaml

◆  Overwrite this project's runtree.yaml?
   ./runtree.yaml

   ○ Yes
   ● No
```

Use the shared vertical menu and confirmation controls. Keep the question,
file paths and keyboard hints readable when text wraps. Use **No** by default
for overwrites and actions that require permission. Keep the filename in the
completed action, for example `Action › Replace runtree.yaml`.

## Choose familiar words

| Instead of | Write |
| --- | --- |
| Bootstrap now / hydrate worktree | Set up this worktree |
| Copy an onboarding prompt | Copy a prompt to help you run this project locally. |
| Compose services | Choose services |
| Launch waves | Startup order |
| Protected | Requires confirmation |
| Missing context bindings | Choose a service that provides `tier`. |
| Incomplete selection | `app` needs `db`. Choose an environment for `db`. |

Use the real service names in messages. Keep technical terms when explaining
the corresponding settings. Always spell runtree in lowercase. Preserve exact
identifiers, flags, shell quoting, redaction and JSON contracts. In agent
instructions, keep authorization limits explicit and examples technology-neutral.

## Review before finishing

1. Read the sequence from first question to final result. Can a new user tell
   which checkout and files will change, and what pressing Enter will do?
2. Compare CLI and TUI wording, help, README, offline docs, prompts and generated
   guides. Keep personal settings out of shared guides.
3. Exercise affected branches, including empty states, errors and cancellation.
   For interactive changes, check a narrow terminal, long paths and Unicode
   in a real PTY. Follow [repository verification](../../../AGENTS.md#verification).
