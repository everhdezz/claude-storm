use std::path::PathBuf;

use tauri::test::MockRuntime;

use super::verify::{checks_for, run_check};
use super::*;
use crate::mcp::tests::app_with_session;
use crate::sessions::manager::{is_consult, worktree_dir};
use crate::sessions::worktree;

fn task(id: &str, session: &Session) -> PlanTask {
    let now = Utc::now();
    let value = json!({
        "id": id, "projectId": session.project_id, "title": format!("Plan {id}"), "originSessionId": session.id,
        "repoIds": session.repo_ids, "permissionMode": "auto", "status": "queued", "ready": true, "createdAt": now,
    });
    serde_json::from_value(value).expect("only the essential fields are required")
}

fn repo(name: &str) -> RepoFacts {
    RepoFacts { name: name.into(), git: true, bytes: 1000, ..Default::default() }
}

fn auto(repos: &[RepoFacts], free: Option<u64>) -> Decision {
    decide(PlaceChoice::Auto, WorktreePolicy::Auto, repos, None, free)
}

fn starts(decision: &Decision, place: PlaceChoice) -> bool {
    matches!(decision, Decision::Start(p, _) if *p == place)
}

#[test]
fn picks_the_main_folder_unless_a_worktree_is_needed_and_affordable() {
    let gib = 1024 * 1024 * 1024;
    let busy = || RepoFacts { busy: true, ..repo("api") };
    assert!(starts(&auto(&[repo("api")], None), PlaceChoice::Main));
    assert!(starts(&auto(&[busy()], Some(100 * gib)), PlaceChoice::Worktree));
    // Busy, but a worktree would not do: it waits for the main folder.
    for facts in [
        RepoFacts { godot: true, ..busy() },
        RepoFacts { git: false, ..busy() },
        RepoFacts { needs_uncommitted: true, ..busy() },
        RepoFacts { bytes: 3 * gib, ..busy() },
    ] {
        assert!(matches!(auto(&[facts.clone()], Some(100 * gib)), Decision::Wait(_)), "{facts:?}");
    }
    assert!(matches!(auto(&[busy()], Some(20 * gib)), Decision::Wait(_)));
    // A Godot repo that nobody uses is edited in place, and it does not stop plans of other repos.
    assert!(starts(&auto(&[RepoFacts { godot: true, ..repo("game") }], None), PlaceChoice::Main));
}

#[test]
fn the_user_and_the_project_policy_win_over_the_automatic_choice() {
    let busy = [RepoFacts { busy: true, ..repo("api") }];
    let free = [repo("api")];
    assert!(matches!(decide(PlaceChoice::Auto, WorktreePolicy::Never, &busy, None, None), Decision::Wait(_)));
    assert!(starts(&decide(PlaceChoice::Auto, WorktreePolicy::Always, &free, None, None), PlaceChoice::Worktree));
    assert!(starts(&decide(PlaceChoice::Worktree, WorktreePolicy::Never, &busy, None, None), PlaceChoice::Worktree));
    assert!(matches!(decide(PlaceChoice::Main, WorktreePolicy::Always, &busy, None, None), Decision::Wait(_)));
    // Nothing starts next to a plan that changes the same files.
    assert!(matches!(decide(PlaceChoice::Worktree, WorktreePolicy::Always, &free, Some("Other"), None), Decision::Wait(_)));
}

