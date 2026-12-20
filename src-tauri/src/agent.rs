//! Agent servers (#26): which agent started a port's process, and whether it is still there.
//!
//! Pure rules, no syscalls: `ports.rs` reads the process table and the filesystem and hands the
//! facts in. Two rules above all. An agent name comes only from a signal (an environment name or
//! a folder convention), never from a guess. And from another process's environment only the
//! names `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID` and `CLAUDE_PID`, plus the value of `CLAUDE_PID`,
//! are kept: every other entry is dropped where it is scanned and never copied or formatted.

use std::ffi::OsStr;
use std::path::{Component, Path};

use serde::{Deserialize, Serialize};

/// What an environment block says, and nothing more. `Debug` is safe: no value but the pid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EnvSignals {
    pub claudecode: bool,
    pub session_id: bool,
    pub claude_pid: Option<u32>,
}

/// Scans one process's environment, `NAME=value` per item, keeping only the three names.
/// The name is the text before the first `=` and must match exactly. Only `CLAUDE_PID`'s value is
/// looked at, and only as a pid above 1; every other value is skipped unread.
pub fn scan_env<'a>(vars: impl IntoIterator<Item = &'a OsStr>) -> EnvSignals {
    let mut signals = EnvSignals::default();
    for var in vars {
        let bytes = var.as_encoded_bytes();
        let Some(eq) = bytes.iter().position(|&b| b == b'=') else { continue };
        match &bytes[..eq] {
            b"CLAUDECODE" => signals.claudecode = true,
            b"CLAUDE_CODE_SESSION_ID" => signals.session_id = true,
            b"CLAUDE_PID" => signals.claude_pid = parse_pid(&bytes[eq + 1..]),
            _ => {}
        }
    }
    signals
}

/// Plain decimal digits only (no sign, no space), above 1: pid 0 and 1 are never an agent.
fn parse_pid(value: &[u8]) -> Option<u32> {
    if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(value).ok()?.parse::<u32>().ok().filter(|&pid| pid > 1)
}

/// The agent a row is named after. `Worktree` is the honest answer when nothing says which.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentKind {
    ClaudeCode,
    Codex,
    Worktree,
}

/// Why the row has that name, for the inspector's "Why" line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NameSignal {
    ClaudeCodeVar,
    ClaudeSessionVar,
    ClaudeFolder,
    CodexFolder,
    None,
}

/// Names the agent: environment first, then the folder conventions. Codex only by its folder.
/// Folder checks are on path components, never on substrings.
pub fn agent_name(env: &EnvSignals, cwd: &Path, codex_home: &Path) -> (AgentKind, NameSignal) {
    if env.claudecode {
        (AgentKind::ClaudeCode, NameSignal::ClaudeCodeVar)
    } else if env.session_id {
        (AgentKind::ClaudeCode, NameSignal::ClaudeSessionVar)
    } else if in_claude_worktree(cwd) {
        (AgentKind::ClaudeCode, NameSignal::ClaudeFolder)
    } else if in_codex_worktree(cwd, codex_home) {
        (AgentKind::Codex, NameSignal::CodexFolder)
    } else {
        (AgentKind::Worktree, NameSignal::None)
    }
}

/// `.../.claude/worktrees/<name>[/...]`: the two components in a row, then a name.
fn in_claude_worktree(cwd: &Path) -> bool {
    let parts: Vec<Component> = cwd.components().collect();
    parts.windows(3).any(|w| {
        w[0] == Component::Normal(OsStr::new(".claude"))
            && w[1] == Component::Normal(OsStr::new("worktrees"))
            && matches!(w[2], Component::Normal(_))
    })
}

