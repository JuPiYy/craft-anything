use super::super::*;
use super::check_worker;
use craft_anything_engine::workspace::{ActionKind, Approval};
use serde_json::json;

/// The checks a scripted kind returns. A failed check that cannot be refined models a missing
/// measurement oracle: another builder turn cannot supply the evidence the check needs.
#[derive(Clone, Copy)]
enum CheckBehavior {
    Pass,
    FailWithoutRefinement,
}

struct ScriptedCheck(CheckBehavior);

impl Check for ScriptedCheck {
    fn id(&self) -> &'static str {
        "scripted"
    }

    fn can_refine(&self, _result: &CheckResult) -> bool {
        matches!(self.0, CheckBehavior::Pass)
    }

    fn run(&self, cx: &mut CheckCx) -> Result<CheckResult, ToolError> {
        let passed = matches!(self.0, CheckBehavior::Pass);
        Ok(CheckResult::new(self.id(), cx.round, passed, if passed { "Fine." } else { "The measurement oracle is missing." }))
    }
}

struct ScriptedKind(CheckBehavior);

impl TargetKind for ScriptedKind {
    fn id(&self) -> &'static str {
        "scripted-autonomous"
    }

    fn words(&self) -> KindWords {
        KindWords { button: "Open", icon: "box", ready: "Ready", change_hint: "Ask" }
    }

    fn detect(&self, _cx: &DetectCx) -> Option<u32> {
        Some(1000)
    }

    fn default_stack(&self, _cx: &DetectCx) -> &'static str {
        "Scripted stack"
    }

    fn goal(&self) -> &'static str {
        "a scripted thing"
    }

    fn checks(&self, _ws: &Workspace) -> Vec<Box<dyn Check>> {
        vec![Box::new(ScriptedCheck(self.0))]
    }
}

/// A process-free coding-agent conversation. Every send changes app/, as real autonomous work
/// should, so the existing unchanged-turn guard does not hide the loop behavior under test.
struct ScriptedBuilder {
    app: PathBuf,
    prompts: Arc<Mutex<Vec<String>>>,
    pending: Option<String>,
    turn: usize,
    stop_on_autonomous: bool,
    cancel_on_autonomous: Option<CancelToken>,
}

impl ScriptedBuilder {
    fn new(app: PathBuf, prompts: Arc<Mutex<Vec<String>>>) -> Self {
        Self { app, prompts, pending: None, turn: 0, stop_on_autonomous: false, cancel_on_autonomous: None }
    }
}

impl Conversation for ScriptedBuilder {
    fn send(&mut self, text: &str) {
        self.turn += 1;
        self.prompts.lock().unwrap().push(text.to_string());
        std::fs::create_dir_all(&self.app).unwrap();
        std::fs::write(self.app.join(format!("turn-{}.txt", self.turn)), "changed").unwrap();
        let autonomous = text.contains("The autonomous session is still running.");
        if autonomous && let Some(stop) = &self.cancel_on_autonomous {
            stop.cancel();
        }
        self.pending = Some(if autonomous && self.stop_on_autonomous { NO_MORE_WORK.into() } else { "Done.".into() });
    }

    fn poll(&mut self) -> Vec<AgentEvent> {
        let Some(text) = self.pending.take() else { return Vec::new() };
        vec![
            AgentEvent::TextDelta { text },
            AgentEvent::TurnDone {
                backend: "scripted".into(),
                input_tokens: 1,
                output_tokens: 1,
                tokens_unknown: false,
                cost_usd: None,
                cost_is_estimate: false,
            },
        ]
    }

    fn session_id(&self) -> Option<String> {
        Some("scripted-session".into())
    }

    fn answer_consent(&mut self, _call_id: &str, _allow: bool) {}

    fn stop(&mut self) {}

    fn is_busy(&self) -> bool {
        self.pending.is_some()
    }
}

struct RunFixture {
    _dir: tempfile::TempDir,
    ws: Workspace,
    worker: Worker,
    entry: crate::BackendEntry,
    prompts: Arc<Mutex<Vec<String>>>,
}

