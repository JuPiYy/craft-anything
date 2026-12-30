# Mistral Vibe

Craft Anything can use the installed Mistral Vibe CLI for a deep build through the
Agent Client Protocol (ACP), with `vibe-acp` as the ACP stdio server. This is separate from
any API backend: Vibe keeps its own sign-in and model configuration, and Craft Anything
never sees its credentials.

## Setup

1. Install Mistral Vibe. Its ACP program is `vibe-acp`, found on `PATH`.
2. Sign in with `vibe` once in a terminal, or set `MISTRAL_API_KEY`. Vibe keeps the
   sign-in; Craft Anything does not read it.
3. In Settings → AI, detect and add **Mistral Vibe**, then choose it for **Build with
   this**. A chat, a question and a Clean room run are refused (see below). If `vibe-acp`
   is installed somewhere else, use **Choose...** and pick the program.

The equivalent backend entry in `config.toml` is:

```toml
[[ai.backends]]
name = "Mistral Vibe"
kind = "agent_cli"
model = "vibe"
enabled = true
```

`model` names the agent. ACP is required for this agent: `acp = false` and an SSH host are
refused rather than opening the interactive TUI or the native headless runner, neither of
which can answer approval requests. Extra `args` and model/thinking overrides are refused
too — `vibe-acp` takes no integration flags, and flags like `--auto-approve` would bypass
the approval channel. Model and thinking stay in Vibe's own `config.toml`.

## What runs

A deep build starts `vibe-acp` with no arguments and speaks ACP over stdio:
`initialize`, then `session/new` (or `session/load` to continue a finished session), then
one `session/prompt` per message.

Per run, and only for that process, Craft Anything sets four environment variables
(verified against Vibe 3.2.7; Vibe's own config files are never written):

| Variable | Value | Effect |
|---|---|---|
| `VIBE_DEFAULT_APPROVAL_POLICY` | `ask` | Overrides a saved auto-approve policy for the run |
| `VIBE_ENABLE_AUTO_APPROVE` | `false` | Removes auto-approve from the offered modes |
| `VIBE_ENABLE_MCP` | `true` | Enables MCP |
| `VIBE_MCP_SERVERS` | JSON array | The run's Craft Anything MCP server; **replaces** Vibe's saved server list for the run |

The server entry is `{"name": "craft-anything", "transport": "stdio", "command": …, "args": […]}`.
The JSON array form is required — a TOML inline list is not parsed. Because Vibe 3.2.7 does
not use the `mcpServers` list in `session/new`/`session/load`, sessions are opened with an
empty list and the server travels only in the environment, so nothing looks attached that
is not.

## Approval before execution

Every native action (shell, file read, file edit) and every Craft Anything MCP tool call
reaches Craft Anything as a `session/request_permission`. A denial prevents the side
effect; an allowance permits exactly one call. Before the first prompt of a session, Craft
Anything checks the session result's `modes`: the current mode must be `ask` and
`auto-approve` must not be offered. A session that reports anything else — or no modes at
all — fails the turn closed, before anything runs.

Vibe's permission requests carry only the tool call id. Craft Anything correlates the
title, kind and input from the `tool_call` update that preceded the request, so the
approval card names the real action.

Two limits to know:

- `accept-edits` remains an *available* mode (observed in 3.2.7) even though it is not
  active. A model switching itself into it mid-turn was not tested.
- Vibe retries a failing model provider without end (5 requests in 10 s observed). Craft
  Anything fails the turn after 5 retry notifications in one turn instead of waiting
  forever.

## Tools reach the model dynamically

Vibe does not put MCP tools in the initial tool list. The run's preamble tells the model
the observed discovery path: `search_tool_functions` (mode `best_match`, then `details`)
finds the tool and its exact `tools.<group>.<function>` path — the Craft Anything server
appears as the group `mcp_craft_anything` — and `run_typescript` calls it, for example
`await tools.mcp_craft_anything.core_session_show({})` inside `async function main()`.
Direct top-level calls are rejected by Vibe.

## Stop and resume

Vibe 3.2.7 has no `session/cancel`. Stopping therefore kills the owned `vibe-acp` process
and forgets the unfinished session: its last actions may have no recorded result, and
loading it could repeat them unattended. The next message starts a fresh session. A
session whose last turn completed normally continues with `session/load`.

## Access modes

Every mode is allowed, because the run shapes Vibe's native tools per process — verified
against 3.2.7 by clean-room black-box tests (fail-closed on every execution path, including
the `run_typescript` connector path; see `plan/vibe-tool-restriction-results.md`):

| Mode | Native tools | Craft tool server |
|---|---|---|
| **Deep build** | All available, each action asks | Attached |
| **Question** (read-only) | Only `read_file` (doesn't ask; native `grep` doesn't exist in stdio mode); everything that writes, runs shell, reaches the network, spawns help or fires later is disabled and denied | **Not attached** — `VIBE_ENABLE_MCP=false` plus an emptied server list, so the saved global list cannot load either |
| **Clean room question** | **All disabled**, reads included | Not attached — the answer comes from what the model knows and the question says |
| **Clean room build / chat** | **All disabled**, reads included | Attached — the agent works only through our tool server, which keeps the original out of reach |
| **Deep chat** | Read-only set (like Question) | Attached in **deep mode** — section 8 verified that every Craft tool call, even several inside one `run_typescript` script, gets its own permission request naming the tool before execution; consent-gated tools are refused without an inbox; the reachable surface stays fixed at the connect-time Core set (40 tools) |

The restricted modes inject, per process and as JSON (wrong shapes are silently ignored by Vibe,
so every value was verified by effect):

```bash
VIBE_DISABLED_TOOLS='["bash","write_file","edit","powershell","git_bash","web_fetch","web_search","task","skill","todo","ask_user_question","bash_*","git_bash_*","powershell_*"]'   # question
# clean room additionally: "read_file","grep"
VIBE_TOOLS='{"bash":{"permission":"never"}, ...}'   # explicit never per tool, belt and braces
VIBE_OUTSIDE_WORKDIR=deny
```

Two verified subtleties: the whitelist mode `VIBE_ENABLED_TOOLS` is **never** used — it removes
MCP connectors from tool discovery entirely and breaks the Craft workflow irrecoverably. And an
empty `VIBE_MCP_SERVERS='[]'` alone does **not** stop the saved global server list from loading
(it is treated as unset); `VIBE_ENABLE_MCP=false` is the effective switch, which is why question
modes set both.

The disabled lists also name Vibe's core harness tools (`cron`, `create_goal`, `get_goal`,
`update_goal`, `compact_context`, `unified_harness_scratchpad`) by exact name — verified
closable — because they otherwise work without permission prompts in restricted modes (cron
fires prompts inside a live session, the scratchpad writes into VIBE_HOME, goals are created).
`wait` is not removable but benign. Native `grep` does not exist in the stdio surface; reads go
through `read_file`.