/// `<codex_home>/worktrees/<name>[/...]`. `codex_home` is PortReaper's own `$CODEX_HOME` (H4).
fn in_codex_worktree(cwd: &Path, codex_home: &Path) -> bool {
    if !codex_home.is_absolute() {
        return false;
    }
    match cwd.strip_prefix(codex_home.join("worktrees")) {
        Ok(rest) => matches!(rest.components().next(), Some(Component::Normal(_))),
        Err(_) => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AgentState {
    Working,
    LeftBehind,
    Unknown,
}

/// Why the row has that state, for the inspector's "Why" line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StateSignal {
    ClaudePidAlive,
    ClaudePidGone,
    Ancestor,
    CwdGone,
    None,
}

/// The state of an agent server.
pub fn agent_state(
    env: &EnvSignals,
    pid_name: impl Fn(u32) -> Option<String>,
    ancestor_names: &[String],
    cwd_exists: bool,
) -> (AgentState, StateSignal) {
    if let Some(pid) = env.claude_pid {
        // H2: alive means alive AND named `claude`; another name is pid reuse, so we do not know.
        return match pid_name(pid).as_deref() {
            Some("claude") => (AgentState::Working, StateSignal::ClaudePidAlive),
            None => (AgentState::LeftBehind, StateSignal::ClaudePidGone),
            Some(_) => (AgentState::Unknown, StateSignal::None),
        };
    }
    // H3: an ancestor named exactly `claude` or `codex`. Parent 1 is not an input at all.
    if ancestor_names.iter().any(|name| name == "claude" || name == "codex") {
        (AgentState::Working, StateSignal::Ancestor)
    } else if !cwd_exists {
        (AgentState::LeftBehind, StateSignal::CwdGone)
    } else {
        (AgentState::Unknown, StateSignal::None)
    }
}

/// Whether a row gets agent data at all (H4).
pub fn should_carry(worktree: bool, name: NameSignal) -> bool {
    worktree || name != NameSignal::None
}

/// The cwd as the rules see it: an empty one (`Some("")`) is no cwd, not a folder that is gone.
pub fn known_cwd(cwd: Option<&Path>) -> Option<&Path> {
    cwd.filter(|path| !path.as_os_str().is_empty())
}

/// The name a row would get: from the environment and the cwd's folder, or from the environment
/// only when there is no cwd (an empty path has no components, so no folder rule can match it).
pub fn row_name(env: &EnvSignals, cwd: Option<&Path>, codex_home: &Path) -> (AgentKind, NameSignal) {
    agent_name(env, known_cwd(cwd).unwrap_or(Path::new("")), codex_home)
}

/// Whether a row gets agent data, from facts already read: the cheap half of [`agent_info`], so
/// the caller can skip the ancestor walk for rows that will carry nothing.
pub fn row_carries(env: &EnvSignals, cwd: Option<&Path>, worktree: bool, codex_home: &Path) -> bool {
    let worktree = worktree && known_cwd(cwd).is_some();
    should_carry(worktree, row_name(env, cwd, codex_home).1)
}

/// One row's agent data, from facts the caller has read (no syscalls here): the name, whether the
/// row carries agent data at all (H4), and its state. With no cwd (`None` or empty) there is no
/// worktree and the cwd counts as existing: what is unknown is never "gone".
pub fn agent_info(
    env: &EnvSignals,
    cwd: Option<&Path>,
    worktree: Option<WorktreeInfo>,
    cwd_exists: bool,
    codex_home: &Path,
    pid_name: impl Fn(u32) -> Option<String>,
    ancestor_names: &[String],
) -> Option<AgentInfo> {
    let has_cwd = known_cwd(cwd).is_some();
    let worktree = worktree.filter(|_| has_cwd);
    let cwd_exists = cwd_exists || !has_cwd;
    let (kind, name_signal) = row_name(env, cwd, codex_home);
    if !should_carry(worktree.is_some(), name_signal) {
        return None;
    }
    let (state, state_signal) = agent_state(env, pid_name, ancestor_names, cwd_exists);
    Some(AgentInfo { kind, name_signal, state, state_signal, worktree })
}

/// The agent a process is, by its own name or the basename of its argv[0] (H3, Keren): the npm
/// install of Claude Code runs as `node`, so the process name alone misses it. Exact matches
/// only: `claude-helper` is not `claude`. Not checked on a Mac.
pub fn agent_label(name: &str, argv0: Option<&str>) -> Option<&'static str> {
    let base = argv0.and_then(|arg| Path::new(arg).file_name()).and_then(OsStr::to_str);
    ["claude", "codex"].into_iter().find(|&label| name == label || base == Some(label))
}

/// The linked worktree a process runs in. Made by `project::linked_worktree`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    /// The worktree's name: the last component of its git directory.
    pub name: String,
    /// The checked-out branch, or the short sha on a detached HEAD.
    pub branch: Option<String>,
    /// The main checkout's root folder.
    pub main_root: String,
    /// The main checkout's folder name.
    pub repo: String,
}