fn fixture(target: TargetRef, deep: bool, awaiting_check: bool) -> RunFixture {
    let dir = tempfile::tempdir().unwrap();
    // A local target stays nonexistent: the decompile-reminder test must not open a real target.
    let mut ws = Workspace::create(dir.path(), "Autonomous", "Build a thing", target).unwrap();
    ws.manifest.stack = "Scripted stack".into();
    ws.manifest.agent_session = Some("session-1".into());
    ws.manifest.agent_session_by = Some("scripted".into());
    ws.manifest.agent_session_deep = Some(deep);
    ws.manifest.capture_deep = Some(deep);
    ws.manifest.awaiting_check = awaiting_check;
    ws.save().unwrap();
    std::fs::create_dir_all(ws.capture_dir()).unwrap();
    std::fs::create_dir_all(ws.app_dir()).unwrap();
    let worker = check_worker(&ws, deep);
    let entry = crate::BackendEntry {
        config: crate::BackendConfig {
            name: "Scripted".into(),
            kind: BackendKind::AgentCli,
            model: "scripted".into(),
            base_url: None,
            ssh_host: None,
            enabled: true,
        },
        options: Default::default(),
    };
    RunFixture { _dir: dir, ws, worker, entry, prompts: Arc::default() }
}

fn run_fixture(
    mut fixture: RunFixture,
    check: CheckBehavior,
    opts: RunOptions,
    stop_on_autonomous: bool,
    cancel_on_autonomous: bool,
) -> (Result<String, ToolError>, Vec<String>, Workspace) {
    let mut builder = ScriptedBuilder::new(fixture.ws.app_dir(), Arc::clone(&fixture.prompts));
    builder.stop_on_autonomous = stop_on_autonomous;
    if cancel_on_autonomous {
        builder.cancel_on_autonomous = Some(fixture.worker.stop.clone());
    }
    let mut kinds = KindRegistry::built_in();
    kinds.register(Arc::new(ScriptedKind(check)));
    let opts = RunOptions { kinds, continuing: true, max_rounds: 0, ..opts };
    let result =
        fixture.worker.run_inner(&mut fixture.ws, (fixture.entry, None), None, KeptHistory { in_mode: true, elsewhere: false }, &opts, Some(Box::new(builder)));
    let prompts = fixture.prompts.lock().unwrap().clone();
    (result, prompts, fixture.ws)
}

#[test]
fn autonomous_mode_runs_the_initial_attempt_plus_its_bounded_continuations() {
    let fixture = fixture(TargetRef::None, true, false);
    let (result, prompts, ws) =
        run_fixture(fixture, CheckBehavior::Pass, RunOptions { autonomous: true, autonomous_turn_limit: Some(2), ..RunOptions::default() }, false, false);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(prompts.len(), 3, "the initial attempt plus two continuations: {prompts:?}");
    assert_eq!(ws.manifest.checks.len(), 3, "every attempt is checked once");
    assert_eq!(ws.manifest.status, Status::Ready);
    assert!(ws.manifest.note.contains("2 additional turn(s)"), "{}", ws.manifest.note);
}

#[test]
fn autonomous_limit_zero_runs_only_the_initial_attempt() {
    let fixture = fixture(TargetRef::None, true, false);
    let (result, prompts, ws) =
        run_fixture(fixture, CheckBehavior::Pass, RunOptions { autonomous: true, autonomous_turn_limit: Some(0), ..RunOptions::default() }, false, false);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(prompts.len(), 1);
    assert!(ws.manifest.note.contains("0 additional turn(s)"), "{}", ws.manifest.note);
}

#[test]
fn autonomous_mode_stops_on_the_exact_no_more_work_reply() {
    let fixture = fixture(TargetRef::None, true, false);
    let (result, prompts, ws) = run_fixture(fixture, CheckBehavior::Pass, RunOptions { autonomous: true, ..RunOptions::default() }, true, false);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(prompts.len(), 2, "the stop reply ends an unbounded session after one continuation");
    assert!(ws.manifest.note.contains("no meaningful safe task remains"), "{}", ws.manifest.note);
}

#[test]
fn autonomous_mode_keeps_the_manual_stop_guard() {
    let fixture = fixture(TargetRef::None, true, false);
    let (result, prompts, _) = run_fixture(fixture, CheckBehavior::Pass, RunOptions { autonomous: true, ..RunOptions::default() }, false, true);
    assert_eq!(result.as_ref().unwrap_err().code, ErrorCode::Cancelled, "{result:?}");
    assert_eq!(prompts.len(), 2, "Pause stops the autonomous follow-up turn");
}