#[test]
fn reads_title_files_and_account_errors() {
    let root = std::env::temp_dir().join(format!("claude-storm-plan-text-{}", std::process::id()));
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/a.rs"), "").unwrap();
    let repo: Repo = serde_json::from_value(json!({ "id": "r", "name": "web", "path": root, "framework": "generic", "packageManager": null, "port": null })).unwrap();
    let text = "intro\n# Plan: Login nuevo\nToca `src/a.rs`, web/src/a.rs y src/missing.rs";
    assert_eq!(title_of(text).as_deref(), Some("Login nuevo"));
    assert_eq!(title_of("# 2FA en el login").as_deref(), Some("2FA en el login"));
    assert_eq!(title_of("# Plan\n\n1. Crear `a.txt`\n2. Probar").as_deref(), Some("Crear a.txt"));
    assert_eq!(title_of("# Plan"), None);
    assert_eq!(files_in_text(text, &[&repo]), vec![PlanFile { repo_id: "r".into(), path: "src/a.rs".into() }]);
    assert!(is_account_problem("Failed to authenticate: this login reached its time limit"));
    assert!(is_account_problem("You've hit your session limit · resets 3pm"));
    assert!(!is_account_problem("error TS2304: Cannot find name 'foo'"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_restart_pauses_the_queue_and_keeps_approvals_visible() {
    let root = temp("restart");
    let (app, id) = app_with_session(&root, 0);
    let store = app.state::<Store>();
    let session = store.session(&id).unwrap();
    store
        .write(|d| {
            d.plans.push(PlanTask { ready: false, ..task("a", &session) });
            d.plans.push(PlanTask { status: PlanStatus::Running, ..task("b", &session) });
            d.sessions[0].implement_next = true;
            d.sessions[0].permission_mode = "plan".into();
            Ok(())
        })
        .unwrap();
    let again = Store::load(root.join("data")).unwrap();
    assert!(plan(&again, "a").unwrap().ready);
    assert_eq!(plan(&again, "b").unwrap().status, PlanStatus::NeedsYou);
    assert!(again.project("p").unwrap().queue_paused);
    // An approved plan that never started waits as a message: nothing runs by surprise.
    let session = again.session(&id).unwrap();
    assert!(!session.implement_next);
    assert_eq!((session.pending.len(), session.permission_mode.as_str()), (1, "acceptEdits"));
    let _ = std::fs::remove_dir_all(root);
}

fn temp(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("claude-storm-plans-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    root
}

/// A committed repo whose tests are `test_command`, and a running plan that reported it is done.
fn finished_plan(name: &str, test_command: Option<&str>, isolated: bool, fixes: u8) -> (tauri::App<MockRuntime>, PathBuf, PathBuf) {
    let root = temp(name);
    let (app, id) = app_with_session(&root, 0);
    let main = root.join("repo");
    for args in [&["config", "user.email", "t@t"][..], &["config", "user.name", "t"], &["checkout", "-q", "-b", "main"]] {
        run_git(&main, args).unwrap();
    }
    std::fs::write(main.join("a.txt"), "one\n").unwrap();
    std::fs::write(main.join("b.txt"), "one\n").unwrap();
    run_git(&main, &["add", "."]).unwrap();
    run_git(&main, &["commit", "-qm", "init"]).unwrap();
    let store = app.state::<Store>();
    store
        .write(|d| {
            d.projects[0].repos[0].commands = test_command
                .map(|c| RepoCommand { id: "t".into(), label: "test".into(), command: c.into(), long_running: false })
                .into_iter()
                .collect();
            Ok(())
        })
        .unwrap();
    let mut session = store.session(&id).unwrap();
    let mut work = main.clone();
    let start = snapshot(&main).unwrap();
    if isolated {
        session.mode = SessionMode::Isolated;
        let made = worktree::create_for_session(&store.dir(), &store.project("p").unwrap(), &session).unwrap();
        session = store
            .update_session(&id, |s| {
                s.mode = SessionMode::Isolated;
                s.branch = Some(made.branch);
                s.base_branches = made.base_branches;
            })
            .unwrap();
        work = worktree_dir(&store.dir(), &session, "web");
    }
    store.update_session(&id, |s| s.plan_id = Some("x".into())).unwrap();
    let place = if isolated { PlaceChoice::Worktree } else { PlaceChoice::Main };
    store
        .write(|d| {
            d.plans.push(PlanTask {
                status: PlanStatus::Running,
                reported_done: true,
                session_id: Some(id.clone()),
                place: Some(place),
                fix_attempts: fixes,
                snapshots: if isolated { HashMap::new() } else { HashMap::from([("r".to_string(), PlanSnapshot { start, end: None })]) },
                ..task("x", &session)
            });
            Ok(())
        })
        .unwrap();
    (app, main, work)
}

/// Ends the chat's turn and waits for the verdict.
async fn end_turn(app: &tauri::App<MockRuntime>) -> PlanTask {
    let store = app.state::<Store>();
    let session = plan(&store, "x").unwrap().session_id.unwrap();
    turn_ended(app.handle(), &session, Outcome::Finished);
    settled(app).await
}

async fn settled(app: &tauri::App<MockRuntime>) -> PlanTask {
    for _ in 0..400 {
        let now = plan(&app.state::<Store>(), "x").unwrap();
        if now.status != PlanStatus::Running || now.waiting.is_some() {
            return now;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("no verdict");
}

#[tokio::test]
async fn merges_a_worktree_only_when_its_tests_pass() {
    // The test sees the plan's change and what reached main meanwhile.
    let (app, main, work) = finished_plan("pass", Some("grep -q two a.txt && grep -q two b.txt"), true, 0);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    std::fs::write(main.join("b.txt"), "two\n").unwrap();
    run_git(&main, &["commit", "-qam", "other work"]).unwrap();
    std::fs::write(main.join("mine.txt"), "uncommitted, unrelated").unwrap();
    let done = end_turn(&app).await;
    assert_eq!((done.status, done.note.clone()), (PlanStatus::Done, None));
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "two\n");
    assert!(main.join("mine.txt").exists() && !work.exists(), "the user's file stays and the worktree goes");
    let store = app.state::<Store>();
    let session = store.session(done.session_id.as_deref().unwrap()).unwrap();
    assert_eq!(session.branch, None);
    let diff = recorded_diff(&store, &session, "r", &main).unwrap().unwrap();
    assert!(diff.contains("a.txt") && !diff.contains("b.txt"), "{diff}");
}

#[tokio::test]
async fn leaves_for_review_what_it_cannot_prove() {
    // No tests.
    let (app, main, work) = finished_plan("untested", None, true, 0);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    assert_eq!(end_turn(&app).await.status, PlanStatus::Review);
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "one\n");
    // The user reviewed it and merges it by hand.
    crate::commands::plans::plan_action(app.handle().clone(), "x".into(), crate::commands::plans::PlanAction::Integrate).await.unwrap();
    assert_eq!(settled(&app).await.status, PlanStatus::Done);
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "two\n");

    // Tests that keep failing after the chance to fix them.
    let (app, main, work) = finished_plan("failing", Some("echo broken; exit 3"), true, 1);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    let review = end_turn(&app).await;
    assert!(review.status == PlanStatus::Review && review.note.unwrap().contains("broken"));
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "one\n");

    // The user has uncommitted changes in the same file.
    let (app, main, work) = finished_plan("dirty", Some("true"), true, 0);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    std::fs::write(main.join("a.txt"), "mine\n").unwrap();
    assert_eq!(end_turn(&app).await.status, PlanStatus::Review);
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "mine\n");
    assert!(work.exists());

    // Conflicts its chat could not solve: the main checkout is never left half merged.
    let (app, main, work) = finished_plan("conflict", Some("true"), true, 2);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    std::fs::write(main.join("a.txt"), "three\n").unwrap();
    run_git(&main, &["commit", "-qam", "other work"]).unwrap();
    let review = end_turn(&app).await;
    assert!(review.status == PlanStatus::Review && review.note.unwrap().contains("a.txt"));
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "three\n");
    assert!(dirty_paths(&main).is_empty());
}

