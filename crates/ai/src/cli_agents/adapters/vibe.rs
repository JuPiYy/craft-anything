//! Mistral Vibe (`vibe-acp`), driven over the Agent Client Protocol.
//!
//! Local clean-room black-box observation of 3.2.7 (loopback mock provider, the real Craft
//! Anything MCP server over stdio, no credentials, no paid model calls; results in
//! `plan/vibe-goal-vibe-results.md`) found:
//!
//! - `vibe-acp` takes no integration flags; model and thinking stay in Vibe's own configuration.
//! - MCP servers reach it through the `VIBE_MCP_SERVERS` environment (a JSON array, which
//!   replaces its saved list for the run). The `session/new` server list is not used, so
//!   sessions open with an empty `mcpServers` and the server comes from the process environment.
//! - `VIBE_DEFAULT_APPROVAL_POLICY=ask` with `VIBE_ENABLE_AUTO_APPROVE=false` makes native and
//!   MCP actions send `session/request_permission`: a denial prevents the side effect, an
//!   allowance permits exactly one call. The session result's `modes` are checked before any
//!   prompt, and a session not in `ask` fails the turn closed.
//! - Permission requests carry only the tool call id; title, kind and input are correlated
//!   from the preceding `tool_call` update.
//! - Provider errors retry without end (`_session/retrying`); the turn fails after a few.
//! - There is no `session/cancel`: stopping kills the owned process and the next message
//!   starts a fresh session. Finished sessions continue with `session/load`.
//!
//! No authenticated real-account model run has checked these yet. Every access mode holds:
//! questions and Clean room modes disable Vibe's native tools per process (below), and the
//! deep chat keeps read-only natives while every Craft tool call is individually
//! permission-gated before execution - all verified by local clean-room black-box tests of
//! 3.2.7 (`plan/vibe-tool-restriction-results.md`, sections 1-8).

use super::*;

/// Vibe's ACP-only adapter. `acp = false` or an SSH host fails closed: the native runner has no
/// approval channel back to Craft Anything.
pub struct Vibe;

/// Native tools disabled in a read-only question (JSON array for `VIBE_DISABLED_TOOLS`). The
/// reading tool `read_file` stays enabled (it doesn't ask); everything that could change
/// something, reach the network, spawn help, or fire later is off — including Vibe's core
/// harness tools (`cron` fires prompts inside a live session, the scratchpad writes into
/// VIBE_HOME, goals are created), which exact-name entries close (verified against 3.2.7).
/// The `*_*` globs cover each shell's family members. Disabled tools fail closed on every
/// execution path, including the `run_typescript` connector path, and the patterns cannot
/// match MCP connector names. Native `grep` does not exist in the stdio surface; its entry in
/// the clean-room list below is a harmless no-op that future-proofs the list.
const READ_ONLY_DISABLED: &str = r#"["bash","write_file","edit","powershell","git_bash","web_fetch","web_search","task","skill","todo","ask_user_question","cron","create_goal","get_goal","update_goal","compact_context","unified_harness_scratchpad","bash_*","git_bash_*","powershell_*"]"#;

/// The same restrictions as explicit per-tool `permission = "never"` (JSON object for
/// `VIBE_TOOLS`): belt and braces, so a tool that stays visible is still denied at call time.
const READ_ONLY_NEVER: &str = r#"{"bash":{"permission":"never"},"write_file":{"permission":"never"},"edit":{"permission":"never"},"powershell":{"permission":"never"},"git_bash":{"permission":"never"},"web_fetch":{"permission":"never"},"web_search":{"permission":"never"},"task":{"permission":"never"}}"#;

/// Clean room: additionally `read_file` (and `grep`, which doesn't exist in stdio mode) are
/// disabled - no native file access at all, so the original stays out of reach and only our
/// tool server can touch anything.
///
/// Accepted residual risk, verified against 3.2.7: `agents.spawn` cannot be closed via env,
/// but restrictions propagate to spawned children (their native calls are denied fail-closed),
/// so spawning costs extra model calls without opening a side-effect bypass. `wait` is not
/// removable but benign.
const CLEAN_ROOM_DISABLED: &str = r#"["bash","write_file","edit","powershell","git_bash","web_fetch","web_search","task","skill","todo","ask_user_question","read_file","grep","cron","create_goal","get_goal","update_goal","compact_context","unified_harness_scratchpad","bash_*","git_bash_*","powershell_*"]"#;

const CLEAN_ROOM_NEVER: &str = r#"{"bash":{"permission":"never"},"write_file":{"permission":"never"},"edit":{"permission":"never"},"powershell":{"permission":"never"},"git_bash":{"permission":"never"},"web_fetch":{"permission":"never"},"web_search":{"permission":"never"},"task":{"permission":"never"},"read_file":{"permission":"never"},"grep":{"permission":"never"}}"#;