#[test]
fn autonomous_mode_does_not_continue_a_failed_unrefinable_check() {
    let fixture = fixture(TargetRef::None, true, false);
    let (result, prompts, _) =
        run_fixture(fixture, CheckBehavior::FailWithoutRefinement, RunOptions { autonomous: true, ..RunOptions::default() }, false, false);
    assert!(result.as_ref().unwrap_err().message.contains("isn't working yet"), "{result:?}");
    assert_eq!(prompts.len(), 1, "a broken build never buys an autonomous continuation");
}

#[test]
fn autonomous_stop_is_not_overridden_by_a_pending_decompile_reminder() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original").join("program.exe");
    let fixture = fixture(TargetRef::Local { path: original }, true, true);
    let (result, prompts, ws) = run_fixture(fixture, CheckBehavior::Pass, RunOptions { autonomous: true, ..RunOptions::default() }, true, false);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(prompts.len(), 1, "the check-only resume sends only the autonomous prompt: {prompts:?}");
    assert!(prompts[0].contains("The autonomous session is still running."));
    assert!(!prompts.iter().any(|prompt| prompt.to_lowercase().contains("decompil")), "the stop reply is not overridden: {prompts:?}");
    assert!(ws.manifest.note.contains("no meaningful safe task remains"), "{}", ws.manifest.note);
}

#[test]
fn autonomous_mode_is_off_by_default() {
    let fixture = fixture(TargetRef::None, true, false);
    let (result, prompts, ws) = run_fixture(fixture, CheckBehavior::Pass, RunOptions::default(), false, false);
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(prompts.len(), 1);
    assert!(!ws.manifest.note.contains("Autonomous session"), "{}", ws.manifest.note);
}

fn backend(kind: BackendKind, model: &str) -> crate::BackendEntry {
    crate::BackendEntry {
        config: crate::BackendConfig { name: model.into(), kind, model: model.into(), base_url: None, ssh_host: None, enabled: true },
        options: Default::default(),
    }
}

#[test]
fn autonomous_validation_refuses_only_the_unsupported_combinations() {
    let api = backend(BackendKind::OpenaiCompatible, "api");
    let error = validate_autonomous_options(&RunOptions { autonomous: true, ..RunOptions::default() }, &api, false).unwrap_err();
    assert!(error.message.contains("Autonomous mode currently supports"), "{error:?}");

    let native = backend(BackendKind::AgentCli, "native");
    let error = validate_autonomous_options(&RunOptions { auto_approve: true, ..RunOptions::default() }, &native, false).unwrap_err();
    assert!(error.message.contains("YOLO auto-approve"), "{error:?}");

    let mut remote = backend(BackendKind::AgentCli, "vibe");
    remote.config.ssh_host = Some("another-computer".into());
    remote.options.command = Some("vibe-acp".into());
    let error = validate_autonomous_options(&RunOptions { auto_approve: true, ..RunOptions::default() }, &remote, false).unwrap_err();
    assert!(error.message.contains("local ACP"), "{error:?}");

    let mut local = backend(BackendKind::AgentCli, "vibe");
    local.options.command = Some("vibe-acp".into());
    validate_autonomous_options(&RunOptions { autonomous: true, auto_approve: true, ..RunOptions::default() }, &local, false).unwrap();
    let error = validate_autonomous_options(&RunOptions { autonomous: true, ..RunOptions::default() }, &local, true).unwrap_err();
    assert!(error.message.contains("without a separate API builder or extractor"), "{error:?}");
}

#[test]
fn acp_capability_matches_the_local_transport_and_program_route() {
    let adapters = crate::cli_agents::AgentAdapters::built_in();
    let mut entry = backend(BackendKind::AgentCli, "vibe");
    entry.options.command = Some("vibe-acp".into());
    assert!(crate::cli_agents::backend_supports_acp(&entry.config, &entry.options, &adapters));
    entry.config.ssh_host = Some("another-computer".into());
    assert!(!crate::cli_agents::backend_supports_acp(&entry.config, &entry.options, &adapters));
    entry.config.ssh_host = None;
    entry.options.acp = Some(false);
    assert!(!crate::cli_agents::backend_supports_acp(&entry.config, &entry.options, &adapters));
}