## Evidence and limits

The behaviour above comes from local clean-room black-box tests of Vibe 3.2.7: a loopback
mock model provider, the real Craft Anything MCP server over stdio, no credentials and no
paid model calls. They verified the environment injection (with the global Vibe config
hash unchanged), the forced `ask` mode, deny/allow with a marker side effect, the real
`core_session_show` call end to end, the retry behaviour, and — for the restricted modes —
that disabled native tools fail closed on every execution path while the Craft MCP workflow
keeps working, including runs against the **real Craft server** in clean-room mode (the
server confirmed `"clean_room": true`) and in deep-chat mode (per-call permission gating
verified for single and multi-call scripts, consent tools refused, surface fixed at the
Core set). Evidence: `plan/vibe-tool-restriction-results.md` (sections 1–8) with JSONs
under `plan/vibe-observer/results/tool-restriction-*.json`.

**No authenticated real-account model run has checked these yet.** Open limits:

- Craft-side consent for gated tools (Vibe calling tools that themselves need approval in
  Craft Anything) was not exercised.
- Restricted core tools (`bash`, `write_file`, `edit`) remain *visible* in the model's tool
  list; attempts are denied with a clear error (fail-closed, but noisy).
- Vibe core harness tools outside the restrictable namespace were probed and are now disabled
  by exact name in restricted modes (cron firing, scratchpad writes into VIBE_HOME, goal
  creation). One residual risk is accepted and verified: `agents.spawn` cannot be closed via
  env, but restrictions propagate to spawned children (their native calls are denied
  fail-closed), so spawning costs extra model calls without opening a side-effect bypass.
- Deep-chat caveats from section 8: the permission gate is only as strong as the adapter's
  answers (writable Core tools have no engine gate in deep mode — the per-call request is
  the gate, and it was proven to work); `core_person_ask` can block up to 30 minutes and
  `core_action_approve` expects an app UI, so headless runs should deny both when asked;
  Craft writes persist to `<project>.cany/investigation/*` and `journal/`.
- `accept-edits` remains an *available* mode (observed in 3.2.7) even though it is not
  active. A model switching itself into it mid-turn was not tested.