#[tokio::test]
async fn waits_to_merge_while_the_main_folder_is_in_use() {
    let (app, main, work) = finished_plan("busy", Some("true"), true, 0);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    let store = app.state::<Store>();
    store
        .write(|d| {
            let chat = Session { id: "other".into(), mode: SessionMode::Direct, status: SessionStatus::Working, plan_id: None, ..d.sessions[0].clone() };
            d.sessions.push(chat);
            Ok(())
        })
        .unwrap();
    let waiting = end_turn(&app).await;
    assert_eq!((waiting.status, waiting.phase), (PlanStatus::Running, Some(PlanPhase::Merging)));
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "one\n");
    store.update_session("other", |s| s.status = SessionStatus::Done).unwrap();
    tick(app.handle());
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(settled(&app).await.status, PlanStatus::Done);
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "two\n");
}

#[tokio::test]
async fn in_the_main_folder_it_only_tests_and_never_commits() {
    let (app, main, _) = finished_plan("main", Some("grep -q two a.txt"), false, 0);
    let before = head(&main);
    std::fs::write(main.join("a.txt"), "two\n").unwrap();
    assert_eq!(end_turn(&app).await.status, PlanStatus::Done);
    assert_eq!((head(&main), dirty_paths(&main)), (before, vec!["a.txt".to_string()]));

    // Failing there holds the repo until the user acts.
    let (app, main, _) = finished_plan("main-fails", Some("false"), false, 1);
    std::fs::write(main.join("a.txt"), "two\n").unwrap();
    assert_eq!(end_turn(&app).await.status, PlanStatus::NeedsYou);
    let store = app.state::<Store>();
    let other = task("y", &store.session(&plan(&store, "x").unwrap().session_id.unwrap()).unwrap());
    assert!(main_busy(&store, &app.state::<SessionManager>(), "r", &other));
}

