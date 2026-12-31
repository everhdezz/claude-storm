//! Where a queued plan works: the main checkout when it is free, a worktree when it is needed and
//! the machine can afford it, or nowhere yet.

use std::path::Path;

use super::{dirty_paths, head, is_active};
use crate::git::run_git;
use crate::i18n::tr;
use crate::models::{Framework, PlaceChoice, PlanFile, PlanTask, Repo, Session, SessionMode, WorktreePolicy};
use crate::sessions::manager::SessionManager;
use crate::store::Store;

const GIB: u64 = 1024 * 1024 * 1024;
/// Largest checkout that gets a worktree without the user asking for it.
const MAX_WORKTREE_BYTES: u64 = 2 * GIB;
/// Disk space a new worktree must leave free.
const MIN_FREE_BYTES: u64 = 20 * GIB;

/// What matters about a repo when choosing where a plan works.
#[derive(Debug, Clone, Default)]
pub struct RepoFacts {
    pub name: String,
    pub git: bool,
    pub godot: bool,
    /// Another plan or chat is editing its main checkout.
    pub busy: bool,
    /// The main checkout has uncommitted changes the plan needs, which a worktree would not have.
    pub needs_uncommitted: bool,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Start(PlaceChoice, String),
    Wait(String),
}

/// Picks where a plan works, or why it has to wait. `overlaps` is a running plan that changes the
/// same files; `free_bytes` is None when the disk could not be measured.
pub fn decide(choice: PlaceChoice, policy: WorktreePolicy, repos: &[RepoFacts], overlaps: Option<&str>, free_bytes: Option<u64>) -> Decision {
    if let Some(other) = overlaps {
        return Decision::Wait(format!("{} «{other}»", tr("It changes the same files as", "Cambia los mismos archivos que")));
    }
    let busy = repos.iter().find(|r| r.busy);
    let main = |why: String| match busy {
        Some(repo) => Decision::Wait(format!("{} {} ({why})", tr("Waiting for the main folder of", "Espera la carpeta principal de"), repo.name)),
        None => Decision::Start(PlaceChoice::Main, why),
    };
    let choice = match (choice, policy) {
        (PlaceChoice::Auto, WorktreePolicy::Never) => return main(tr("this project does not use worktrees", "este proyecto no usa worktrees")),
        (PlaceChoice::Auto, WorktreePolicy::Always) => PlaceChoice::Worktree,
        (choice, _) => choice,
    };
    match choice {
        PlaceChoice::Main => main(tr("you chose the main folder", "elegiste la carpeta principal")),
        PlaceChoice::Worktree if repos.iter().any(|r| r.git) => Decision::Start(PlaceChoice::Worktree, tr("worktrees were chosen", "se eligió usar worktree")),
        PlaceChoice::Worktree => main(tr("without git there are no worktrees", "sin git no hay worktrees")),
        PlaceChoice::Auto => {
            if let Some(repo) = repos.iter().find(|r| r.godot) {
                return main(format!("{} {}", repo.name, tr("is a Godot project, too heavy to copy", "es de Godot, muy pesado para copiarlo")));
            }
            if busy.is_none() {
                return main(tr("nobody else is editing its repos", "nadie más está editando sus repos"));
            }
            if repos.iter().any(|r| !r.git) {
                return main(tr("a repo without git cannot be isolated", "un repo sin git no se puede aislar"));
            }
            if repos.iter().any(|r| r.needs_uncommitted) {
                return main(tr("it needs changes without commit", "necesita cambios sin commit"));
            }
            let bytes: u64 = repos.iter().map(|r| r.bytes).sum();
            if bytes > MAX_WORKTREE_BYTES {
                return main(tr("its repos are too heavy to copy", "sus repos pesan mucho para copiarlos"));
            }
            if free_bytes.is_some_and(|free| free < bytes + MIN_FREE_BYTES) {
                return main(tr("there is little disk space left", "queda poco disco"));
            }
            Decision::Start(PlaceChoice::Worktree, tr("another job is editing the main folder", "otro trabajo edita la carpeta principal"))
        }
    }
}

/// Whether a chat or plan other than `me` is editing the main checkout of a repo.
pub fn main_busy(store: &Store, manager: &SessionManager, repo_id: &str, me: &PlanTask) -> bool {
    let (plans, chats): (bool, Vec<Session>) = store.read(|d| {
        (
            d.plans.iter().any(|p| p.id != me.id && is_active(p) && p.place == Some(PlaceChoice::Main) && p.repo_ids.iter().any(|r| r == repo_id)),
            d.sessions
                .iter()
                .filter(|s| s.plan_id.as_deref() != Some(me.id.as_str()) && !s.archived && s.mode == SessionMode::Direct && s.permission_mode != "plan")
                .filter(|s| s.repo_ids.iter().any(|r| r == repo_id))
                .cloned()
                .collect(),
        )
    });
    plans || chats.iter().any(|s| manager.is_busy(s))
}

/// Bytes a worktree of the current commit would write.
fn checkout_bytes(repo: &Path) -> u64 {
    let out = run_git(repo, &["ls-tree", "-r", "-l", "HEAD"]).unwrap_or_default();
    out.lines().filter_map(|l| l.split_whitespace().nth(3)?.parse::<u64>().ok()).sum()
}

pub fn repo_facts(repo: &Repo, busy: bool, files: &[PlanFile]) -> RepoFacts {
    let path = Path::new(&repo.path);
    let git = head(path).is_some();
    let mut facts = RepoFacts { name: repo.name.clone(), git, godot: repo.framework == Framework::Godot, busy, ..Default::default() };
    // Only a busy repo may need a worktree, so only then is it worth measuring.
    if git && busy {
        let dirty = dirty_paths(path);
        let mine: Vec<&str> = files.iter().filter(|f| f.repo_id == repo.id).map(|f| f.path.as_str()).collect();
        // Without knowing what the plan changes, any uncommitted change may matter.
        facts.needs_uncommitted = if mine.is_empty() { !dirty.is_empty() } else { dirty.iter().any(|d| mine.contains(&d.as_str())) };
    }
    if git {
        facts.bytes = checkout_bytes(path);
    }
    facts
}

/// Bytes free in the disk of a folder.
#[cfg(unix)]
#[allow(clippy::unnecessary_cast)] // The field types change between systems.
pub fn free_disk(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0).then_some(stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(not(unix))]
pub fn free_disk(_: &Path) -> Option<u64> {
    None
}

/// Percentage of memory available, when the system tells.
pub fn free_memory_percent() -> Option<u64> {
    if cfg!(target_os = "macos") {
        let out = crate::shell_env::command("/usr/bin/memory_pressure").arg("-Q").output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        text.lines().find(|l| l.contains("free percentage"))?.rsplit(' ').next()?.trim_end_matches('%').parse().ok()
    } else {
        let info = std::fs::read_to_string("/proc/meminfo").ok()?;
        let field = |name: &str| info.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse::<u64>().ok();
        Some(field("MemAvailable:")? * 100 / field("MemTotal:")?.max(1))
    }
}