impl AgentAdapter for Vibe {
    fn ids(&self) -> &'static [&'static str] {
        &["vibe"]
    }

    fn args(&self, _cx: &ArgsCx) -> Vec<String> {
        // The native runner refuses `requires_acp` before it asks for arguments.
        Vec::new()
    }

    fn requires_acp(&self) -> bool {
        true
    }

    fn plain_fallback(&self) -> bool {
        false
    }

    /// Questions reach [`validate_access`](Self::validate_access), which explains the refusal.
    fn answers_questions(&self) -> bool {
        true
    }

    fn check_tool_server(&self, stop: &CancelToken) -> Result<(), ToolError> {
        cli_can_start(craft_anything_platform::self_cli_path().as_deref(), stop)
    }

    /// `vibe-acp` accepts no startup flags. Model and thinking stay in Vibe's own configuration.
    fn acp_options(&self, _options: &BackendOptions, _access: Access) -> Vec<String> {
        Vec::new()
    }

    fn validate_options(&self, options: &BackendOptions) -> Result<(), ToolError> {
        if !options.args.is_empty() {
            return Err(ToolError::invalid("vibe-acp accepts no extra command-line arguments.")
                .with_remediation("Remove this backend's extra arguments. Configure Vibe in its own config.toml instead."));
        }
        if options.cli_model.is_some()
            || options.cli_thinking.is_some()
            || options.cli_context.is_some()
            || options.cli_reasoning_effort.is_some()
            || options.effort.is_some()
        {
            return Err(ToolError::invalid("vibe-acp offers no model or thinking selection over ACP.")
                .with_remediation("Clear this backend's model and thinking choices. Set active_model and thinking in Vibe's own config.toml."));
        }
        Ok(())
    }

    /// Every access mode is allowed. Questions and Clean room modes disable native tools per
    /// process; the deep chat keeps read-only natives and attaches our tool server in deep mode,
    /// where local clean-room black-box tests of 3.2.7 verified that every Craft tool call -
    /// including several inside one `run_typescript` script - triggers its own permission request
    /// naming the tool before execution, consent-gated tools are refused without an inbox, and
    /// the reachable tool surface stays fixed at the connect-time Core set
    /// (`plan/vibe-tool-restriction-results.md`, section 8).
    fn validate_access(&self, _access: Access) -> Result<(), ToolError> {
        Ok(())
    }

    /// Observed `vibe-acp` 3.2.7 has no `session/cancel`. Killing the owned process is the only
    /// local stop that cannot leave the model turn running unattended.
    fn acp_stop_kills_process(&self) -> bool {
        true
    }

    /// The server comes from `VIBE_MCP_SERVERS`, not the session's `mcpServers` list, which
    /// 3.2.7 does not use; sessions therefore open with an empty list.
    fn acp_mcp_via_env(&self) -> bool {
        true
    }

    /// Per-run environment, verified against 3.2.7 by clean-room black-box tests
    /// (`plan/vibe-tool-restriction-results.md`): the JSON array replaces Vibe's saved MCP list
    /// for this process only (a TOML inline list is not parsed), the saved approval policy is
    /// overridden to `ask`, auto-approve is removed from the offered modes, and — depending on
    /// the access mode — native tools are disabled per process. Wrong shapes are silently
    /// ignored by Vibe, so every value here is JSON and was verified by effect. Vibe's own
    /// config files are never written.
    fn acp_process_env(&self, mcp: &McpCommand, access: Access) -> Vec<(String, String)> {
        let mut env = vec![("VIBE_DEFAULT_APPROVAL_POLICY".into(), "ask".into()), ("VIBE_ENABLE_AUTO_APPROVE".into(), "false".into())];
        let servers = || {
            json!([{
                "name": MCP_NAME,
                "transport": "stdio",
                "command": mcp.command,
                "args": mcp.args,
            }])
            .to_string()
        };
        match access {
            // Deep build: native tools stay available and ask per action; our server is attached.
            Access::Build => {
                env.push(("VIBE_ENABLE_MCP".into(), "true".into()));
                env.push(("VIBE_MCP_SERVERS".into(), servers()));
            }
            // Deep chat: read-only natives (the verified question set) plus our server in deep
            // mode. Section 8 verified that every Craft tool call is individually
            // permission-gated before execution and the reachable surface stays at the
            // connect-time Core set. Deep mode reaches the server via the inherited AGENT_ENV.
            Access::Analyse => {
                env.push(("VIBE_DISABLED_TOOLS".into(), READ_ONLY_DISABLED.into()));
                env.push(("VIBE_TOOLS".into(), READ_ONLY_NEVER.into()));
                env.push(("VIBE_OUTSIDE_WORKDIR".into(), "deny".into()));
                env.push(("VIBE_ENABLE_MCP".into(), "true".into()));
                env.push(("VIBE_MCP_SERVERS".into(), servers()));
            }
            // Question: only reading tools stay (read_file, grep; they don't ask), everything
            // that could change something is disabled and denied fail-closed. No tool server:
            // MCP is off and the server list is emptied so the saved global list can't load.
            Access::Question => {
                env.push(("VIBE_DISABLED_TOOLS".into(), READ_ONLY_DISABLED.into()));
                env.push(("VIBE_TOOLS".into(), READ_ONLY_NEVER.into()));
                env.push(("VIBE_OUTSIDE_WORKDIR".into(), "deny".into()));
                env.push(("VIBE_ENABLE_MCP".into(), "false".into()));
                env.push(("VIBE_MCP_SERVERS".into(), "[]".into()));
            }
            // Clean room question: no native tool at all, no tool server - the answer comes
            // from what the model knows and what the question says.
            Access::CleanRoomQuestion => {
                env.push(("VIBE_DISABLED_TOOLS".into(), CLEAN_ROOM_DISABLED.into()));
                env.push(("VIBE_TOOLS".into(), CLEAN_ROOM_NEVER.into()));
                env.push(("VIBE_OUTSIDE_WORKDIR".into(), "deny".into()));
                env.push(("VIBE_ENABLE_MCP".into(), "false".into()));
                env.push(("VIBE_MCP_SERVERS".into(), "[]".into()));
            }
            // Clean room build/chat: every native tool is disabled (reads included), so the
            // agent works only through our tool server, which keeps the original out of reach.
            Access::CleanRoomBuild | Access::CleanRoomAnalyse => {
                env.push(("VIBE_DISABLED_TOOLS".into(), CLEAN_ROOM_DISABLED.into()));
                env.push(("VIBE_TOOLS".into(), CLEAN_ROOM_NEVER.into()));
                env.push(("VIBE_OUTSIDE_WORKDIR".into(), "deny".into()));
                env.push(("VIBE_ENABLE_MCP".into(), "true".into()));
                env.push(("VIBE_MCP_SERVERS".into(), servers()));
            }
        }
        env
    }

    /// Before any prompt, the opened or loaded session must report `ask` as its current mode
    /// and must not offer `auto-approve`; anything else, or no modes at all, fails closed.
    fn acp_session_mode_guard(&self) -> Option<SessionModeGuard> {
        Some(SessionModeGuard { current: "ask", forbidden_available: &["auto-approve"] })
    }

    /// 3.2.7 retries a failing provider without end (5 requests in 10 s observed). Five retries
    /// in one turn are enough for a transient error; after that the turn fails with a clear
    /// message instead of holding the run open unattended.
    fn acp_retry_limit(&self) -> Option<u32> {
        Some(5)
    }

    /// Vibe loads MCP tools dynamically: they are not in the initial tool list. The message
    /// teaches the observed discovery path so the model finds our server's tools. Modes without
    /// a tool server (questions) get no suffix - there is nothing to discover.
    fn acp_preamble_suffix(&self, access: Access) -> &'static str {
        match access {
            Access::Question | Access::CleanRoomQuestion => "",
            _ => {
                r#"

Craft Anything's tools reach you through its MCP server, connected as the connector group `mcp_craft_anything`. Its tools are NOT in your initial tool list: find them with `search_tool_functions` (mode "best_match" with a short query, then mode "details" with the exact function name), and call them with `run_typescript` — inside `async function main()`, `await tools.mcp_craft_anything.<function>({...})`, using the exact `tools.<group>.<function>` path the details declare. Direct top-level calls are rejected."#
            }
        }
    }

    fn sign_in_fix(&self) -> Option<String> {
        Some("Sign in with `vibe` once in a terminal or set MISTRAL_API_KEY, then try again. Vibe keeps the sign-in; Craft Anything never sees it.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CliContext, CliReasoningEffort};

    #[test]
    fn unsupported_arguments_and_model_choices_are_refused() {
        assert!(Vibe.validate_options(&BackendOptions::default()).is_ok());
        let extra = BackendOptions { args: vec!["--auto-approve".into()], ..Default::default() };
        assert!(Vibe.validate_options(&extra).is_err());
        let choices = [
            BackendOptions { cli_model: Some("model".into()), ..Default::default() },
            BackendOptions { cli_thinking: Some(crate::Effort::High), ..Default::default() },
            BackendOptions { cli_context: Some(CliContext::Long), ..Default::default() },
            BackendOptions { cli_reasoning_effort: Some(CliReasoningEffort::High), ..Default::default() },
            BackendOptions { effort: Some(crate::Effort::High), ..Default::default() },
        ];
        assert!(choices.iter().all(|options| Vibe.validate_options(options).is_err()));
        assert!(Vibe.acp_options(&extra, Access::Build).is_empty(), "refused arguments are never passed through");
    }

    #[test]
    fn every_access_mode_is_allowed() {
        for access in [Access::Analyse, Access::Build, Access::Question, Access::CleanRoomQuestion, Access::CleanRoomBuild, Access::CleanRoomAnalyse] {
            assert!(Vibe.validate_access(access).is_ok(), "{access:?} is held by the per-run tool restrictions and permission gates");
        }
    }

    #[test]
    fn the_run_environment_forces_ask_and_hands_the_server_as_json() {
        let mcp = McpCommand { command: "craft-anything-cli".into(), args: vec!["mcp".into(), "--project".into(), "proj.cany".into()], notes: None };
        let env = Vibe.acp_process_env(&mcp, Access::Build);
        let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        assert_eq!(get("VIBE_DEFAULT_APPROVAL_POLICY"), Some("ask"));
        assert_eq!(get("VIBE_ENABLE_AUTO_APPROVE"), Some("false"));
        assert_eq!(get("VIBE_ENABLE_MCP"), Some("true"));
        assert_eq!(get("VIBE_DISABLED_TOOLS"), None, "a deep build restricts no native tool");
        let servers: Value = serde_json::from_str(get("VIBE_MCP_SERVERS").expect("server list")).expect("VIBE_MCP_SERVERS is JSON");
        let server = &servers[0];
        assert_eq!(server["name"], MCP_NAME);
        assert_eq!(server["transport"], "stdio");
        assert_eq!(server["command"], "craft-anything-cli");
        assert_eq!(server["args"], json!(["mcp", "--project", "proj.cany"]));
        assert!(Vibe.acp_mcp_via_env(), "the session list stays empty; the env carries the server");
        let guard = Vibe.acp_session_mode_guard().expect("a mode guard");
        assert_eq!(guard.current, "ask");
        assert!(guard.forbidden_available.contains(&"auto-approve"));
        assert!(Vibe.acp_retry_limit().is_some_and(|limit| limit > 0 && limit < 60));
        assert!(Vibe.acp_stop_kills_process());
        assert!(Vibe.acp_preamble_suffix(Access::Build).contains("search_tool_functions"));
        assert!(Vibe.acp_preamble_suffix(Access::Build).contains("run_typescript"));
    }

    /// The mode env sets, verified against 3.2.7 by the black-box observer
    /// (`plan/vibe-tool-restriction-results.md`): JSON shapes only, disabled tools fail closed
    /// on every path, and the patterns cannot match MCP connector names.
    #[test]
    fn restricted_modes_disable_native_tools_per_run() {
        let mcp = McpCommand { command: "craft-anything-cli".into(), args: vec!["mcp".into()], notes: None };
        let env_of = |access: Access| {
            let env = Vibe.acp_process_env(&mcp, access);
            let get = |key: &str| env.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone());
            (get("VIBE_DISABLED_TOOLS"), get("VIBE_TOOLS"), get("VIBE_ENABLE_MCP"), get("VIBE_MCP_SERVERS"), get("VIBE_OUTSIDE_WORKDIR"))
        };
        // Every restricted mode keeps the ask policy and disables tools as JSON, including the
        // core harness tools whose side effects (cron firing, scratchpad writes, goals) were
        // verified closable by exact name. The deep chat uses the same read-only set plus our
        // server in deep mode (section 8: per-call gating verified).
        for access in [Access::Question, Access::CleanRoomQuestion, Access::CleanRoomBuild, Access::CleanRoomAnalyse, Access::Analyse] {
            let (disabled, never, _, _, outside) = env_of(access);
            let disabled: Value = serde_json::from_str(&disabled.expect("disabled list")).expect("JSON array");
            let list: Vec<&str> = disabled.as_array().unwrap().iter().filter_map(Value::as_str).collect();
            for tool in ["bash", "cron", "create_goal", "update_goal", "compact_context", "unified_harness_scratchpad"] {
                assert!(list.contains(&tool), "{access:?} disables {tool}: {list:?}");
            }
            let never: Value = serde_json::from_str(&never.expect("never map")).expect("JSON object");
            assert_eq!(never["bash"]["permission"], "never", "{access:?} denies bash explicitly");
            assert_eq!(outside.as_deref(), Some("deny"), "{access:?} denies outside-workdir access");
        }
        // Question: the reading tool read_file stays (native grep does not exist in stdio mode), no
        // tool server at all (MCP off, list emptied so the saved global list cannot load either).
        let (disabled, _, enable_mcp, servers, _) = env_of(Access::Question);
        let disabled: Value = serde_json::from_str(&disabled.unwrap()).unwrap();
        let list: Vec<&str> = disabled.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(!list.contains(&"read_file"), "a question keeps read_file: {list:?}");
        assert_eq!(enable_mcp.as_deref(), Some("false"));
        assert_eq!(servers.as_deref(), Some("[]"), "no server, and no fallback to the saved list");
        assert_eq!(Vibe.acp_preamble_suffix(Access::Question), "", "nothing to discover without a server");
        // Clean room question: reading tools are disabled too.
        let (disabled, _, enable_mcp, servers, _) = env_of(Access::CleanRoomQuestion);
        let disabled: Value = serde_json::from_str(&disabled.unwrap()).unwrap();
        let list: Vec<&str> = disabled.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(list.contains(&"read_file") && list.contains(&"grep"), "clean room disables all native reads: {list:?}");
        assert_eq!(enable_mcp.as_deref(), Some("false"));
        assert_eq!(servers.as_deref(), Some("[]"));
        // Clean room build/chat: all natives off, but our tool server is attached.
        for access in [Access::CleanRoomBuild, Access::CleanRoomAnalyse] {
            let (disabled, _, enable_mcp, servers, _) = env_of(access);
            let disabled: Value = serde_json::from_str(&disabled.unwrap()).unwrap();
            let list: Vec<&str> = disabled.as_array().unwrap().iter().filter_map(Value::as_str).collect();
            assert!(list.contains(&"read_file") && list.contains(&"bash"), "{access:?} disables all natives");
            assert_eq!(enable_mcp.as_deref(), Some("true"));
            let servers: Value = serde_json::from_str(&servers.unwrap()).unwrap();
            assert_eq!(servers[0]["name"], MCP_NAME, "{access:?} attaches our server");
            assert!(Vibe.acp_preamble_suffix(access).contains("mcp_craft_anything"));
        }
        // Deep chat: read-only natives (read_file stays) plus our server in deep mode; the
        // discovery preamble applies because a server is attached.
        let (disabled, _, enable_mcp, servers, outside) = env_of(Access::Analyse);
        let disabled: Value = serde_json::from_str(&disabled.unwrap()).unwrap();
        let list: Vec<&str> = disabled.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(!list.contains(&"read_file") && list.contains(&"bash") && list.contains(&"cron"), "deep chat keeps read_file, disables the rest: {list:?}");
        assert_eq!(enable_mcp.as_deref(), Some("true"));
        assert_eq!(outside.as_deref(), Some("deny"));
        let servers: Value = serde_json::from_str(&servers.unwrap()).unwrap();
        assert_eq!(servers[0]["name"], MCP_NAME);
        assert!(Vibe.acp_preamble_suffix(Access::Analyse).contains("mcp_craft_anything"));
        // The whitelist mode is never used: it removes MCP connectors from discovery (NO-GO).
        for access in [Access::Analyse, Access::Build, Access::Question, Access::CleanRoomQuestion, Access::CleanRoomBuild, Access::CleanRoomAnalyse] {
            assert!(!Vibe.acp_process_env(&mcp, access).iter().any(|(key, _)| key == "VIBE_ENABLED_TOOLS"), "{access:?} must not use the whitelist");
        }
    }

    /// The stand-in child talks the ACP parts this adapter relies on: an empty `mcpServers`
    /// session list, `modes` in the session result, a permission request that carries only the
    /// tool call id, `_session/retrying` notifications, and no `session/cancel`.
    const STAND_IN_ENV: &str = "CRAFT_ANYTHING_TEST_VIBE_ACP_DIR";
    const STAND_IN_MODE_ENV: &str = "CRAFT_ANYTHING_TEST_VIBE_ACP_MODE";

    /// The real Vibe hooks, but the program is this test binary and one extra variable selects
    /// the stand-in's behaviour. Everything the conversation reads from the adapter is
    /// delegated, so the test exercises Vibe's own choices.
    struct StandIn {
        dir: PathBuf,
        mode: &'static str,
    }

    impl AgentAdapter for StandIn {
        fn ids(&self) -> &'static [&'static str] {
            Vibe.ids()
        }
        fn args(&self, cx: &ArgsCx) -> Vec<String> {
            Vibe.args(cx)
        }
        fn requires_acp(&self) -> bool {
            Vibe.requires_acp()
        }
        fn answers_questions(&self) -> bool {
            Vibe.answers_questions()
        }
        fn sign_in_fix(&self) -> Option<String> {
            Vibe.sign_in_fix()
        }
        fn acp_mcp_stdio_type(&self) -> bool {
            Vibe.acp_mcp_stdio_type()
        }
        fn acp_stop_kills_process(&self) -> bool {
            Vibe.acp_stop_kills_process()
        }
        fn acp_mcp_via_env(&self) -> bool {
            Vibe.acp_mcp_via_env()
        }
        fn acp_process_env(&self, mcp: &McpCommand, access: Access) -> Vec<(String, String)> {
            Vibe.acp_process_env(mcp, access)
        }
        fn acp_session_mode_guard(&self) -> Option<SessionModeGuard> {
            Vibe.acp_session_mode_guard()
        }
        fn acp_retry_limit(&self) -> Option<u32> {
            Vibe.acp_retry_limit()
        }
        fn process(&self, program: &str) -> Process {
            Process::new(program).env(STAND_IN_ENV, &self.dir).env(STAND_IN_MODE_ENV, self.mode)
        }
    }

    /// The child half of the process test. With no stand-in directory it is an ordinary no-op
    /// test; the parent starts this test binary with the directory and a test-name filter.
    #[test]
    fn acp_stand_in_child() {
        use std::io::BufRead;
        let Some(dir) = std::env::var_os(STAND_IN_ENV).map(PathBuf::from) else { return };
        let mode = std::env::var(STAND_IN_MODE_ENV).unwrap_or_else(|_| "ask".into());
        let log_path = dir.join("requests.jsonl");
        let mut log = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).unwrap();
        let mut record = |line: &str| {
            use std::io::Write as _;
            writeln!(log, "{line}").unwrap();
            log.flush().unwrap();
        };
        // What the run's environment actually carried, as the child received it.
        let env: Vec<(&str, String)> = [
            "VIBE_DEFAULT_APPROVAL_POLICY",
            "VIBE_ENABLE_AUTO_APPROVE",
            "VIBE_ENABLE_MCP",
            "VIBE_MCP_SERVERS",
            "VIBE_DISABLED_TOOLS",
            "VIBE_TOOLS",
            "VIBE_OUTSIDE_WORKDIR",
        ]
        .iter()
        .filter_map(|key| std::env::var(key).ok().map(|value| (*key, value)))
        .collect();
        record(&json!({"method": "stand-in-start", "env": env, "mode": mode}).to_string());
        let mut session_number = std::fs::read_to_string(&log_path)
            .unwrap_or_default()
            .lines()
            .filter(|line| {
                serde_json::from_str::<Value>(line).ok().and_then(|r| r.get("method").and_then(Value::as_str).map(str::to_string)).as_deref()
                    == Some("session/new")
            })
            .count()
            + 1;
        let mut current_session: Option<String> = None;
        let mut waiting_prompt: Option<Value> = None;
        for line in std::io::stdin().lock().lines() {
            let line = line.unwrap();
            let request: Value = serde_json::from_str(&line).unwrap();
            record(&line);
            let id = request.get("id").cloned().unwrap_or(Value::Null);
            let method = request.get("method").and_then(Value::as_str).unwrap_or_default();
            let send = |value: Value| {
                use std::io::Write as _;
                let mut out = std::io::stdout().lock();
                // The leading newline ends the test harness's own partial line ("test <name> ... "
                // is printed without one), so every response starts on a fresh line of its own.
                writeln!(out, "\n{value}").unwrap();
                out.flush().unwrap();
            };
            let modes = || {
                if mode == "auto" {
                    json!({"currentModeId": "auto-approve", "availableModes": [{"id": "ask"}, {"id": "auto-approve"}]})
                } else {
                    json!({"currentModeId": "ask", "availableModes": [{"id": "ask"}, {"id": "accept-edits"}]})
                }
            };
            match method {
                "initialize" => send(json!({"jsonrpc":"2.0","id":id,"result":{"protocolVersion":1,"agentCapabilities":{"loadSession":true}}})),
                "session/new" => {
                    let session = format!("s-{session_number}");
                    session_number += 1;
                    current_session = Some(session.clone());
                    send(json!({"jsonrpc":"2.0","id":id,"result":{"sessionId":session,"modes":modes()}}));
                }
                "session/load" => {
                    let session = request.pointer("/params/sessionId").and_then(Value::as_str).unwrap_or_default().to_string();
                    current_session = Some(session.clone());
                    send(json!({"jsonrpc":"2.0","id":id,"result":{"sessionId":session,"modes":modes()}}));
                }
                "session/prompt" => {
                    let text = request.pointer("/params/prompt/0/text").and_then(Value::as_str).unwrap_or_default();
                    if text.contains("hold") {
                        continue;
                    }
                    if text.contains("retry-flood") {
                        for _ in 0..10 {
                            send(json!({"jsonrpc":"2.0","method":"_session/retrying","params":{"sessionId":current_session.clone()}}));
                        }
                        continue;
                    }
                    // A tool call whose permission request carries only its id, as Vibe sends it.
                    send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":current_session.clone(),"update":{
                        "sessionUpdate":"tool_call","toolCallId":"t-1","title":"bash: echo shape-test","kind":"execute",
                        "status":"in_progress","rawInput":{"command":"echo shape-test"}}}}));
                    waiting_prompt = Some(id);
                    send(json!({"jsonrpc":"2.0","id":"perm-1","method":"session/request_permission","params":{
                        "sessionId":current_session.clone(),
                        "toolCall":{"toolCallId":"t-1","title":null,"kind":null,"rawInput":null,"locations":null},
                        "options":[{"optionId":"allow_once","kind":"allow_once","name":"Allow once"},
                                   {"optionId":"reject_once","kind":"reject_once","name":"Deny"}]}}));
                }
                _ if id == json!("perm-1") => {
                    // The host's answer: finish the turn the way a real run would.
                    let prompt = waiting_prompt.take().unwrap_or(Value::Null);
                    send(json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":current_session.clone(),"update":{
                        "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Built it."}}}}));
                    send(json!({"jsonrpc":"2.0","id":prompt,"result":{"stopReason":"end_turn"}}));
                }
                _ => send(json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})),
            }
        }
    }

    fn read_requests(dir: &Path) -> Vec<Value> {
        std::fs::read_to_string(dir.join("requests.jsonl")).unwrap_or_default().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn stand_in_conversation(dir: &Path, mode: &'static str, resume: Option<String>) -> crate::cli_agents::AcpConversation {
        stand_in_conversation_with_access(dir, mode, resume, Access::Build)
    }

    fn stand_in_conversation_with_access(dir: &Path, mode: &'static str, resume: Option<String>, access: Access) -> crate::cli_agents::AcpConversation {
        let exe = std::env::current_exe().unwrap();
        let args = ["--exact", "--test-threads=1", "--nocapture", "cli_agents::adapters::vibe::tests::acp_stand_in_child"].map(String::from).to_vec();
        let mcp = McpCommand { command: "craft-anything-cli".into(), args: vec!["mcp".into(), "--project".into(), dir.display().to_string()], notes: None };
        crate::cli_agents::AcpConversation::new("Vibe test", "vibe", exe.display().to_string(), args, dir.into(), mcp, resume)
            .with_adapter(Arc::new(StandIn { dir: dir.to_path_buf(), mode }))
            .with_access(access)
    }

    /// Poll until the turn ends, allowing every permission request once, as a person would.
    fn finish(conversation: &mut dyn Conversation) -> Vec<AgentEvent> {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let mut all = Vec::new();
        while !all.iter().any(|event| matches!(event, AgentEvent::TurnDone { .. })) {
            assert!(std::time::Instant::now() < deadline, "no TurnDone: {all:?}");
            for event in conversation.poll() {
                if let AgentEvent::ConsentNeeded { call_id, .. } = &event {
                    conversation.answer_consent(call_id, true);
                }
                all.push(event);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        all
    }

    #[test]
    fn stop_starts_fresh_and_a_finished_session_can_resume() {
        let dir = tempfile::tempdir().unwrap();
        let mut conversation = stand_in_conversation(dir.path(), "ask", None);
        conversation.send("hold");
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !read_requests(dir.path()).iter().any(|request| request.get("method").and_then(Value::as_str) == Some("session/prompt")) {
            assert!(std::time::Instant::now() < deadline, "no session/prompt reached the stand-in: {:?}", read_requests(dir.path()));
            conversation.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        conversation.stop();
        let stopped = finish(&mut conversation);
        assert!(!stopped.iter().any(|event| matches!(event, AgentEvent::Error { .. })), "{stopped:?}");
        assert!(stopped.iter().any(|event| matches!(event, AgentEvent::Status { text } if text == "Stopped.")), "{stopped:?}");
        assert!(!conversation.is_busy() && conversation.session_id().is_none());

        let long = format!("next {}", "x".repeat(40_000));
        conversation.send(&long);
        let events = finish(&mut conversation);
        assert!(!events.iter().any(|event| matches!(event, AgentEvent::Error { .. })), "{events:?}");
        assert!(events.iter().any(|event| matches!(event, AgentEvent::TextDelta { text } if text == "Built it.")), "{events:?}");
        // The permission request carried only the id; the title came from the tool_call update.
        assert!(
            events.iter().any(|event| matches!(event, AgentEvent::ConsentNeeded { title, .. } if title == "bash: echo shape-test")),
            "the correlated title reaches the approval card: {events:?}"
        );
        assert_eq!(conversation.session_id().as_deref(), Some("s-2"));

        let requests = read_requests(dir.path());
        let methods: Vec<&str> = requests.iter().map(|request| request.get("method").and_then(Value::as_str).unwrap_or_default()).collect();
        // The last line is the host's answer to the permission request: an id, no method.
        assert_eq!(
            methods,
            ["stand-in-start", "initialize", "session/new", "session/prompt", "stand-in-start", "initialize", "session/new", "session/prompt", ""]
        );
        let answer = requests.last().unwrap();
        assert_eq!(answer["id"], json!("perm-1"));
        assert!(answer.get("result").is_some(), "the permission answer reached the stand-in: {answer}");
        assert!(!methods.iter().any(|method| matches!(*method, "session/cancel" | "session/load")));
        // The server travels in the environment, so every session list is empty.
        for request in requests.iter().filter(|request| matches!(request.get("method").and_then(Value::as_str), Some("session/new") | Some("session/load"))) {
            assert_eq!(request["params"]["mcpServers"], json!([]), "no session-list server that 3.2.7 ignores: {request}");
        }
        // The child received the forced ask policy and the JSON server list.
        let starts: Vec<&Value> = requests.iter().filter(|request| request.get("method").and_then(Value::as_str) == Some("stand-in-start")).collect();
        assert_eq!(starts.len(), 2, "one process per fresh session");
        for start in starts {
            let env = start["env"].as_array().unwrap();
            let get = |key: &str| env.iter().find(|entry| entry[0] == json!(key)).map(|entry| entry[1].as_str().unwrap_or_default().to_string());
            assert_eq!(get("VIBE_DEFAULT_APPROVAL_POLICY").as_deref(), Some("ask"));
            assert_eq!(get("VIBE_ENABLE_AUTO_APPROVE").as_deref(), Some("false"));
            let servers: Value = serde_json::from_str(&get("VIBE_MCP_SERVERS").expect("server list")).unwrap();
            assert_eq!(servers[0]["name"], MCP_NAME);
            assert_eq!(servers[0]["transport"], "stdio");
            assert!(servers[0]["args"].as_array().is_some_and(|args| args.iter().any(|arg| arg == "--project")));
        }
        let prompts: Vec<&str> = requests
            .iter()
            .filter(|request| request.get("method").and_then(Value::as_str) == Some("session/prompt"))
            .map(|request| request.pointer("/params/prompt/0/text").and_then(Value::as_str).unwrap_or_default())
            .collect();
        assert_eq!(prompts.len(), 2);
        assert!(prompts[1].ends_with(&long), "the whole long message reaches the fresh session");

        drop(conversation);
        let mut resumed = stand_in_conversation(dir.path(), "ask", Some("s-2".into()));
        resumed.send("after resume");
        let events = finish(&mut resumed);
        assert!(!events.iter().any(|event| matches!(event, AgentEvent::Error { .. })), "{events:?}");
        assert!(events.iter().any(|event| matches!(event, AgentEvent::TextDelta { text } if text == "Built it.")), "{events:?}");

        let requests = read_requests(dir.path());
        let methods: Vec<&str> = requests.iter().map(|request| request.get("method").and_then(Value::as_str).unwrap_or_default()).collect();
        assert_eq!(&methods[9..], ["stand-in-start", "initialize", "session/load", "session/prompt", ""]);
        assert_eq!(requests.last().unwrap()["id"], json!("perm-1"));
        let load = requests.iter().find(|request| request.get("method").and_then(Value::as_str) == Some("session/load")).unwrap();
        assert_eq!(load.pointer("/params/sessionId").and_then(Value::as_str), Some("s-2"));
        assert_eq!(load["params"]["mcpServers"], json!([]));
    }

    #[test]
    fn a_session_outside_ask_fails_closed_before_any_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let mut conversation = stand_in_conversation(dir.path(), "auto", None);
        conversation.send("build it");
        let events = finish(&mut conversation);
        assert!(
            events.iter().any(|event| matches!(event, AgentEvent::Error { message, .. } if message.contains("approval mode"))),
            "the mode refusal is reported: {events:?}"
        );
        assert!(!events.iter().any(|event| matches!(event, AgentEvent::TextDelta { .. })), "nothing ran: {events:?}");
        let requests = read_requests(dir.path());
        assert!(!requests.iter().any(|request| request.get("method").and_then(Value::as_str) == Some("session/prompt")), "no prompt was sent: {requests:?}");
        assert!(!requests.iter().any(|request| request.get("method").and_then(Value::as_str) == Some("session/request_permission")));
    }

    #[test]
    fn a_provider_retry_flood_fails_the_turn() {
        let dir = tempfile::tempdir().unwrap();
        let mut conversation = stand_in_conversation(dir.path(), "ask", None);
        conversation.send("retry-flood");
        let events = finish(&mut conversation);
        assert!(
            events.iter().any(|event| matches!(event, AgentEvent::Error { message, .. } if message.contains("retrying"))),
            "the retry breaker is reported: {events:?}"
        );
        assert!(!events.iter().any(|event| matches!(event, AgentEvent::TextDelta { .. })), "nothing ran: {events:?}");
    }

    /// A restricted mode's env reaches the spawned process exactly as the mode mapping defines
    /// it, and the session still opens with an empty server list under the mode guard.
    #[test]
    fn a_question_mode_run_restricts_native_tools_in_the_process_env() {
        let dir = tempfile::tempdir().unwrap();
        let mut conversation = stand_in_conversation_with_access(dir.path(), "ask", None, Access::Question);
        conversation.send("read only please");
        let events = finish(&mut conversation);
        assert!(!events.iter().any(|event| matches!(event, AgentEvent::Error { .. })), "{events:?}");
        let requests = read_requests(dir.path());
        let start = requests.iter().find(|request| request.get("method").and_then(Value::as_str) == Some("stand-in-start")).unwrap();
        let env = start["env"].as_array().unwrap();
        let get = |key: &str| env.iter().find(|entry| entry[0] == json!(key)).map(|entry| entry[1].as_str().unwrap_or_default().to_string());
        assert_eq!(get("VIBE_DEFAULT_APPROVAL_POLICY").as_deref(), Some("ask"));
        assert_eq!(get("VIBE_ENABLE_AUTO_APPROVE").as_deref(), Some("false"));
        let disabled: Value = serde_json::from_str(&get("VIBE_DISABLED_TOOLS").expect("disabled list")).expect("JSON array");
        let list: Vec<&str> = disabled.as_array().unwrap().iter().filter_map(Value::as_str).collect();
        assert!(list.contains(&"bash") && list.contains(&"write_file") && list.contains(&"edit"), "writing and shell are disabled: {list:?}");
        assert!(!list.contains(&"read_file"), "a question keeps read_file: {list:?}");
        for tool in ["cron", "create_goal", "update_goal", "compact_context", "unified_harness_scratchpad"] {
            assert!(list.contains(&tool), "core side-effect channel {tool} is disabled: {list:?}");
        }
        let never: Value = serde_json::from_str(&get("VIBE_TOOLS").expect("never map")).expect("JSON object");
        assert_eq!(never["bash"]["permission"], "never");
        assert_eq!(get("VIBE_OUTSIDE_WORKDIR").as_deref(), Some("deny"));
        assert_eq!(get("VIBE_ENABLE_MCP").as_deref(), Some("false"), "no tool server in a question");
        assert_eq!(get("VIBE_MCP_SERVERS").as_deref(), Some("[]"), "the saved global list cannot load either");
        let new = requests.iter().find(|request| request.get("method").and_then(Value::as_str) == Some("session/new")).unwrap();
        assert_eq!(new["params"]["mcpServers"], json!([]), "the session list stays empty");
    }
}