#[test]
fn yolo_never_falls_back_to_a_native_conversation() {
    let entry = backend(BackendKind::AgentCli, "native");
    let spec = || crate::cli_agents::CliSpec::new(entry.config.clone(), entry.options.clone(), true, None);
    let approver: crate::cli_agents::acp::Approver = Arc::new(|_, _| false);
    let error = crate::cli_agents::builder_conversation_checked(spec(), approver.clone(), true).err().unwrap();
    assert!(error.message.contains("would use its native CLI runner"), "{error:?}");
    assert!(crate::cli_agents::builder_conversation_checked(spec(), approver, false).is_ok(), "the ordinary native path is unchanged");
}

fn outside_write(dir: &tempfile::TempDir) -> serde_json::Value {
    json!({"file_path": dir.path().join("outside.txt").display().to_string()})
}

/// Call an approver without letting a policy regression block the test process indefinitely.
fn approved_within(worker: &Worker, ws: &Workspace, yolo: bool, tool: &'static str, input: serde_json::Value) -> bool {
    let approve = worker.approver(ws, yolo);
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = std::thread::spawn(move || tx.send(approve(tool, &input)).unwrap());
    match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(answer) => {
            asked.join().unwrap();
            answer
        }
        Err(error) => {
            worker.stop.cancel();
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
            panic!("the approver did not finish within the test timeout: {error}");
        }
    }
}

#[test]
fn yolo_allows_a_routine_write_but_manual_mode_still_asks() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::create(&dir.path().join("projects"), "Approvals", "Build a thing", TargetRef::None).unwrap();
    let worker = check_worker(&ws, true);
    worker.engine.session().settings.auto_mode = false;
    let input = outside_write(&dir);
    assert!(approved_within(&worker, &ws, true, "Write", input.clone()), "YOLO answers the routine request through Auto policy");

    let manual = worker.approver(&ws, false);
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = std::thread::spawn(move || tx.send(manual("Write", &input)).unwrap());
    let inbox = Inbox::new(ws.inbox_dir());
    let began = std::time::Instant::now();
    let (id, title) = loop {
        if let Some(request) = inbox.pending().first() {
            break (request.id.clone(), request.title.clone());
        }
        if began.elapsed() > std::time::Duration::from_secs(5) {
            worker.stop.cancel();
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
            panic!("manual mode did not show an approval card");
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert!(title.contains("outside the project"), "the card is for this write: {title}");
    inbox.answer(&id, &Answer { allow: Some(false), text: Some("No".into()), ..Default::default() }).unwrap();
    assert!(!rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap(), "the person's No denies the write");
    asked.join().unwrap();
}

#[test]
fn yolo_keeps_explicit_refusals_and_publish_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = Workspace::create(&dir.path().join("projects"), "Approvals", "Build a thing", TargetRef::None).unwrap();
    ws.set_person(|manifest| {
        manifest.approvals.insert(ActionKind::OutsideFiles, Approval::Refuse);
    })
    .unwrap();
    let worker = check_worker(&ws, true);
    worker.engine.session().settings.auto_mode = false;
    assert!(!approved_within(&worker, &ws, true, "Write", outside_write(&dir)), "the project's explicit Refuse wins over YOLO");
    assert!(!approved_within(&worker, &ws, true, "Bash", json!({"command": "git push origin main"})), "publishing stays refused in Auto policy");
}

#[test]
fn yolo_does_not_override_clean_room() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original");
    std::fs::create_dir_all(&original).unwrap();
    std::fs::write(original.join("data.ini"), b"original").unwrap();
    let ws = Workspace::create(&dir.path().join("projects"), "Approvals", "Recreate this program", TargetRef::Local { path: original.clone() }).unwrap();
    let worker = check_worker(&ws, false);
    worker.engine.session().settings.auto_mode = false;
    let read = json!({"file_path": original.join("data.ini").display().to_string()});
    assert!(!approved_within(&worker, &ws, true, "Read", read), "Clean room refuses the original before Auto policy");
}
