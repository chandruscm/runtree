---
name: runtree-ux
description: Use when adding, changing or reviewing runtree interactive flows, keyboard controls, terminal rendering, prompts, CLI help and output, TUI labels, diagnostics, documentation or generated guides.
---

# Design terminal interactions and write for someone new to runtree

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

## Navigation

- Use ↑/↓ or j/k to move and Enter to choose. Keep Tab for compatible
  environments. Let Page Up and Page Down reveal content that doesn't fit.
- Esc goes back one question, or quits at the first question the user saw.
  Ctrl+C quits the whole sequence. In a workspace dialog this returns to the
  workspace. Reserve q for quitting the main workspace. Allow q in text fields.
  Forward input to an active service terminal, including Ctrl+C.
- Restore the previous focus and editable choices. Remove obsolete summaries
  and recompute dependent choices when an earlier answer changes. Reset
  destructive confirmations to No. Treat a deliberate No separately from Esc.
- Finish collecting decisions before writing files or starting processes.
  Explain when both answers cause a write. Keep completed actions, including
  saved presets, intact when the user leaves a later step.

## Examples

Use ● and ○ for one choice. Show paths on separate lines:

```text
◆  Where should runtree save your settings?

   ● Repository (recommended)
     Create runtree.yaml in your repo for version control.
     ./runtree.yaml

   ○ Personal
     Use runtree without adding runtree.yaml to your repo.
     ~/.runtree/projects/example/runtree.local.yaml

   ↑/↓ move · Enter select · Esc quit
```

In an editable list, › shows where Enter acts. Show each value independently:

```text
✓  Preset › Custom

◆  Which services would you like to start?

   › app          local
     database     hosted
     worker       Not selected

     Start services
     Save as personal preset

   ↑/↓ move · Enter select · Esc back · Ctrl+C quit
```

```text
◆  What would you like to name this personal preset?
     Reuse these choices across this project's worktrees.
   Name: qa▏

   Enter save · Esc back · Ctrl+C quit
```

For a replacement, name the affected file in the option and confirmation:

```text
   ○ Replace runtree.yaml
     Overwrite the existing runtree.yaml with a starter template.
     ./runtree.yaml

◆  Overwrite this project's runtree.yaml?
   ./runtree.yaml

   ○ Yes
   ● No

   ↑/↓ move · Enter confirm · Esc back · Ctrl+C quit
```

Use the shared vertical menu and confirmation controls. Keep the question,
file paths and keyboard hints readable when text wraps. Use **No** by default
for overwrites and actions that require permission. Keep the filename in the
completed action, for example `Action › Replace runtree.yaml`.

Show only choices that still apply. Report the write after it succeeds:

```text
✓  Configuration › Personal
✓  Personal settings › Merge
✓  Copy setup prompt › No
✓  Created ~/.runtree/projects/example/runtree.local.yaml
Edit runtree.local.yaml, then run `runtree start -i`.
```

## Terminal rendering

- Share `runtree-tui/src/menu.rs` between inline CLI prompts and workspace
  dialogs. Keep rendering separate from navigation, validation and operations.
  Keep blocking work off the render loop. Use ◆ for questions, ✓ for completed
  steps, ⚠ for warnings and ✖ for cancellations or failures.
- Design for 80×24 and check compact layouts at 40×12. Measure display cells
  and wrap at grapheme boundaries. Preserve paths, command arguments and
  identifiers. Keep focus and keys visible, pin the question when possible,
  indicate hidden content and let users scroll. Give resize guidance when
  space runs out. Redraw cleanly after resize and Back.
- Keep keyboard controls usable without a mouse. Use shape and text as well
  as color. Respect `NO_COLOR`, light and dark backgrounds and limited fonts.
  Provide ASCII alternatives for UI symbols while preserving user content.
  Avoid animation and requirements for special fonts or true color.
- Check the actual input and rendering streams. On limited terminals use simple
  numbered prompts or show an explicit command. Keep JSON stdout clean and
  preserve non-interactive behavior in scripts and pipes.
- Use `menu::TERMINAL` for capabilities. Check `RUNTREE_ASCII=1` and
  `NO_COLOR=1` independently. With `TERM=dumb`, use numbered choices for
  simple questions. Point to explicit selections for `start -i` and to
  `runtree status` for the workspace. Keep raw terminal controls out of the
  numbered prompts.
- In the CLI, keep reversible questions in `prompts::Flow`. Back can revisit
  earlier questions, so keep writes, clipboard access and launches outside
  the decision loop. In a workspace dialog, retain the editor or picker until
  the confirmation is resolved.
- Restore the cursor, terminal mode, mouse capture and alternate screen on
  success, quit and error. Verify cleanup on partial initialization failures.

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
   In a real PTY test repeated Back, first-step Esc, Ctrl+C at each step, q
   in text fields, default No and absence of unintended side effects.
4. Check resizing, long Unicode paths, compact screens, ASCII and color-free
   rendering, redirected output and terminal restoration. Compare CLI and
   TUI selections. Follow [repository verification](../../../AGENTS.md#verification).
