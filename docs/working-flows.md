# Working flows

The single source of truth for how work is done in this repo. One flow, native
to Claude Code, multi-step and reviewed.

## The flow

Use the project's own slash commands — nothing else:

| Command | What it does | Model |
|---|---|---|
| `/spec <request>` | Write an implementation spec to `docs/specs/YYYY-MM-DD-<slug>.md`. No code. | opus |
| `/execute <spec-path>` | Implement an approved spec, step by step, building + verifying as it goes. | sonnet |
| `/dev <request>` | Full loop: `/spec` → review → `/execute`. | opus (spec), sonnet (impl) |

The flow is **multi-step and reviewed**:

1. **Spec.** Explore the real code first, clarify any ambiguous requirement as a
   concrete question, then write the spec. Never guess around an unknown — ask.
2. **Review.** Present the spec and **wait for explicit approval**. No source
   file is touched until the spec is approved.
3. **Execute.** Tests first. Implement each step in order, run
   `scripts/check.sh`, and try the changed flow (`scripts/dev.sh`) before claiming
   it works. Report what was confirmed, with evidence, and what wasn't checked.

If a step proves wrong mid-implementation, stop and describe the problem — do not
silently adapt around it.

## Several agents at once

- One work package, one copy of the repo (worktree), one branch.
- Change only the files your package owns. Need another file? Stop and say so.
- At most three agents at once. Another agent reviews each package.
- The owner says yes before each merge. Nobody pushes unless the owner asks.

## Banned tooling

Do **not** use these for this project:

- **superpowers** plugin and its skills (brainstorming, writing-plans,
  subagent-driven-development, executing-plans, etc.). They impose a parallel,
  conflicting flow and write to a separate docs tree. Use `/dev`, `/spec`,
  `/execute` instead.
- **context7** (the docs MCP). Not used here.

These are global Claude Code plugins under `~/.claude/plugins` — they cannot be
removed from within this repo, so the rule is simply: do not invoke them.

## Docs rule

Living docs (kept current):

- `docs/architecture/*` — the technical reference (overview, modules, data-model,
  permissions, tools, llm, stack-flow).
- `docs/test/*` — testing reference (`testing.md`) + manual QA checklist
  (`qa-checklist.csv`).
- `docs/product.md` — product vision + micro-app architecture + directions.
- `docs/working-flows.md` — this file.

Working docs:

- `docs/specs/` — active/in-progress specs (`YYYY-MM-DD-<slug>.md`). Written by
  `/spec`.

Historical:

- `docs/archive/` — completed/shipped specs, plans, and reviews. Reference only;
  not living docs. Once a spec's work has shipped, it moves here.