#[tokio::test]
async fn only_a_reported_plan_is_tested_and_account_errors_pause_the_queue() {
    let (app, _, work) = finished_plan("unreported", Some("true"), true, 0);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    update(app.handle(), "x", |p| p.reported_done = false).unwrap();
    assert_eq!(end_turn(&app).await.status, PlanStatus::NeedsYou);

    let store = app.state::<Store>();
    update(app.handle(), "x", |p| p.status = PlanStatus::Running).unwrap();
    let session = plan(&store, "x").unwrap().session_id.unwrap();
    turn_ended(app.handle(), &session, Outcome::Failed("Failed to authenticate".into()));
    assert_eq!(plan(&store, "x").unwrap().status, PlanStatus::Failed);
    assert!(store.project("p").unwrap().queue_paused);
}

#[tokio::test]
async fn the_queue_respects_pause_limit_order_and_shared_files() {
    let (app, _, _) = finished_plan("limits", None, false, 0);
    let store = app.state::<Store>();
    let session = store.read(|d| d.sessions[0].clone());
    let file = PlanFile { repo_id: "r".into(), path: "a.txt".into() };
    let waiting = |id: &str| plan(&store, id).unwrap().waiting;
    store
        .write(|d| {
            d.plans[0].files = vec![file.clone()];
            d.plans.push(PlanTask { files: vec![file.clone()], place_choice: PlaceChoice::Worktree, ..task("same", &session) });
            d.plans.push(PlanTask { after: Some("same".into()), ..task("later", &session) });
            d.projects[0].queue_paused = true;
            Ok(())
        })
        .unwrap();
    assert!(!start_next(app.handle(), "p").await);
    assert_eq!((waiting("same"), waiting("later")), (None, None), "a paused queue is left alone");
    store.write(|d| { d.projects[0].queue_paused = false; Ok(()) }).unwrap();
    assert!(!start_next(app.handle(), "p").await);
    assert!(waiting("same").unwrap().contains("«Plan x»"));
    assert!(waiting("later").unwrap().contains("«Plan same»"));

    use crate::commands::plans::{update_plan, PlanPatch};
    let circle = PlanPatch { after: Some("later".into()), ..Default::default() };
    assert!(update_plan(app.handle().clone(), app.state(), "same".into(), circle).is_err());
}