/// What a port row carries about its agent.
#[derive(Debug, Clone, PartialEq, Eq)]
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub kind: AgentKind,
    pub name_signal: NameSignal,
    pub state: AgentState,
    pub state_signal: StateSignal,
    pub worktree: Option<WorktreeInfo>,
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::*;

    fn scan(vars: &[&str]) -> EnvSignals {
        let owned: Vec<OsString> = vars.iter().map(OsString::from).collect();
        scan_env(owned.iter().map(OsString::as_os_str))
    }

    fn env(claudecode: bool, session_id: bool, claude_pid: Option<u32>) -> EnvSignals {
        EnvSignals { claudecode, session_id, claude_pid }
    }

    const NONE: EnvSignals = EnvSignals { claudecode: false, session_id: false, claude_pid: None };

    fn codex_home() -> PathBuf {
        PathBuf::from("/Users/amit/.codex")
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    // scan_env

    #[test]
    fn scan_claudecode_only() {
        assert_eq!(scan(&["PATH=/usr/bin", "CLAUDECODE=1"]), env(true, false, None));
    }

    #[test]
    fn scan_session_id_only() {
        assert_eq!(scan(&["CLAUDE_CODE_SESSION_ID=0b7c-41"]), env(false, true, None));
    }

    #[test]
    fn scan_claude_pid() {
        assert_eq!(scan(&["CLAUDE_PID=4242"]), env(false, false, Some(4242)));
        assert_eq!(scan(&["CLAUDECODE=1", "CLAUDE_PID=4242", "CLAUDE_CODE_SESSION_ID=x"]), env(true, true, Some(4242)));
    }

    #[test]
    fn scan_bad_claude_pid() {
        for bad in ["CLAUDE_PID=abc", "CLAUDE_PID=1", "CLAUDE_PID=0", "CLAUDE_PID=", "CLAUDE_PID=-5", "CLAUDE_PID=+42", "CLAUDE_PID= 42", "CLAUDE_PID=99999999999"] {
            assert_eq!(scan(&[bad]).claude_pid, None, "a bad CLAUDE_PID must give no pid");
        }
    }

    #[test]
    fn scan_empty() {
        assert_eq!(scan(&[]), NONE);
    }

    #[test]
    fn scan_matches_names_exactly() {
        let odd = ["NOT_CLAUDECODE=1", "CLAUDECODE_X=1", "X=CLAUDECODE", "claudecode=1", "CLAUDECODE", "MY_CLAUDE_PID=4242", "PATH=/a:CLAUDE_PID=7"];
        assert_eq!(scan(&odd), NONE);
    }

    #[test]
    fn scan_keeps_no_other_value() {
        let secret = "sk-ant-test-0000-do-not-keep";
        let signals = scan(&[&format!("SECRET={secret}"), "CLAUDECODE=1", &format!("CLAUDE_CODE_SESSION_ID={secret}")]);
        assert_eq!(signals, env(true, true, None));
        // No assert message with the value: a failure must not print it either.
        let debug = format!("{signals:?}");
        assert!(!debug.contains("sk-ant"), "the Debug output of EnvSignals holds a value it must not");
    }

    // agent_name

    #[test]
    fn name_from_env() {
        let cwd = Path::new("/Users/amit/dev/shop");
        assert_eq!(agent_name(&env(true, false, None), cwd, &codex_home()), (AgentKind::ClaudeCode, NameSignal::ClaudeCodeVar));
        assert_eq!(agent_name(&env(false, true, None), cwd, &codex_home()), (AgentKind::ClaudeCode, NameSignal::ClaudeSessionVar));
        assert_eq!(agent_name(&env(true, true, Some(42)), cwd, &codex_home()), (AgentKind::ClaudeCode, NameSignal::ClaudeCodeVar));
        // CLAUDE_PID alone names nothing: the brief's name signals are the two names and folders.
        assert_eq!(agent_name(&env(false, false, Some(42)), cwd, &codex_home()), (AgentKind::Worktree, NameSignal::None));
    }

    #[test]
    fn name_from_claude_folder() {
        let named = (AgentKind::ClaudeCode, NameSignal::ClaudeFolder);
        assert_eq!(agent_name(&NONE, Path::new("/Users/amit/dev/shop/.claude/worktrees/x"), &codex_home()), named);
        assert_eq!(agent_name(&NONE, Path::new("/Users/amit/dev/shop/.claude/worktrees/x/apps/api"), &codex_home()), named);
    }

    #[test]
    fn name_not_from_lookalike_folders() {
        let none = (AgentKind::Worktree, NameSignal::None);
        for cwd in [
            "/x/.claude/worktrees-old/x",
            "/x/.claude/worktrees",
            "/x/claude/worktrees/x",
            "/x/.claude/old/worktrees/x",
            "/x/my.claude/worktrees/x",
            "/x/.claude.bak/worktrees/x",
        ] {
            assert_eq!(agent_name(&NONE, Path::new(cwd), &codex_home()), none, "{cwd}");
        }
    }

    #[test]
    fn name_from_codex_folder() {
        let named = (AgentKind::Codex, NameSignal::CodexFolder);
        assert_eq!(agent_name(&NONE, Path::new("/Users/amit/.codex/worktrees/a1b2/shop"), &codex_home()), named);
        assert_eq!(agent_name(&NONE, Path::new("/Users/amit/.codex/worktrees/a1b2"), &codex_home()), named);
    }

    #[test]
    fn name_not_from_codex_elsewhere() {
        let none = (AgentKind::Worktree, NameSignal::None);
        for cwd in [
            "/Users/amit/.codex/worktrees",
            "/Users/amit/.codex-old/worktrees/a1b2",
            "/Users/amit/.codex/worktreesX/a1b2",
            "/tmp/.codex/worktrees/a1b2",
            "/Users/amit/dev/.codex/worktrees/a1b2",
        ] {
            assert_eq!(agent_name(&NONE, Path::new(cwd), &codex_home()), none, "{cwd}");
        }
    }

    #[test]
    fn name_env_wins_over_codex_folder() {
        let cwd = Path::new("/Users/amit/.codex/worktrees/a1b2");
        assert_eq!(agent_name(&env(true, false, None), cwd, &codex_home()), (AgentKind::ClaudeCode, NameSignal::ClaudeCodeVar));
    }

    #[test]
    fn name_none() {
        assert_eq!(agent_name(&NONE, Path::new("/Users/amit/dev/shop"), &codex_home()), (AgentKind::Worktree, NameSignal::None));
    }

    // agent_state

    fn alive_as(name: &'static str) -> impl Fn(u32) -> Option<String> {
        move |pid| (pid == 4242).then(|| name.to_string())
    }

    #[test]
    fn state_claude_pid_alive() {
        let state = agent_state(&env(true, false, Some(4242)), alive_as("claude"), &[], true);
        assert_eq!(state, (AgentState::Working, StateSignal::ClaudePidAlive));
    }

    #[test]
    fn state_claude_pid_gone() {
        let state = agent_state(&env(true, false, Some(4243)), alive_as("claude"), &names(&["claude"]), true);
        assert_eq!(state, (AgentState::LeftBehind, StateSignal::ClaudePidGone));
    }

    #[test]
    fn state_claude_pid_reused() {
        let state = agent_state(&env(true, false, Some(4242)), alive_as("postgres"), &names(&["claude"]), false);
        assert_eq!(state, (AgentState::Unknown, StateSignal::None));
    }

    #[test]
    fn state_claudecode_with_claude_ancestor() {
        // The MCP case: CLAUDECODE set, no CLAUDE_PID, `claude` up the tree.
        let state = agent_state(&env(true, false, None), |_| None, &names(&["zsh", "claude", "login"]), true);
        assert_eq!(state, (AgentState::Working, StateSignal::Ancestor));
    }

    #[test]
    fn state_codex_ancestor() {
        let state = agent_state(&NONE, |_| None, &names(&["sandbox-exec", "codex"]), true);
        assert_eq!(state, (AgentState::Working, StateSignal::Ancestor));
    }

    #[test]
    fn state_ancestor_name_exact() {
        let state = agent_state(&NONE, |_| None, &names(&["claude-helper", "Codex", "codex.app", "launchd"]), true);
        assert_eq!(state, (AgentState::Unknown, StateSignal::None));
    }

    #[test]
    fn state_cwd_gone() {
        let state = agent_state(&NONE, |_| None, &names(&["launchd"]), false);
        assert_eq!(state, (AgentState::LeftBehind, StateSignal::CwdGone));
    }

    #[test]
    fn state_no_signal() {
        let state = agent_state(&env(true, true, None), |_| None, &names(&["launchd"]), true);
        assert_eq!(state, (AgentState::Unknown, StateSignal::None));
    }

    #[test]
    fn state_empty_env() {
        assert_eq!(agent_state(&NONE, |_| None, &[], true), (AgentState::Unknown, StateSignal::None));
    }

    // should_carry

    #[test]
    fn carry_rule() {
        assert!(should_carry(true, NameSignal::None));
        assert!(should_carry(false, NameSignal::ClaudeFolder));
        assert!(should_carry(false, NameSignal::ClaudeCodeVar));
        assert!(should_carry(false, NameSignal::CodexFolder));
        assert!(!should_carry(false, NameSignal::None));
    }

    // agent_info

    fn wt(name: &str) -> WorktreeInfo {
        WorktreeInfo { name: name.into(), branch: Some(format!("worktree-{name}")), main_root: "/Users/amit/dev/shop".into(), repo: "shop".into() }
    }

    fn info(env: &EnvSignals, cwd: Option<&str>, worktree: Option<WorktreeInfo>, cwd_exists: bool, pid_name: impl Fn(u32) -> Option<String>, ancestors: &[String]) -> Option<AgentInfo> {
        agent_info(env, cwd.map(Path::new), worktree, cwd_exists, &codex_home(), pid_name, ancestors)
    }

    #[test]
    fn info_no_cwd_env_and_claude_pid_alive() {
        // No cwd: the name from the environment only; worktree and cwd_exists are ignored.
        let got = info(&env(true, false, Some(4242)), None, Some(wt("x")), false, alive_as("claude"), &[]);
        let want = AgentInfo { kind: AgentKind::ClaudeCode, name_signal: NameSignal::ClaudeCodeVar, state: AgentState::Working, state_signal: StateSignal::ClaudePidAlive, worktree: None };
        assert_eq!(got, Some(want));
    }

    #[test]
    fn info_no_cwd_counts_as_existing() {
        // Unknown is never "gone": no cwd, no CLAUDE_PID, no ancestor = Unknown, not LeftBehind.
        let got = info(&env(false, true, None), None, None, false, |_| None, &[]).unwrap();
        assert_eq!((got.kind, got.name_signal), (AgentKind::ClaudeCode, NameSignal::ClaudeSessionVar));
        assert_eq!((got.state, got.state_signal), (AgentState::Unknown, StateSignal::None));
    }

    #[test]
    fn info_no_cwd_no_env() {
        assert_eq!(info(&NONE, None, None, true, |_| None, &names(&["claude"])), None);
        assert_eq!(info(&env(false, false, Some(4242)), None, None, true, alive_as("claude"), &[]), None);
    }

    #[test]
    fn info_empty_cwd_is_no_cwd() {
        assert_eq!(info(&NONE, Some(""), Some(wt("x")), false, |_| None, &[]), None);
        let got = info(&env(true, false, None), Some(""), Some(wt("x")), false, |_| None, &[]).unwrap();
        assert_eq!(got.worktree, None);
        assert_eq!((got.state, got.state_signal), (AgentState::Unknown, StateSignal::None));
    }

    #[test]
    fn info_gone_claude_folder() {
        let got = info(&NONE, Some("/Users/amit/dev/shop/.claude/worktrees/x"), None, false, |_| None, &names(&["launchd"]));
        let want = AgentInfo { kind: AgentKind::ClaudeCode, name_signal: NameSignal::ClaudeFolder, state: AgentState::LeftBehind, state_signal: StateSignal::CwdGone, worktree: None };
        assert_eq!(got, Some(want));
    }

    #[test]
    fn info_linked_worktree_no_signal() {
        let got = info(&NONE, Some("/Users/amit/dev/wt-a"), Some(wt("wt-a")), true, |_| None, &[]);
        let want = AgentInfo { kind: AgentKind::Worktree, name_signal: NameSignal::None, state: AgentState::Unknown, state_signal: StateSignal::None, worktree: Some(wt("wt-a")) };
        assert_eq!(got, Some(want));
    }

    #[test]
    fn info_main_checkout_with_claudecode() {
        let got = info(&env(true, false, None), Some("/Users/amit/dev/shop"), None, true, |_| None, &names(&["zsh", "claude"])).unwrap();
        assert_eq!(got.worktree, None);
        assert_eq!((got.kind, got.name_signal), (AgentKind::ClaudeCode, NameSignal::ClaudeCodeVar));
        assert_eq!((got.state, got.state_signal), (AgentState::Working, StateSignal::Ancestor));
    }

    #[test]
    fn info_plain_folder_no_signal() {
        assert_eq!(info(&NONE, Some("/Users/amit/dev/shop"), None, false, |_| None, &names(&["claude"])), None);
    }

    // agent_label

    #[test]
    fn label_by_name() {
        assert_eq!(agent_label("claude", None), Some("claude"));
        assert_eq!(agent_label("codex", None), Some("codex"));
    }

    #[test]
    fn label_by_argv0_basename() {
        assert_eq!(agent_label("node", Some("/usr/local/bin/claude")), Some("claude"));
        assert_eq!(agent_label("node", Some("claude")), Some("claude"));
        assert_eq!(agent_label("node", Some("/opt/x/codex")), Some("codex"));
    }

    #[test]
    fn label_none() {
        assert_eq!(agent_label("node", Some("node")), None);
        assert_eq!(agent_label("claude-helper", None), None);
        assert_eq!(agent_label("node", Some("/usr/local/bin/claude-helper")), None);
        assert_eq!(agent_label("node", None), None);
    }
}