#[tokio::test]
async fn a_chat_hands_its_plan_over_and_stays_planning() {
    let root = temp("handoff");
    let (app, id) = app_with_session(&root, 0);
    std::fs::write(root.join("repo/a.txt"), "").unwrap();
    let store = app.state::<Store>();
    let session = store.update_session(&id, |s| s.mode = SessionMode::Consult).unwrap();
    store.write(|d| { d.projects[0].queue_paused = true; Ok(()) }).unwrap();
    let task = enqueue(app.handle(), &session, &json!({ "plan": "# Uno\nCambia a.txt" })).unwrap();
    assert!(!task.ready && task.files.len() == 1);
    let project = store.project("p").unwrap();
    let args = json!({ "plan": task.id, "repos": ["web"], "files": [{ "repo": "web", "path": "./src/b.txt" }],
        "checks": [{ "repo": "web", "command": "make check" }], "brief": "Ojo con b", "needs_conversation": true });
    handoff(app.handle(), &session, &project, &args).unwrap();
    handoff_over(app.handle(), &id);
    let handed = plan(&store, &task.id).unwrap();
    assert_eq!((handed.ready, handed.needs_conversation, handed.files[0].path.as_str()), (true, true, "src/b.txt"));
    // Commands Claude proposes do not count until the user confirms them.
    assert!(checks_for(&handed, &project.repos[0]).is_empty());
    let confirmed = PlanTask { checks: vec![PlanCheck { confirmed: true, ..handed.checks[0].clone() }], ..handed.clone() };
    assert_eq!(checks_for(&confirmed, &project.repos[0]), vec!["make check"]);
    assert!(is_consult(&store.session(&id).unwrap()), "the chat is free to plan again");
    // The folder's name works too, and a wrong one is answered with the right ones.
    let by = |repo: &str| json!({ "plan": task.id, "repos": [repo] });
    assert!(handoff(app.handle(), &session, &project, &by("repo")).is_ok());
    assert!(handoff(app.handle(), &session, &project, &by("nope")).unwrap_err().to_string().contains("web"));
    // Another chat cannot touch it.
    let stranger = Session { id: "other".into(), ..session.clone() };
    assert!(handoff(app.handle(), &stranger, &project, &args).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_message_reaches_a_plan_wherever_it_is() {
    let (app, main, _) = finished_plan("message", None, false, 0);
    let store = app.state::<Store>();
    let session = store.update_session(&store.read(|d| d.sessions[0].id.clone()), |s| s.status = SessionStatus::Working).unwrap();
    let origin = Session { id: "origin".into(), plan_id: None, status: SessionStatus::Done, mode: SessionMode::Consult, ..session.clone() };
    store
        .write(|d| {
            d.sessions.push(origin.clone());
            d.plans[0].origin_session_id = "origin".into();
            d.plans.push(task("waiting", &origin));
            d.plans.push(PlanTask { status: PlanStatus::Cancelled, ..task("gone", &origin) });
            d.projects[0].queue_paused = true;
            Ok(())
        })
        .unwrap();
    write_text(&store, "waiting", "# Uno\nHaz algo").unwrap();
    // In the queue: it becomes part of the plan, with its files and attachments.
    let note = main.join("note.md");
    std::fs::write(&note, "x").unwrap();
    message(app.handle(), "waiting", "Cambia también b.txt".into(), vec![note.to_string_lossy().into()], None).await.unwrap();
    let markdown = text(&store, "waiting").unwrap();
    assert!(markdown.starts_with("# Uno") && markdown.contains("también b.txt") && markdown.contains("note.md"), "{markdown}");
    assert_eq!(plan(&store, "waiting").unwrap().files[0].path, "b.txt");
    // Running: its chat gets it, and the one that planned it keeps a trace.
    message(app.handle(), "x", "Usa azul".into(), vec![], None).await.unwrap();
    let pending = store.session(&session.id).unwrap().pending;
    assert!(pending[0].text == "Usa azul" && pending[0].prompt.contains("plan_report") && pending[0].from.is_none());
    let trace = History::new(&store.dir()).read("origin").unwrap();
    assert_eq!(trace.iter().filter(|i| matches!(i, ChatItem::Notice { text, .. } if text.contains("Plan x") || text.contains("Plan waiting"))).count(), 2);
    assert!(store.read(|d| holds_open_plan(d, "origin") && holds_open_plan(d, &session.id) && !holds_open_plan(d, "gone")));
    assert!(message(app.handle(), "gone", "hola".into(), vec![], None).await.is_err());
    // Claude passes messages on only to the plans of its own chat.
    send_own(app.handle(), &origin, &json!({ "plan": "x", "message": "Y grande" })).await.unwrap();
    assert_eq!(store.session(&session.id).unwrap().pending[1].from.as_ref().unwrap().session_id, "origin");
    assert!(send_own(app.handle(), &session, &json!({ "plan": "x", "message": "no" })).await.is_err());
    assert!(list_own(&store, &origin).contains("Plan waiting") && !list_own(&store, &session).contains("Plan x"));
    // A finished one is not reopened over someone else's work in the same folder.
    store
        .write(|d| {
            d.plans[0].status = PlanStatus::Done;
            d.sessions.push(Session { id: "busy".into(), plan_id: None, mode: SessionMode::Direct, ..session.clone() });
            Ok(())
        })
        .unwrap();
    assert!(message(app.handle(), "x", "Otra cosa".into(), vec![], None).await.is_err());
    store.update_session("busy", |s| s.status = SessionStatus::Done).unwrap();
    let before = plan(&store, "x").unwrap().snapshots;
    message(app.handle(), "x", "Otra cosa".into(), vec![], None).await.unwrap();
    assert_eq!(plan(&store, "x").unwrap().previous_snapshots, before);
}

#[tokio::test]
async fn a_question_leaves_a_plan_as_it_was() {
    let (app, main, work) = finished_plan("question", Some("grep -q two a.txt"), true, 0);
    let store = app.state::<Store>();
    let id = store.read(|d| d.sessions[0].id.clone());
    let turn = || turn_started(app.handle(), &store.session(&id).unwrap());
    for status in [PlanStatus::Review, PlanStatus::NeedsYou] {
        update(app.handle(), "x", |p| { p.status = status; p.note = Some("why".into()); }).unwrap();
        turn();
        assert_eq!(plan(&store, "x").unwrap().status, PlanStatus::Running);
        turn_ended(app.handle(), &id, Outcome::Finished);
        let after = plan(&store, "x").unwrap();
        assert_eq!((after.status, after.note.as_deref()), (status, Some("why")));
    }
    // If it edited something, it has to report it again.
    turn();
    turn_edited(app.handle(), &id);
    turn_ended(app.handle(), &id, Outcome::Finished);
    assert_eq!(plan(&store, "x").unwrap().status, PlanStatus::NeedsYou);
    // Merged: the worktree made for the question goes away, unless something changed in it.
    update(app.handle(), "x", |p| p.status = PlanStatus::Done).unwrap();
    std::fs::write(work.join("a.txt"), "changed").unwrap();
    turn();
    turn_ended(app.handle(), &id, Outcome::Finished);
    assert!(plan(&store, "x").unwrap().status == PlanStatus::NeedsYou && work.exists());
    run_git(&work, &["checkout", "-q", "."]).unwrap();
    update(app.handle(), "x", |p| p.status = PlanStatus::Done).unwrap();
    turn();
    turn_ended(app.handle(), &id, Outcome::Finished);
    assert!(plan(&store, "x").unwrap().status == PlanStatus::Done && !work.exists());
    assert_eq!(store.session(&id).unwrap().branch, None);
    assert!(main.exists());
}

#[tokio::test]
async fn a_question_during_the_tests_runs_them_again() {
    let (app, main, work) = finished_plan("recheck", Some("grep -q two a.txt"), true, 0);
    std::fs::write(work.join("a.txt"), "two\n").unwrap();
    let store = app.state::<Store>();
    let id = store.read(|d| d.sessions[0].id.clone());
    update(app.handle(), "x", |p| p.phase = Some(PlanPhase::Checking)).unwrap();
    turn_started(app.handle(), &store.session(&id).unwrap());
    assert!(!plan(&store, "x").unwrap().reported_done);
    turn_ended(app.handle(), &id, Outcome::Finished);
    assert_eq!(settled(&app).await.status, PlanStatus::Done);
    assert_eq!(std::fs::read_to_string(main.join("a.txt")).unwrap(), "two\n");
}

#[tokio::test]
async fn test_commands_report_their_output() {
    let dir = std::env::temp_dir();
    assert!(run_check(&dir, "true").await.is_ok());
    let failure = run_check(&dir, "echo out; echo err >&2; exit 1").await.unwrap_err();
    assert!(failure.contains("out") && failure.contains("err"), "{failure}");
}

/// The whole queue with real Claude Code (haiku, a few cents): `cargo test plans_e2e -- --ignored --nocapture`.
/// A consult chat plans, the plan is queued from its card, and another chat implements, tests and merges it.
#[tokio::test]
#[ignore]
async fn plans_e2e() {
    let root = temp("e2e");
    let (app, id) = app_with_session(&root, 0);
    crate::mcp::start(app.handle().clone());
    let main = root.join("repo");
    for args in [&["config", "user.email", "t@t"][..], &["config", "user.name", "t"], &["checkout", "-q", "-b", "main"], &["commit", "-q", "--allow-empty", "-m", "init"]] {
        run_git(&main, args).unwrap();
    }
    let store = app.state::<Store>();
    store
        .write(|d| {
            d.sessions[0].mode = SessionMode::Consult;
            d.projects[0].repos[0].commands[0] = RepoCommand { id: "t".into(), label: "test".into(), command: "grep -qi hola hola.txt || grep -qi adios adios.txt".into(), long_running: false };
            Ok(())
        })
        .unwrap();
    let manager = app.state::<SessionManager>();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(420);
    for (file, word) in [("hola.txt", "hola"), ("adios.txt", "adios")] {
        let prompt = format!("Quiero un archivo nuevo {file} en la raíz con la palabra {word}. Es trivial: no explores, haz ya un plan de dos líneas y pide su aprobación con ExitPlanMode.");
        manager.send(app.handle(), &id, prompt, None, vec![]).unwrap();
        loop {
            assert!(std::time::Instant::now() < deadline, "no plan");
            let session = store.session(&id).unwrap();
            if let Some(card) = session.approvals.first() {
                let decision = crate::mcp::tools::ApprovalDecision { allow: true, queue: card.tool_name == "ExitPlanMode", ..Default::default() };
                app.state::<crate::mcp::McpState>().answer(&card.id, decision);
            } else if !manager.is_busy(&session) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        }
        assert_eq!(store.session(&id).unwrap().mode, SessionMode::Consult, "the planning chat stays free");
    }
    let mut most = 0;
    loop {
        let plans = queue_of(&store, "p").plans;
        most = most.max(plans.iter().filter(|p| p.status == PlanStatus::Running).count());
        for session in store.read(|d| d.sessions.clone()) {
            for card in &session.approvals {
                eprintln!("card: {} {}", card.tool_name, card.input);
                app.state::<crate::mcp::McpState>().answer(&card.id, crate::mcp::tools::ApprovalDecision { allow: true, ..Default::default() });
            }
        }
        if plans.len() == 2 && plans.iter().all(|p| !matches!(p.status, PlanStatus::Queued | PlanStatus::Running)) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{plans:#?}");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    for p in queue_of(&store, "p").plans {
        eprintln!("{} → {:?} {:?} ({:?}) files {:?} brief {:?} note {:?}", p.title, p.status, p.place, p.place_reason, p.files, p.brief, p.note);
        assert_eq!(p.status, PlanStatus::Done);
        assert!(!p.files.is_empty());
    }
    let history = History::new(&store.dir()).read(&id).unwrap();
    let handoffs = history.iter().filter(|i| matches!(i, ChatItem::ToolUse { name, .. } if name.ends_with("plan_handoff"))).count();
    eprintln!("at once: {most}, handoffs: {handoffs}");
    // Claude may need a second try to get the arguments right.
    assert!(handoffs >= 2);
    assert!(main.join("hola.txt").exists() && main.join("adios.txt").exists());
    let _ = std::fs::remove_dir_all(root);
}
