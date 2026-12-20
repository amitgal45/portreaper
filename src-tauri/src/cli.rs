//! The command line (WP-24): `portreaper list` and `portreaper <port>`.
//!
//! The app's own executable, started with arguments: [`dispatch`] answers `None` for a launch
//! with none (Finder, the login item, the updater's relaunch), and `main` then starts Tauri as it
//! always did. With any argument it runs here, opens no window and exits. It works whether or
//! not the app is running, and it shares nothing with a running app: a kill from here is not in
//! the Taskline and cannot be relaunched.
//!
//! The rules this module must keep:
//! - any argument is the command line's. One it does not know is usage and exit 2: never the app,
//!   never a kill. The one exception is `-psn_…`, the process serial number older versions of
//!   macOS hand an app they launch, which is dropped before the decision ([`cli_args`]);
//! - a kill is by port number only, 1–65535. Port 0 does not parse, so a portless (`stdio`)
//!   entry is out of reach, and so is any pid that holds no port;
//! - the guards are the core's: [`run_free`] lists, asks, lists again, and only a
//!   `commands::free_plan` step of the second listing reaches `kill::kill` or `docker::stop`
//!   (`commands::kill_step`, the app's own choice between a signal and a container stop);
//! - a protected process asks twice, in a terminal only. The second answer is its name, typed
//!   ([`confirm_name`]), and it is the one thing that sets `KillTarget::confirmed`. `--yes`
//!   answers the first question and never the second; `--json` and a stdin that is no terminal
//!   refuse a protected holder before any question ([`plan_free`]);
//! - all or nothing at the prompt: one question declined, and no holder of the port is killed;
//! - stdout carries the result (the table, the JSON, what was freed); the questions, the
//!   refusals and the errors go to stderr, so `--json` on stdout is always one JSON document;
//! - command lines can hold secrets and are printed only with `--command`.
//!
//! Exit codes: 0 done (listed, the port was free, every holder is gone), 1 something broke,
//! 2 usage, 3 nothing killed by choice or by guard.
//!
//! No colour, so nothing to switch off for a pipe. On Windows a release build has no console
//! (`windows_subsystem` in `main.rs`); the command line is macOS's for now.

use std::ffi::OsString;
use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;

use serde_json::{json, Value};

use crate::commands::{free_plan, kill_step, FreeStep, KillStep};
use crate::model::{Category, KillOutcome, KillRequest, KillTarget, PortEntry, Protocol};

/// Done: listed, the port was already free, or every holder is gone.
pub(crate) const EXIT_OK: u8 = 0;
/// Something broke: the ports could not be read, or a kill failed.
pub(crate) const EXIT_FAILED: u8 = 1;
/// The arguments made no sense. Nothing was read or signalled.
pub(crate) const EXIT_USAGE: u8 = 2;
/// Nothing killed, by the user's choice or by a guard.
pub(crate) const EXIT_NOT_KILLED: u8 = 3;

const USAGE: &str = "\
Usage:
  portreaper list [--json] [--all] [--command]
  portreaper <port> [--yes] [--force] [--dry-run] [--json] [--command]

  list            every listening port, with the project and branch behind it
  <port>          show what holds the port, ask, and free it

Options:
  --json          print JSON on stdout; never asks (with <port>: add --yes or --dry-run)
  --all           list the ports hidden in Preferences too
  --command       include each process's full command line (it can hold secrets)
  -y, --yes       do not ask before killing; a protected process still asks for its name
  -f, --force     SIGKILL at once
  -n, --dry-run   show what would be killed and kill nothing
  -h, --help      this text
  -V, --version   the version

A database, Docker, a container, a system process or a launchd job that comes back is
protected: it asks twice, in a terminal only, and the second answer is its name.

Exit codes: 0 done, 1 failed, 2 usage, 3 nothing killed.";

/// What `main` asks first. `None`: no argument, start the app. `Some`: the command line ran,
/// exit with this.
pub fn dispatch(args: impl IntoIterator<Item = OsString>) -> Option<ExitCode> {
    let args = cli_args(args)?;
    let stdin = std::io::stdin();
    let terminal = stdin.is_terminal();
    let code = run(
        &args,
        &mut RealCore,
        terminal,
        &mut stdin.lock(),
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    Some(ExitCode::from(code))
}

/// The arguments the command line runs on: everything after the program's name, minus a
/// `-psn_…` (macOS's process serial number, never something a user types). `None` when nothing
/// is left: that launch is the app's.
pub(crate) fn cli_args(args: impl IntoIterator<Item = OsString>) -> Option<Vec<String>> {
    let args: Vec<String> = args
        .into_iter()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .filter(|arg| !arg.starts_with("-psn_"))
        .collect();
    (!args.is_empty()).then_some(args)
}

/// What the command line needs from the machine, so the whole flow runs in a test against a
/// scripted one: no socket read, no signal.
pub(crate) trait Core {
    /// `ports::list`: every listening port, hidden ones included.
    fn list(&mut self) -> Result<Vec<PortEntry>, String>;
    /// The ports hidden in Preferences, normalized.
    fn hidden_ports(&mut self) -> Result<Vec<u16>, String>;
    /// `kill::kill`.
    fn kill(&mut self, request: &KillRequest) -> KillOutcome;
    /// `docker::stop`.
    fn stop_container(&mut self, name: &str, force: bool, pid: u32) -> KillOutcome;
    /// The user's home, to print `~/work/shop-api`.
    fn home(&self) -> Option<String>;
}

struct RealCore;

impl Core for RealCore {
    fn list(&mut self) -> Result<Vec<PortEntry>, String> {
        crate::ports::list().map_err(|e| e.to_string())
    }

    fn hidden_ports(&mut self) -> Result<Vec<u16>, String> {
        crate::settings::hidden_ports_from_disk()
    }

    fn kill(&mut self, request: &KillRequest) -> KillOutcome {
        crate::kill::kill(request)
    }

    fn stop_container(&mut self, name: &str, force: bool, pid: u32) -> KillOutcome {
        crate::docker::stop(name, force, pid)
    }

    fn home(&self) -> Option<String> {
        std::env::var("HOME").ok().filter(|home| !home.is_empty())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ListOpts {
    pub json: bool,
    pub all: bool,
    pub command: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FreeOpts {
    pub port: u16,
    pub json: bool,
    pub command: bool,
    pub yes: bool,
    pub force: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cmd {
    List(ListOpts),
    Free(FreeOpts),
    Help,
    Version,
}

/// The arguments as a command, or what is wrong with them. Pure. `--help` wins wherever it
/// stands (it kills nothing); `--version` only alone. One word besides the options: `list` or a
/// port. An option that belongs to the other command is an error, not ignored: `--yes` that does
/// nothing would read as consent given.
pub(crate) fn parse(args: &[String]) -> Result<Cmd, String> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Cmd::Help);
    }
    if let [only] = args {
        if only == "--version" || only == "-V" {
            return Ok(Cmd::Version);
        }
    }
    let (mut json, mut all, mut command, mut yes, mut force, mut dry_run) = (false, false, false, false, false, false);
    let mut words: Vec<&str> = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--json" => json = true,
            "--all" => all = true,
            "--command" => command = true,
            "-y" | "--yes" => yes = true,
            "-f" | "--force" => force = true,
            "-n" | "--dry-run" => dry_run = true,
            option if option.starts_with('-') => return Err(format!("unknown option {option}")),
            word => words.push(word),
        }
    }
    let what = match words.as_slice() {
        [] => return Err("say `list` or a port number".into()),
        [what] => *what,
        _ => return Err("one thing at a time: `list`, or one port number".into()),
    };
    if what == "list" {
        for (given, option) in [(yes, "--yes"), (force, "--force"), (dry_run, "--dry-run")] {
            if given {
                return Err(format!("{option} belongs to `portreaper <port>`; `list` kills nothing"));
            }
        }
        return Ok(Cmd::List(ListOpts { json, all, command }));
    }
    let port = parse_port(what)?;
    if all {
        return Err("--all belongs to `portreaper list`".into());
    }
    if json && !yes && !dry_run {
        return Err("--json never asks: add --yes to kill, or --dry-run to look".into());
    }
    Ok(Cmd::Free(FreeOpts { port, json, command, yes, force, dry_run }))
}

/// A port a kill may name: digits only, 1–65535. Not 0 (the portless entries), not a sign, not
/// a pid's worth of digits.
fn parse_port(word: &str) -> Result<u16, String> {
    if word.is_empty() || !word.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("{word:?} is neither `list` nor a port number"));
    }
    match word.parse::<u32>().ok().and_then(|n| u16::try_from(n).ok()) {
        Some(port) if port != 0 => Ok(port),
        _ => Err(format!("{word} is not a port (1–65535)")),
    }
}

/// Why a holder asks twice, and the name that answers the second question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Protection {
    /// `database`, `container`, `launchd job`, `system process`, `Docker`, `protected process`.
    pub kind: &'static str,
    /// What the user types: the container's name, else the process's.
    pub name: String,
}

/// One process that holds the port, as the first listing showed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Holder {
    /// Its entry on the port (the first, when TCP and UDP both have one).
    pub entry: PortEntry,
    /// `Some` when the listing protects the pid on any of its sockets, as `free_plan` reads it.
    pub protection: Option<Protection>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FreeDecision {
    /// Nothing holds the port.
    AlreadyFree,
    /// Show the holders, say why, kill nothing.
    Refuse { holders: Vec<Holder>, reason: String },
    /// `--dry-run`: show the holders and what each would take.
    DryRun { holders: Vec<Holder> },
    /// Ask (`ask_first` is false with `--yes`), then every protected holder's name, then kill.
    Proceed { holders: Vec<Holder>, ask_first: bool },
}

/// What `portreaper <port>` does with the first listing. Pure: no question is asked here, so
/// every refusal that needs none is decided before one is printed.
pub(crate) fn plan_free(entries: &[PortEntry], opts: &FreeOpts, stdin_is_terminal: bool) -> FreeDecision {
    let holders = holders_of(entries, opts.port);
    if holders.is_empty() {
        return FreeDecision::AlreadyFree;
    }
    for holder in &holders {
        let picked: Vec<&PortEntry> =
            entries.iter().filter(|e| e.pid == holder.entry.pid && e.port == opts.port).collect();
        if let KillStep::Refuse(_) = kill_step(&picked) {
            let mut names: Vec<&str> = picked.iter().filter_map(|e| e.container.as_deref()).collect();
            names.sort_unstable();
            names.dedup();
            let reason = format!(
                "port {} is published by {} containers ({}); stop the one you mean with `docker stop <name>`",
                opts.port,
                names.len(),
                names.join(", ")
            );
            return FreeDecision::Refuse { holders, reason };
        }
    }
    if opts.dry_run {
        return FreeDecision::DryRun { holders };
    }
    let protected = holders.iter().any(|h| h.protection.is_some());
    if protected && (opts.json || !stdin_is_terminal) {
        let reason = "a protected process needs a terminal to confirm in".into();
        return FreeDecision::Refuse { holders, reason };
    }
    if !opts.yes && (opts.json || !stdin_is_terminal) {
        let reason = "no terminal to ask in. Pass --yes to kill without asking".into();
        return FreeDecision::Refuse { holders, reason };
    }
    FreeDecision::Proceed { holders, ask_first: !opts.yes }
}

/// The distinct pids on `port`, sorted by pid (the order `free_plan` answers in), each with its
/// first entry there and whether the listing protects the pid.
fn holders_of(entries: &[PortEntry], port: u16) -> Vec<Holder> {
    let mut pids: Vec<u32> = entries.iter().filter(|e| e.port == port).map(|e| e.pid).collect();
    pids.sort_unstable();
    pids.dedup();
    pids.into_iter()
        .filter_map(|pid| {
            let mine = || entries.iter().filter(move |e| e.pid == pid);
            let on_port = || mine().filter(move |e| e.port == port);
            let entry = on_port().next()?;
            let protection = mine().any(|e| e.protected).then(|| {
                // The container's entry speaks for the pid when it has one on this port.
                protection_of(on_port().find(|e| e.container.is_some()).unwrap_or(entry))
            });
            Some(Holder { entry: entry.clone(), protection })
        })
        .collect()
}

/// Why `entry` is protected, in the words the user reads, and the name to type. First match
/// wins: a container, a database, a launchd job (a system one is a system process), a system
/// process, Docker itself, and whatever else the listing protects (another user's process).
pub(crate) fn protection_of(entry: &PortEntry) -> Protection {
    let process = entry.process_name.trim();
    // A process with no name still needs something to type: its port, which the user knows.
    let process = if process.is_empty() { entry.port.to_string() } else { process.to_string() };
    if let Some(container) = entry.container.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
        return Protection { kind: "container", name: container.to_string() };
    }
    let kind = if entry.category == Category::Db {
        "database"
    } else if let Some(job) = &entry.launchd {
        if job.system {
            "system process"
        } else {
            "launchd job"
        }
    } else if entry.category == Category::System {
        "system process"
    } else if crate::ports::is_docker_process(&entry.process_name, entry.exe.as_deref()) {
        "Docker"
    } else {
        "protected process"
    };
    Protection { kind, name: process }
}

/// The second confirmation: only the name itself, as printed, kills. Surrounding whitespace
/// (the newline) is not part of an answer; case is.
pub(crate) fn confirm_name(typed: &str, name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && typed.trim() == name
}

/// Whether the first question was answered yes: `y` or `yes`, any case. Anything else, an empty
/// line and the end of input included, is no.
fn is_yes(typed: &str) -> bool {
    matches!(typed.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

/// Runs `args` and answers the exit code. `input` is where the answers come from, `out` is
/// stdout and `err` is stderr.
pub(crate) fn run(
    args: &[String],
    core: &mut dyn Core,
    stdin_is_terminal: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match parse(args) {
        Err(message) => {
            say(err, format_args!("portreaper: {message}\n\n{USAGE}"));
            EXIT_USAGE
        }
        Ok(Cmd::Help) => {
            say(out, USAGE);
            EXIT_OK
        }
        Ok(Cmd::Version) => {
            say(out, format_args!("portreaper {}", env!("CARGO_PKG_VERSION")));
            EXIT_OK
        }
        Ok(Cmd::List(opts)) => run_list(&opts, core, out, err),
        Ok(Cmd::Free(opts)) => run_free(&opts, core, stdin_is_terminal, input, out, err),
    }
}

/// `portreaper list`: what the window shows, hidden ports left out unless `--all`.
fn run_list(opts: &ListOpts, core: &mut dyn Core, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let entries = match core.list() {
        Ok(entries) => entries,
        Err(e) => {
            say(err, format_args!("Could not read listening ports: {e}"));
            return EXIT_FAILED;
        }
    };
    let entries = if opts.all {
        entries
    } else {
        let hidden = core.hidden_ports().unwrap_or_else(|e| {
            say(err, format_args!("portreaper: could not read the hidden ports ({e}); listing every port"));
            Vec::new()
        });
        crate::hidden::visible(entries, &hidden)
    };
    if opts.json {
        let list: Vec<Value> = entries.iter().map(|e| entry_json(e, opts.command)).collect();
        say(out, pretty(&Value::Array(list)));
    } else if entries.is_empty() {
        say(out, "No listening ports.");
    } else {
        say(out, render_table(&entries, opts.command));
    }
    EXIT_OK
}

/// `portreaper <port>`: list, decide, ask, list again, and kill what `free_plan` still allows.
fn run_free(
    opts: &FreeOpts,
    core: &mut dyn Core,
    stdin_is_terminal: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let port = opts.port;
    let entries = match core.list() {
        Ok(entries) => entries,
        Err(e) => {
            say(err, format_args!("Could not read listening ports: {e}"));
            return EXIT_FAILED;
        }
    };
    let home = core.home();
    let show = |out: &mut dyn Write, holders: &[Holder]| {
        if !opts.json {
            for holder in holders {
                say(out, holder_line(holder, home.as_deref(), opts.command));
            }
        }
    };
    let report = |out: &mut dyn Write, holders: &[Holder], outcomes: &[KillOutcome]| {
        if opts.json {
            let holders: Vec<Value> = holders.iter().map(|h| entry_json(&h.entry, opts.command)).collect();
            say(out, pretty(&json!({ "port": port, "holders": holders, "outcomes": outcomes })));
        }
    };

    let (holders, ask_first) = match plan_free(&entries, opts, stdin_is_terminal) {
        FreeDecision::AlreadyFree => {
            if !opts.json {
                say(out, format_args!("Port {port} is free."));
            }
            report(out, &[], &[]);
            return EXIT_OK;
        }
        FreeDecision::Refuse { holders, reason } => {
            show(out, &holders);
            say(err, format_args!("Not killed: {reason}."));
            report(out, &holders, &[]);
            return EXIT_NOT_KILLED;
        }
        FreeDecision::DryRun { holders } => {
            show(out, &holders);
            if !opts.json {
                for holder in &holders {
                    let subject = subject_of(holder);
                    match &holder.protection {
                        Some(protection) => {
                            say(out, format_args!("Would ask twice for {subject}: protected ({}).", protection.kind));
                        }
                        None => say(out, format_args!("Would kill {subject}.")),
                    }
                }
            }
            report(out, &holders, &[]);
            return EXIT_NOT_KILLED;
        }
        FreeDecision::Proceed { holders, ask_first } => (holders, ask_first),
    };

    show(out, &holders);
    let containers_only = holders.iter().all(|h| h.protection.as_ref().is_some_and(|p| p.kind == "container"));
    if ask_first {
        let verb = if containers_only { "Stop" } else { "Kill" };
        let question = match holders.len() {
            1 => format!("{verb} it? [y/N] "),
            n => format!("{verb} all {n}? [y/N] "),
        };
        if !is_yes(&ask(input, err, &question)) {
            say(out, "Left alone.");
            return EXIT_NOT_KILLED;
        }
    }
    // The second question, once per protected holder. Its answer is the only thing that makes a
    // target `confirmed`; one name not typed, and no target at all is sent.
    for holder in &holders {
        let Some(protection) = &holder.protection else {
            continue;
        };
        if let Some(warning) = launchd_warning(&holder.entry) {
            say(err, warning);
        }
        let verb = if protection.kind == "container" { "stop" } else { "kill" };
        let question =
            format!("This is {}. Type its name ({}) to {verb} it: ", with_article(protection.kind), protection.name);
        if !confirm_name(&ask(input, err, &question), &protection.name) {
            say(out, "Left alone.");
            return EXIT_NOT_KILLED;
        }
    }
    let targets: Vec<KillTarget> = holders
        .iter()
        .map(|h| KillTarget { pid: h.entry.pid, started_at: h.entry.started_at, confirmed: h.protection.is_some() })
        .collect();

    // The answers took time. Whatever holds the port now is judged again, by the core's rule.
    let fresh = match core.list() {
        Ok(entries) => entries,
        Err(e) => {
            say(err, format_args!("Could not read listening ports: {e}"));
            return EXIT_FAILED;
        }
    };
    let plan = free_plan(&fresh, port, &targets);
    if plan.is_empty() {
        if !opts.json {
            say(out, format_args!("Port {port} is free."));
        }
        report(out, &holders, &[]);
        return EXIT_OK;
    }
    let mut outcomes: Vec<KillOutcome> = Vec::with_capacity(plan.len());
    for (pid, step) in plan {
        let picked: Vec<&PortEntry> = fresh.iter().filter(|e| e.pid == pid && e.port == port).collect();
        let name = picked.first().map_or("", |e| e.process_name.as_str());
        let project = picked.first().and_then(|e| e.project.as_ref()).map(|p| p.name.as_str());
        let (subject, outcome) = match step {
            FreeStep::Refuse { reason } => (None, KillOutcome::Refused { pid, reason }),
            FreeStep::Kill { started_at } => match kill_step(&picked) {
                KillStep::Signal => {
                    (Some(format!("{name} ({pid})")), core.kill(&KillRequest { pid, force: opts.force, started_at }))
                }
                KillStep::StopContainer(container) => {
                    let outcome = core.stop_container(&container, opts.force, pid);
                    (Some(format!("container {container}")), outcome)
                }
                KillStep::Refuse(reason) => (Some(format!("{name} ({pid})")), KillOutcome::Refused { pid, reason }),
            },
        };
        if !opts.json || !matches!(outcome, KillOutcome::Killed { .. } | KillOutcome::NotFound { .. }) {
            let (to_err, line) = outcome_line(&outcome, port, subject.as_deref(), project, opts.force);
            say(if to_err { &mut *err } else { &mut *out }, line);
        }
        outcomes.push(outcome);
    }
    report(out, &holders, &outcomes);
    exit_code(&outcomes)
}

/// 1 when a kill failed, else 3 when one was refused, else 0: every holder is gone.
fn exit_code(outcomes: &[KillOutcome]) -> u8 {
    if outcomes.iter().any(|o| matches!(o, KillOutcome::Failed { .. })) {
        EXIT_FAILED
    } else if outcomes.iter().any(|o| matches!(o, KillOutcome::Refused { .. })) {
        EXIT_NOT_KILLED
    } else {
        EXIT_OK
    }
}

/// One outcome as a line, and whether it belongs on stderr. `subject` is `node (48213)` or
/// `container web`; `None` when the core refused before anything was chosen (its reason names
/// the process itself).
fn outcome_line(
    outcome: &KillOutcome,
    port: u16,
    subject: Option<&str>,
    project: Option<&str>,
    forced: bool,
) -> (bool, String) {
    let subject = subject.unwrap_or("it");
    let project = project.map(|name| format!(" · {name}")).unwrap_or_default();
    match outcome {
        KillOutcome::Killed { graceful, .. } if *graceful || forced => {
            (false, format!("Freed :{port} · {subject}{project}."))
        }
        KillOutcome::Killed { .. } => {
            (false, format!("Freed :{port} · {subject}{project} (with SIGKILL: it ignored SIGTERM)."))
        }
        KillOutcome::NotFound { .. } => (false, format!("Freed :{port} · {subject} was already gone.")),
        KillOutcome::Refused { reason, .. } => {
            let reason = reason.replace("refresh and try again", "run it again");
            let reason = reason.trim_end_matches('.');
            match subject {
                "it" => (true, format!("Not killed: {reason}.")),
                subject => (true, format!("Not killed: {subject}: {reason}.")),
            }
        }
        KillOutcome::Failed { error, .. } => {
            (true, format!("Could not kill {subject}: {}.", error.trim_end_matches('.')))
        }
    }
}

/// What a protected holder that launchd runs is told before its second question: the kill may
/// not last, and what stops it for good when the entry carries that.
fn launchd_warning(entry: &PortEntry) -> Option<String> {
    let job = entry.launchd.as_ref()?;
    let comes_back = match job.restarts {
        Some(false) => return None,
        Some(true) => "launchd will start it again.",
        None => "launchd may start it again.",
    };
    Some(match &job.stop_command {
        Some(command) => format!("{comes_back} To stop it for good: {command}"),
        None => comes_back.to_string(),
    })
}

/// `a database`, `a container`, `Docker`.
fn with_article(kind: &str) -> String {
    if kind == "Docker" {
        kind.to_string()
    } else {
        format!("a {kind}")
    }
}

/// `node (48213)`, or `container web`.
fn subject_of(holder: &Holder) -> String {
    match &holder.protection {
        Some(Protection { kind: "container", name }) => format!("container {name}"),
        _ => format!("{} ({})", holder.entry.process_name, holder.entry.pid),
    }
}

/// `shop-api (main)`, `shop-api`, or `—` when the core does not know: never a guess.
fn project_cell(entry: &PortEntry) -> String {
    match &entry.project {
        Some(project) => match &project.branch {
            Some(branch) => format!("{} ({branch})", project.name),
            None => project.name.clone(),
        },
        None => "—".into(),
    }
}

/// `node · Next.js`, or `node`.
fn process_cell(entry: &PortEntry) -> String {
    match &entry.framework {
        Some(framework) => format!("{} · {framework}", entry.process_name),
        None => entry.process_name.clone(),
    }
}

/// `3000`, `5353/udp`, or `stdio` for a portless entry.
fn port_cell(entry: &PortEntry) -> String {
    match (entry.port, entry.protocol) {
        (0, _) => "stdio".into(),
        (port, Protocol::Tcp) => port.to_string(),
        (port, Protocol::Udp) => format!("{port}/udp"),
    }
}

/// `path` with the user's home written `~`.
fn tilde(path: &str, home: Option<&str>) -> String {
    match home.and_then(|home| path.strip_prefix(home)) {
        Some("") => "~".into(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// One holder as `portreaper <port>` shows it:
/// `:3000  shop-api (main)  node · Next.js  pid 48213  ~/work/shop-api`, then why it is protected.
fn holder_line(holder: &Holder, home: Option<&str>, command: bool) -> String {
    let entry = &holder.entry;
    let mut line =
        format!(":{}  {}  {}  pid {}", port_cell(entry), project_cell(entry), process_cell(entry), entry.pid);
    if let Some(cwd) = &entry.cwd {
        line.push_str("  ");
        line.push_str(&tilde(cwd, home));
    }
    match &holder.protection {
        Some(Protection { kind: "container", name }) => line.push_str(&format!("  protected: container {name}")),
        Some(protection) => line.push_str(&format!("  protected: {}", protection.kind)),
        None => {}
    }
    if command && !entry.command.is_empty() {
        line.push_str("\n    ");
        line.push_str(&entry.command);
    }
    line
}

/// The table of `portreaper list`: the entries in the listing's order, in the window's words.
pub(crate) fn render_table(entries: &[PortEntry], command: bool) -> String {
    let mut header = vec!["PORT", "PROJECT", "PROCESS", "PID", "NOTES"];
    if command {
        header.push("COMMAND");
    }
    let mut rows: Vec<Vec<String>> = vec![header.into_iter().map(str::to_string).collect()];
    for entry in entries {
        let mut notes: Vec<String> = Vec::new();
        if entry.orphan {
            notes.push("zombie".into());
        }
        if entry.protected {
            notes.push("protected".into());
        }
        if let Some(container) = &entry.container {
            notes.push(format!("container {container}"));
        }
        let mut row =
            vec![port_cell(entry), project_cell(entry), process_cell(entry), entry.pid.to_string(), notes.join(" · ")];
        if command {
            row.push(entry.command.clone());
        }
        rows.push(row);
    }
    let columns = rows[0].len();
    let widths: Vec<usize> =
        (0..columns).map(|c| rows.iter().map(|row| row[c].chars().count()).max().unwrap_or(0)).collect();
    rows.iter()
        .map(|row| {
            let mut line = String::new();
            for (c, cell) in row.iter().enumerate() {
                line.push_str(cell);
                if c + 1 < columns {
                    let pad = widths[c] - cell.chars().count() + 2;
                    line.extend(std::iter::repeat_n(' ', pad));
                }
            }
            line.trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// One entry for `--json`: the contract's names (`src/types.ts`), the fields the spec lists and
/// no other. `command` only when asked for: a command line can hold a secret.
pub(crate) fn entry_json(entry: &PortEntry, command: bool) -> Value {
    let mut value = json!({
        "port": entry.port,
        "protocol": entry.protocol,
        "address": entry.address,
        "bind": entry.bind,
        "pid": entry.pid,
        "processName": entry.process_name,
        "cwd": entry.cwd,
        "project": entry.project.as_ref().map(|p| json!({
            "name": p.name,
            "root": p.root,
            "branch": p.branch,
            "tool": p.tool,
        })),
        "category": entry.category,
        "framework": entry.framework,
        "protected": entry.protected,
        "orphan": entry.orphan,
        "container": entry.container,
        "launchd": entry.launchd.as_ref().map(|job| json!({ "label": job.label })),
        "startedAt": entry.started_at,
        "memoryBytes": entry.memory_bytes,
    });
    if command {
        value["command"] = Value::String(entry.command.clone());
    }
    value
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

/// Prints the question on `err` (stderr: stdout stays the result) and reads one line of answer.
/// The end of input is an empty answer, which is a no to both questions.
fn ask(input: &mut dyn BufRead, err: &mut dyn Write, question: &str) -> String {
    let _ = write!(err, "{question}");
    let _ = err.flush();
    let mut answer = String::new();
    match input.read_line(&mut answer) {
        Ok(_) => answer,
        Err(_) => String::new(),
    }
}

/// One line on `to`. A reader that went away (`portreaper list | head -1`) is not an error
/// worth a panic: the line is dropped.
fn say(to: &mut dyn Write, line: impl std::fmt::Display) {
    let _ = writeln!(to, "{line}");
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::model::{BindScope, LaunchdJob, ProjectInfo, ProjectKind};

    fn entry(port: u16, pid: u32, name: &str) -> PortEntry {
        PortEntry {
            port,
            protocol: Protocol::Tcp,
            bind: BindScope::Loopback,
            address: "127.0.0.1".into(),
            pid,
            process_name: name.into(),
            command: format!("{name} --token=hunter2"),
            cwd: Some("/Users/ada/work/shop-api".into()),
            exe: Some(format!("/opt/homebrew/bin/{name}")),
            user: Some("ada".into()),
            memory_bytes: 1024,
            started_at: Some(100),
            parent_pid: Some(50),
            orphan: false,
            project: None,
            protected: false,
            category: Category::Web,
            framework: None,
            container: None,
            launchd: None,
        }
    }

    fn database(port: u16, pid: u32) -> PortEntry {
        PortEntry { protected: true, category: Category::Db, cwd: None, ..entry(port, pid, "postgres") }
    }

    fn container(port: u16, pid: u32, name: &str) -> PortEntry {
        PortEntry { protected: true, container: Some(name.into()), cwd: None, ..entry(port, pid, "com.docker.backend") }
    }

    fn job(restarts: Option<bool>, stop_command: Option<&str>, system: bool) -> LaunchdJob {
        LaunchdJob {
            label: "homebrew.mxcl.postgresql@16".into(),
            restarts,
            brew: None,
            stop_command: stop_command.map(str::to_string),
            system,
        }
    }

    fn in_project(entry: PortEntry, name: &str, branch: Option<&str>) -> PortEntry {
        let project = ProjectInfo {
            name: name.into(),
            root: format!("/Users/ada/work/{name}"),
            kind: ProjectKind::Node,
            branch: branch.map(str::to_string),
            tool: Some("next".into()),
        };
        PortEntry { project: Some(project), ..entry }
    }

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    fn free_opts(line: &str) -> FreeOpts {
        match parse(&args(line)) {
            Ok(Cmd::Free(opts)) => opts,
            other => panic!("{line:?} is not a free: {other:?}"),
        }
    }

    /// A machine that answers from a script and remembers what it was asked to kill.
    #[derive(Default)]
    struct Fake {
        /// One listing per call, in order; the last one repeats. Empty: listing fails.
        listings: VecDeque<Vec<PortEntry>>,
        hidden: Option<Result<Vec<u16>, String>>,
        lists: usize,
        killed: Vec<KillRequest>,
        stopped: Vec<(String, bool, u32)>,
        /// What a kill answers; `Killed`, gracefully, when `None`.
        answer: Option<KillOutcome>,
    }

    impl Fake {
        fn with(listings: &[&[PortEntry]]) -> Self {
            Self { listings: listings.iter().map(|l| l.to_vec()).collect(), ..Self::default() }
        }
    }

    impl Core for Fake {
        fn list(&mut self) -> Result<Vec<PortEntry>, String> {
            self.lists += 1;
            match self.listings.len() {
                0 => Err("could not read listening sockets: boom".into()),
                1 => Ok(self.listings[0].clone()),
                _ => Ok(self.listings.pop_front().unwrap_or_default()),
            }
        }

        fn hidden_ports(&mut self) -> Result<Vec<u16>, String> {
            self.hidden.clone().unwrap_or_else(|| Ok(Vec::new()))
        }

        fn kill(&mut self, request: &KillRequest) -> KillOutcome {
            self.killed.push(request.clone());
            self.answer.clone().unwrap_or(KillOutcome::Killed { pid: request.pid, graceful: true, waited_ms: 12 })
        }

        fn stop_container(&mut self, name: &str, force: bool, pid: u32) -> KillOutcome {
            self.stopped.push((name.to_string(), force, pid));
            KillOutcome::Killed { pid, graceful: !force, waited_ms: 40 }
        }

        fn home(&self) -> Option<String> {
            Some("/Users/ada".into())
        }
    }

    /// One run: the exit code, stdout and stderr.
    fn go(core: &mut Fake, line: &str, terminal: bool, typed: &str) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&args(line), core, terminal, &mut typed.as_bytes(), &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn only_a_launch_without_arguments_is_the_apps() {
        let os = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(cli_args(os(&[])), None);
        assert_eq!(cli_args(os(&["/Applications/PortReaper.app/Contents/MacOS/portreaper"])), None);
        assert_eq!(cli_args(os(&["portreaper", "-psn_0_184365"])), None, "macOS's serial number is no argument");
        assert_eq!(cli_args(os(&["portreaper", "list"])), Some(args("list")));
        assert_eq!(cli_args(os(&["portreaper", "--bogus"])), Some(args("--bogus")), "unknown is still ours");
        assert_eq!(cli_args(os(&["portreaper", ""])), Some(vec![String::new()]), "an empty argument is one too");
        assert_eq!(cli_args(os(&["portreaper", "-psn_0_1", "3000"])), Some(args("3000")));
    }

    #[test]
    fn an_unknown_argument_is_usage_and_touches_nothing() {
        for line in ["--bogus", "3000 3001", "kill 3000", "0", "65536", "-9", "3000 --all", "list --yes", "3000 --json"] {
            let mut core = Fake::with(&[&[entry(3000, 10, "node")]]);
            let (code, out, err) = go(&mut core, line, true, "y\n");
            assert_eq!(code, EXIT_USAGE, "{line}");
            assert!(out.is_empty(), "{line}: {out}");
            assert!(err.contains("Usage:"), "{line}: {err}");
            assert_eq!((core.lists, core.killed.len(), core.stopped.len()), (0, 0, 0), "{line}");
        }
    }

    #[test]
    fn parse_reads_every_command_and_option() {
        assert_eq!(parse(&args("list")), Ok(Cmd::List(ListOpts::default())));
        assert_eq!(
            parse(&args("list --json --all --command")),
            Ok(Cmd::List(ListOpts { json: true, all: true, command: true }))
        );
        let plain = FreeOpts { port: 3000, json: false, command: false, yes: false, force: false, dry_run: false };
        assert_eq!(parse(&args("3000")), Ok(Cmd::Free(plain)));
        assert_eq!(parse(&args("-y 3000 -f")), Ok(Cmd::Free(FreeOpts { yes: true, force: true, ..plain })));
        assert_eq!(parse(&args("3000 --yes --force")), Ok(Cmd::Free(FreeOpts { yes: true, force: true, ..plain })));
        assert_eq!(parse(&args("3000 -n")), Ok(Cmd::Free(FreeOpts { dry_run: true, ..plain })));
        assert_eq!(parse(&args("3000 --dry-run --json")), Ok(Cmd::Free(FreeOpts { dry_run: true, json: true, ..plain })));
        assert_eq!(parse(&args("3000 --json --yes")), Ok(Cmd::Free(FreeOpts { json: true, yes: true, ..plain })));
        assert_eq!(parse(&args("3000 --command")), Ok(Cmd::Free(FreeOpts { command: true, ..plain })));
        assert_eq!(parse(&args("65535")), Ok(Cmd::Free(FreeOpts { port: 65535, ..plain })));
        assert_eq!(parse(&args("03000")), Ok(Cmd::Free(plain)));
        assert_eq!(parse(&args("--help")), Ok(Cmd::Help));
        assert_eq!(parse(&args("3000 --yes -h")), Ok(Cmd::Help), "help wins: it kills nothing");
        assert_eq!(parse(&args("--version")), Ok(Cmd::Version));
        assert_eq!(parse(&args("-V")), Ok(Cmd::Version));
    }

    #[test]
    fn parse_refuses_what_it_does_not_know() {
        let refused = |line: &str| parse(&args(line)).expect_err(line);
        assert!(refused("").contains("`list` or a port"));
        assert!(refused("--yes").contains("`list` or a port"));
        assert!(refused("3000 3001").contains("one thing at a time"));
        assert!(refused("list 3000").contains("one thing at a time"));
        assert!(refused("0").contains("not a port"), "port 0 is the portless entries'");
        assert!(refused("65536").contains("not a port"));
        assert!(refused("99999999999999999999").contains("not a port"));
        assert!(refused("+3000").contains("neither"), "a sign is not a digit");
        assert!(refused("3000a").contains("neither"));
        assert!(refused("node").contains("neither"), "no kill by name");
        assert!(refused("-9").contains("unknown option -9"));
        assert!(refused("-yf 3000").contains("unknown option -yf"));
        assert!(refused("3000 --version").contains("unknown option"), "the version only alone");
        assert!(refused("3000 --all").contains("--all belongs to"));
        assert!(refused("list --yes").contains("--yes belongs to"));
        assert!(refused("list --force").contains("--force belongs to"));
        assert!(refused("list -n").contains("--dry-run belongs to"));
        assert!(refused("3000 --json").contains("--json never asks"));
        assert_eq!(parse(&[String::new()]).expect_err("empty"), "\"\" is neither `list` nor a port number");
    }

    #[test]
    fn plan_free_decides_before_any_question() {
        let node = entry(3000, 10, "node");
        let other = entry(3000, 20, "vite");
        let elsewhere = entry(4000, 30, "node");
        let entries = vec![node.clone(), other.clone(), elsewhere];
        let holders = |decision: &FreeDecision| match decision {
            FreeDecision::Refuse { holders, .. } | FreeDecision::DryRun { holders } | FreeDecision::Proceed { holders, .. } => {
                holders.iter().map(|h| (h.entry.pid, h.protection.clone())).collect::<Vec<_>>()
            }
            FreeDecision::AlreadyFree => Vec::new(),
        };

        assert_eq!(plan_free(&entries, &free_opts("5000"), true), FreeDecision::AlreadyFree);

        // Unprotected: ask in a terminal, go with --yes, refuse with neither.
        let ask = plan_free(&entries, &free_opts("3000"), true);
        assert!(matches!(ask, FreeDecision::Proceed { ask_first: true, .. }));
        assert_eq!(holders(&ask), [(10, None), (20, None)], "both holders, by pid; the one on :4000 is not one");
        assert!(matches!(plan_free(&entries, &free_opts("3000 --yes"), true), FreeDecision::Proceed { ask_first: false, .. }));
        assert!(matches!(plan_free(&entries, &free_opts("3000 --yes"), false), FreeDecision::Proceed { ask_first: false, .. }));
        match plan_free(&entries, &free_opts("3000"), false) {
            FreeDecision::Refuse { reason, .. } => assert!(reason.starts_with("no terminal to ask in"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(plan_free(&entries, &free_opts("3000 --dry-run"), false), FreeDecision::DryRun { .. }));

        // Protected: a terminal, whatever else is said.
        let db = vec![database(5432, 612)];
        let name = Some(Protection { kind: "database", name: "postgres".into() });
        let twice = plan_free(&db, &free_opts("5432"), true);
        assert!(matches!(twice, FreeDecision::Proceed { ask_first: true, .. }));
        assert_eq!(holders(&twice), [(612, name.clone())]);
        let yes = plan_free(&db, &free_opts("5432 --yes"), true);
        assert!(matches!(yes, FreeDecision::Proceed { ask_first: false, .. }));
        assert_eq!(holders(&yes), [(612, name)], "--yes takes the first question away and leaves the second");
        for (line, terminal) in [("5432", false), ("5432 --yes", false), ("5432 --yes --json", true), ("5432 --yes --json", false)] {
            match plan_free(&db, &free_opts(line), terminal) {
                FreeDecision::Refuse { reason, .. } => assert_eq!(reason, "a protected process needs a terminal to confirm in"),
                other => panic!("{line}: {other:?}"),
            }
        }
        assert!(matches!(plan_free(&db, &free_opts("5432 --dry-run --json"), false), FreeDecision::DryRun { .. }));

        // One protected holder among unprotected ones refuses the whole port without a terminal.
        let mixed = vec![entry(8080, 10, "node"), database(8080, 612)];
        assert!(matches!(plan_free(&mixed, &free_opts("8080 --yes"), false), FreeDecision::Refuse { .. }));
        assert!(matches!(plan_free(&mixed, &free_opts("8080 --yes"), true), FreeDecision::Proceed { .. }));
    }

    #[test]
    fn a_pid_protected_on_another_socket_is_protected_on_this_one() {
        // As `ports::listing` hands it out, every row of the pid says so; this is the list that does not.
        let entries = vec![entry(3000, 10, "node"), PortEntry { protected: true, ..entry(5432, 10, "node") }];
        match plan_free(&entries, &free_opts("3000 --yes"), false) {
            FreeDecision::Refuse { holders, .. } => assert!(holders[0].protection.is_some()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn two_containers_on_one_port_are_refused_by_name() {
        let udp = PortEntry { protocol: Protocol::Udp, ..container(8080, 900, "dns") };
        let entries = vec![container(8080, 900, "web"), udp];
        match plan_free(&entries, &free_opts("8080"), true) {
            FreeDecision::Refuse { reason, .. } => assert_eq!(
                reason,
                "port 8080 is published by 2 containers (dns, web); stop the one you mean with `docker stop <name>`"
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn protection_says_why_and_what_to_type() {
        let of = |entry: &PortEntry| {
            let p = protection_of(entry);
            (p.kind, p.name)
        };
        assert_eq!(of(&database(5432, 612)), ("database", "postgres".into()));
        assert_eq!(of(&container(8080, 900, "web")), ("container", "web".into()), "the container's name, not Docker's");
        // A database in a container is the container: that is what gets stopped.
        let db_container = PortEntry { category: Category::Db, ..container(5433, 900, "pg") };
        assert_eq!(of(&db_container), ("container", "pg".into()));
        // A `brew services` database is a database; launchd is the warning, not the reason.
        let brewed = PortEntry { launchd: Some(job(Some(true), Some("brew services stop postgresql@16"), false)), ..database(5432, 612) };
        assert_eq!(of(&brewed), ("database", "postgres".into()));
        let agent = PortEntry { protected: true, launchd: Some(job(None, None, false)), ..entry(11434, 700, "ollama") };
        assert_eq!(of(&agent), ("launchd job", "ollama".into()));
        let apple = PortEntry { protected: true, launchd: Some(job(Some(true), None, true)), ..entry(7000, 400, "ControlCenter") };
        assert_eq!(of(&apple), ("system process", "ControlCenter".into()));
        let daemon = PortEntry { protected: true, category: Category::System, ..entry(5000, 401, "rapportd") };
        assert_eq!(of(&daemon), ("system process", "rapportd".into()));
        let backend = PortEntry { protected: true, category: Category::Other, ..entry(2375, 900, "com.docker.backend") };
        assert_eq!(of(&backend), ("Docker", "com.docker.backend".into()));
        let theirs = PortEntry { protected: true, category: Category::Other, user: Some("root".into()), ..entry(8000, 77, "python3") };
        assert_eq!(of(&theirs), ("protected process", "python3".into()));
        let nameless = PortEntry { protected: true, category: Category::Other, ..entry(8000, 78, "  ") };
        assert_eq!(of(&nameless), ("protected process", "8000".into()), "something to type, always");
    }

    #[test]
    fn only_the_name_itself_confirms() {
        assert!(confirm_name("postgres", "postgres"));
        assert!(confirm_name("postgres\n", "postgres"));
        assert!(confirm_name("  postgres \r\n", "postgres"));
        assert!(!confirm_name("Postgres\n", "postgres"), "case counts");
        assert!(!confirm_name("postgre\n", "postgres"));
        assert!(!confirm_name("postgres 16\n", "postgres"));
        assert!(!confirm_name("y\n", "postgres"));
        assert!(!confirm_name("yes\n", "postgres"));
        assert!(!confirm_name("\n", "postgres"));
        assert!(!confirm_name("", "postgres"), "the end of input");
        assert!(!confirm_name("", ""), "an empty name confirms nothing");
        assert!(!confirm_name("\n", "  "));
    }

    #[test]
    fn a_free_port_is_said_to_be_free() {
        let mut core = Fake::with(&[&[entry(4000, 30, "node")]]);
        let (code, out, err) = go(&mut core, "3000", true, "");
        assert_eq!((code, out.as_str(), err.as_str()), (EXIT_OK, "Port 3000 is free.\n", ""));
        assert_eq!(core.lists, 1);
    }

    #[test]
    fn an_unprotected_holder_is_shown_asked_and_killed() {
        let node = PortEntry { framework: Some("Next.js".into()), ..in_project(entry(3000, 48213, "node"), "shop-api", Some("main")) };
        let mut core = Fake::with(&[&[node.clone()]]);
        let (code, out, err) = go(&mut core, "3000", true, "y\n");
        assert_eq!(code, EXIT_OK);
        assert_eq!(
            out,
            ":3000  shop-api (main)  node · Next.js  pid 48213  ~/work/shop-api\nFreed :3000 · node (48213) · shop-api.\n"
        );
        assert_eq!(err, "Kill it? [y/N] ", "the question is stderr's");
        assert_eq!(core.killed, [KillRequest { pid: 48213, force: false, started_at: Some(100) }]);
        assert_eq!(core.lists, 2, "once to show, once more before the signal");

        for answer in ["n\n", "\n", "", "no\n", "yy\n", "node\n"] {
            let mut core = Fake::with(&[&[node.clone()]]);
            let (code, out, _) = go(&mut core, "3000", true, answer);
            assert_eq!(code, EXIT_NOT_KILLED, "{answer:?}");
            assert!(out.ends_with("Left alone.\n"), "{answer:?}: {out}");
            assert!(core.killed.is_empty(), "{answer:?}");
        }
        for answer in ["Y\n", "yes\n", " YES \n"] {
            let mut core = Fake::with(&[&[node.clone()]]);
            assert_eq!(go(&mut core, "3000", true, answer).0, EXIT_OK, "{answer:?}");
            assert_eq!(core.killed.len(), 1, "{answer:?}");
        }
    }

    #[test]
    fn yes_and_force_skip_the_question_and_the_grace() {
        let mut core = Fake::with(&[&[entry(3000, 10, "node")]]);
        let (code, out, err) = go(&mut core, "3000 --yes --force", false, "");
        assert_eq!(code, EXIT_OK);
        assert!(out.ends_with("Freed :3000 · node (10).\n"), "{out}");
        assert_eq!(err, "", "nothing asked");
        assert_eq!(core.killed, [KillRequest { pid: 10, force: true, started_at: Some(100) }]);
    }

    #[test]
    fn no_terminal_and_no_yes_kills_nothing() {
        let mut core = Fake::with(&[&[entry(3000, 10, "node")]]);
        let (code, out, err) = go(&mut core, "3000", false, "y\n");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert!(out.starts_with(":3000  —  node  pid 10"), "the holder is still shown: {out}");
        assert_eq!(err, "Not killed: no terminal to ask in. Pass --yes to kill without asking.\n");
        assert!(core.killed.is_empty(), "a piped `y` is not an answer");
        assert_eq!(core.lists, 1);
    }

    #[test]
    fn several_holders_get_one_question_and_one_outcome_each() {
        let mut core = Fake::with(&[&[entry(3000, 10, "node"), entry(3000, 20, "vite"), entry(4000, 30, "node")]]);
        let (code, out, err) = go(&mut core, "3000", true, "y\n");
        assert_eq!(code, EXIT_OK);
        assert_eq!(err, "Kill all 2? [y/N] ");
        assert!(out.contains("Freed :3000 · node (10).") && out.contains("Freed :3000 · vite (20)."), "{out}");
        assert_eq!(core.killed.iter().map(|r| r.pid).collect::<Vec<_>>(), [10, 20], "never the one on :4000");
    }

    #[test]
    fn a_protected_holder_is_killed_only_by_its_name_typed_in_a_terminal() {
        let db = [database(5432, 612)];

        let mut core = Fake::with(&[&db]);
        let (code, out, err) = go(&mut core, "5432", true, "y\npostgres\n");
        assert_eq!(code, EXIT_OK);
        assert!(out.starts_with(":5432  —  postgres  pid 612  protected: database\n"), "{out}");
        assert_eq!(err, "Kill it? [y/N] This is a database. Type its name (postgres) to kill it: ");
        assert_eq!(core.killed, [KillRequest { pid: 612, force: false, started_at: Some(100) }]);

        // The second answer is the name: not a yes, not a near miss, not silence.
        for typed in ["y\ny\n", "y\nyes\n", "y\nPostgres\n", "y\n5432\n", "y\n\n", "y\n", "n\npostgres\n"] {
            let mut core = Fake::with(&[&db]);
            let (code, out, _) = go(&mut core, "5432", true, typed);
            assert_eq!(code, EXIT_NOT_KILLED, "{typed:?}");
            assert!(out.ends_with("Left alone.\n"), "{typed:?}");
            assert!(core.killed.is_empty(), "{typed:?}");
            assert_eq!(core.lists, 1, "{typed:?}: declined before the second listing");
        }

        // --yes answers the first question only.
        let mut core = Fake::with(&[&db]);
        let (code, _, err) = go(&mut core, "5432 --yes", true, "postgres\n");
        assert_eq!(code, EXIT_OK);
        assert_eq!(err, "This is a database. Type its name (postgres) to kill it: ", "one question left");
        assert_eq!(core.killed.len(), 1);
        let mut core = Fake::with(&[&db]);
        assert_eq!(go(&mut core, "5432 --yes", true, "y\n").0, EXIT_NOT_KILLED);
        assert!(core.killed.is_empty(), "--yes and a `y` are still not the name");

        // No terminal, or --json: refused before any question, the right name on stdin or not.
        for (line, terminal) in [("5432", false), ("5432 --yes", false), ("5432 --yes --json", true), ("5432 --force --yes", false)] {
            let mut core = Fake::with(&[&db]);
            let (code, _, err) = go(&mut core, line, terminal, "y\npostgres\npostgres\n");
            assert_eq!(code, EXIT_NOT_KILLED, "{line}");
            assert_eq!(err, "Not killed: a protected process needs a terminal to confirm in.\n", "{line}");
            assert!(core.killed.is_empty(), "{line}");
            assert_eq!(core.lists, 1, "{line}");
        }
    }

    #[test]
    fn one_name_not_typed_spares_every_holder_of_the_port() {
        let both = [entry(8080, 10, "node"), database(8080, 612)];
        let mut core = Fake::with(&[&both]);
        let (code, _, err) = go(&mut core, "8080", true, "y\nnope\n");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert!(err.starts_with("Kill all 2? [y/N] This is a database."), "{err}");
        assert!(core.killed.is_empty(), "not even the unprotected one");

        let mut core = Fake::with(&[&both]);
        assert_eq!(go(&mut core, "8080", true, "y\npostgres\n").0, EXIT_OK);
        assert_eq!(core.killed.iter().map(|r| r.pid).collect::<Vec<_>>(), [10, 612]);
    }

    #[test]
    fn a_container_is_stopped_by_its_name_and_docker_is_not_signalled() {
        let web = [container(8080, 900, "web")];
        let mut core = Fake::with(&[&web]);
        let (code, out, err) = go(&mut core, "8080", true, "y\nweb\n");
        assert_eq!(code, EXIT_OK);
        assert_eq!(out, ":8080  —  com.docker.backend  pid 900  protected: container web\nFreed :8080 · container web.\n");
        assert_eq!(err, "Stop it? [y/N] This is a container. Type its name (web) to stop it: ");
        assert_eq!(core.stopped, [("web".to_string(), false, 900)]);
        assert!(core.killed.is_empty(), "Docker's backend gets no signal");

        let mut core = Fake::with(&[&web]);
        assert_eq!(go(&mut core, "8080 --force", true, "y\nweb\n").0, EXIT_OK);
        assert_eq!(core.stopped, [("web".to_string(), true, 900)], "--force is `docker kill`");

        let mut core = Fake::with(&[&web]);
        assert_eq!(go(&mut core, "8080", true, "y\ncom.docker.backend\n").0, EXIT_NOT_KILLED);
        assert!(core.stopped.is_empty(), "the name is the container's");
    }

    #[test]
    fn a_launchd_job_is_told_it_comes_back_before_its_name_is_asked() {
        let brewed = PortEntry {
            launchd: Some(job(Some(true), Some("brew services stop postgresql@16"), false)),
            ..database(5432, 612)
        };
        let mut core = Fake::with(&[&[brewed.clone()]]);
        let (code, _, err) = go(&mut core, "5432 --yes", true, "postgres\n");
        assert_eq!(code, EXIT_OK, "the kill did what it says, whatever launchd does next");
        assert_eq!(
            err,
            "launchd will start it again. To stop it for good: brew services stop postgresql@16\n\
             This is a database. Type its name (postgres) to kill it: "
        );

        let warning = |job: LaunchdJob| launchd_warning(&PortEntry { launchd: Some(job), ..brewed.clone() });
        assert_eq!(warning(job(None, None, false)).as_deref(), Some("launchd may start it again."));
        assert_eq!(warning(job(Some(true), None, true)).as_deref(), Some("launchd will start it again."), "a system job gets no command");
        assert_eq!(warning(job(Some(false), Some("launchctl bootout x"), false)), None, "it stays down: nothing to warn of");
        assert_eq!(launchd_warning(&database(5432, 612)), None);
    }

    #[test]
    fn a_port_that_changed_hands_while_the_question_stood_is_refused() {
        let shown = entry(3000, 10, "node");

        // The same pid number, another process: another start time.
        let reused = PortEntry { started_at: Some(200), ..entry(3000, 10, "vite") };
        let mut core = Fake::with(&[&[shown.clone()], &[reused]]);
        let (code, _, err) = go(&mut core, "3000", true, "y\n");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert!(err.ends_with("Not killed: port 3000 is now held by vite (10), not the process you chose; run it again.\n"), "{err}");
        assert!(core.killed.is_empty());

        // Another pid took it; the one that was shown is gone.
        let mut core = Fake::with(&[&[shown.clone()], &[entry(3000, 51190, "vite")]]);
        let (code, _, err) = go(&mut core, "3000 --yes", false, "");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert!(err.contains("now held by vite (51190)"), "{err}");
        assert!(core.killed.is_empty());

        // The shown one is still there and a newcomer joined: only the shown one is killed.
        let mut core = Fake::with(&[&[shown.clone()], &[shown.clone(), entry(3000, 51190, "vite")]]);
        let (code, out, err) = go(&mut core, "3000 --yes", false, "");
        assert_eq!(code, EXIT_NOT_KILLED, "the port is not free");
        assert!(out.contains("Freed :3000 · node (10)."), "{out}");
        assert!(err.contains("now held by vite (51190)"), "{err}");
        assert_eq!(core.killed.iter().map(|r| r.pid).collect::<Vec<_>>(), [10]);

        // It became protected in between (launchd answered late): the core refuses it unconfirmed.
        let now_protected = PortEntry { protected: true, ..shown.clone() };
        let mut core = Fake::with(&[&[shown.clone()], &[now_protected]]);
        let (code, _, err) = go(&mut core, "3000 --yes", false, "");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert!(err.contains("node (10) is protected and was not confirmed; run it again"), "{err}");
        assert!(core.killed.is_empty());

        // It left on its own: the port is free, and that is success.
        let mut core = Fake::with(&[&[shown], &[entry(4000, 30, "node")]]);
        let (code, out, _) = go(&mut core, "3000 --yes", false, "");
        assert_eq!(code, EXIT_OK);
        assert!(out.ends_with("Port 3000 is free.\n"), "{out}");
        assert!(core.killed.is_empty());
    }

    #[test]
    fn dry_run_shows_and_kills_nothing() {
        let mut core = Fake::with(&[&[entry(8080, 10, "node"), database(8080, 612)]]);
        let (code, out, err) = go(&mut core, "8080 --dry-run", false, "");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert!(out.ends_with("Would kill node (10).\nWould ask twice for postgres (612): protected (database).\n"), "{out}");
        assert_eq!(err, "");
        assert_eq!((core.lists, core.killed.len()), (1, 0));
    }

    #[test]
    fn the_cores_answers_decide_the_exit_code() {
        let run_with = |answer: KillOutcome| {
            let mut core = Fake { answer: Some(answer), ..Fake::with(&[&[entry(3000, 10, "node")]]) };
            go(&mut core, "3000 --yes", false, "")
        };
        let (code, out, _) = run_with(KillOutcome::Killed { pid: 10, graceful: false, waited_ms: 3100 });
        assert_eq!(code, EXIT_OK);
        assert!(out.ends_with("Freed :3000 · node (10) (with SIGKILL: it ignored SIGTERM).\n"), "{out}");
        let (code, out, _) = run_with(KillOutcome::NotFound { pid: 10 });
        assert_eq!(code, EXIT_OK);
        assert!(out.ends_with("Freed :3000 · node (10) was already gone.\n"), "{out}");
        let (code, _, err) = run_with(KillOutcome::Refused { pid: 10, reason: "not permitted: it belongs to another user".into() });
        assert_eq!(code, EXIT_NOT_KILLED);
        assert_eq!(err, "Not killed: node (10): not permitted: it belongs to another user.\n");
        let (code, _, err) = run_with(KillOutcome::Failed { pid: 10, error: "still alive after SIGKILL".into() });
        assert_eq!(code, EXIT_FAILED);
        assert_eq!(err, "Could not kill node (10): still alive after SIGKILL.\n");

        let mut core = Fake::default();
        let (code, out, err) = go(&mut core, "3000", true, "y\n");
        assert_eq!((code, out.as_str()), (EXIT_FAILED, ""));
        assert_eq!(err, "Could not read listening ports: could not read listening sockets: boom\n");
    }

    #[test]
    fn json_is_one_document_on_stdout_and_never_asks() {
        let node = in_project(entry(3000, 10, "node"), "shop-api", None);
        let mut core = Fake::with(&[&[node.clone()]]);
        let (code, out, err) = go(&mut core, "3000 --json --yes", true, "");
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));
        let doc: Value = serde_json::from_str(&out).expect("stdout is JSON and nothing else");
        assert_eq!(doc["port"], 3000);
        assert_eq!(doc["holders"][0]["pid"], 10);
        assert_eq!(doc["holders"][0]["project"]["name"], "shop-api");
        assert_eq!(doc["outcomes"], json!([{ "status": "killed", "pid": 10, "graceful": true, "waitedMs": 12 }]));

        let mut core = Fake::with(&[&[node.clone()]]);
        let (code, out, _) = go(&mut core, "3000 --json --dry-run", false, "");
        assert_eq!(code, EXIT_NOT_KILLED);
        let doc: Value = serde_json::from_str(&out).unwrap();
        assert_eq!((doc["holders"].as_array().unwrap().len(), doc["outcomes"].as_array().unwrap().len()), (1, 0));
        assert!(core.killed.is_empty());

        let mut core = Fake::with(&[&[entry(4000, 30, "node")]]);
        let (code, out, _) = go(&mut core, "3000 --json --yes", false, "");
        assert_eq!(code, EXIT_OK);
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), json!({ "port": 3000, "holders": [], "outcomes": [] }));

        // A refusal is still one document on stdout; the reason is stderr's.
        let mut core = Fake::with(&[&[database(5432, 612)]]);
        let (code, out, err) = go(&mut core, "5432 --json --yes", true, "");
        assert_eq!(code, EXIT_NOT_KILLED);
        assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["holders"][0]["protected"], true);
        assert!(err.starts_with("Not killed:"), "{err}");
    }

    #[test]
    fn a_command_line_is_printed_only_when_asked_for() {
        let node = entry(3000, 10, "node");
        let plain = entry_json(&node, false);
        assert!(plain.get("command").is_none(), "{plain}");
        assert!(!plain.to_string().contains("hunter2"));
        assert_eq!(entry_json(&node, true)["command"], "node --token=hunter2");
        let mut keys: Vec<&str> = plain.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "address", "bind", "category", "container", "cwd", "framework", "launchd", "memoryBytes", "orphan",
                "pid", "port", "processName", "project", "protected", "protocol", "startedAt"
            ],
            "the fields the spec lists: no exe, no user, no parent"
        );
        assert_eq!((&plain["protocol"], &plain["bind"], &plain["category"]), (&json!("tcp"), &json!("loopback"), &json!("web")));
        assert_eq!(plain["project"], Value::Null, "unknown is null, not a guess");
        let brewed = PortEntry { launchd: Some(job(Some(true), Some("brew services stop x"), false)), ..database(5432, 612) };
        assert_eq!(entry_json(&brewed, false)["launchd"], json!({ "label": "homebrew.mxcl.postgresql@16" }));

        for (line, shown) in [("list", false), ("list --command", true), ("list --json", false), ("list --json --command", true)] {
            let mut core = Fake::with(&[&[node.clone()]]);
            let (code, out, _) = go(&mut core, line, false, "");
            assert_eq!(code, EXIT_OK, "{line}");
            assert_eq!(out.contains("hunter2"), shown, "{line}: {out}");
        }
        for (line, shown) in [("3000 --dry-run", false), ("3000 --dry-run --command", true), ("3000 --yes --json", false)] {
            let mut core = Fake::with(&[&[node.clone()]]);
            let (_, out, err) = go(&mut core, line, false, "");
            assert_eq!(out.contains("hunter2") || err.contains("hunter2"), shown, "{line}");
        }
    }

    #[test]
    fn the_table_uses_the_windows_words() {
        let entries = vec![
            PortEntry { framework: Some("Next.js".into()), ..in_project(entry(3000, 48213, "node"), "shop-api", Some("main")) },
            PortEntry { orphan: true, framework: Some("Vite".into()), ..entry(5173, 51022, "node") },
            database(5432, 612),
            PortEntry { protocol: Protocol::Udp, ..entry(5353, 700, "mdns") },
            PortEntry { framework: Some("nginx".into()), ..in_project(container(8080, 1290, "web"), "shop-api", Some("wp-12")) },
            PortEntry { port: 0, orphan: true, address: "stdio".into(), framework: Some("MCP".into()), ..entry(0, 50114, "node") },
        ];
        let expected = "\
PORT      PROJECT           PROCESS                     PID    NOTES
3000      shop-api (main)   node · Next.js              48213
5173      —                 node · Vite                 51022  zombie
5432      —                 postgres                    612    protected
5353/udp  —                 mdns                        700
8080      shop-api (wp-12)  com.docker.backend · nginx  1290   protected · container web
stdio     —                 node · MCP                  50114  zombie";
        assert_eq!(render_table(&entries, false), expected);
        assert!(!render_table(&entries, false).contains('\u{1b}'), "no colour codes");
        let with_commands = render_table(&entries, true);
        assert_eq!(with_commands.lines().next().unwrap().split_whitespace().last(), Some("COMMAND"));
        assert!(with_commands.lines().nth(1).unwrap().ends_with("node --token=hunter2"), "{with_commands}");
    }

    #[test]
    fn list_leaves_the_hidden_ports_out_unless_all() {
        let entries = [entry(3000, 10, "node"), entry(5000, 400, "ControlCenter"), entry(7000, 400, "ControlCenter")];
        let hidden = || Some(Ok(vec![5000, 7000]));

        let mut core = Fake { hidden: hidden(), ..Fake::with(&[&entries]) };
        let (code, out, err) = go(&mut core, "list", false, "");
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));
        assert!(out.contains("3000") && !out.contains("5000") && !out.contains("7000"), "{out}");

        let mut core = Fake { hidden: hidden(), ..Fake::with(&[&entries]) };
        let (_, out, _) = go(&mut core, "list --all", false, "");
        assert!(out.contains("5000") && out.contains("7000"), "{out}");

        let mut core = Fake { hidden: hidden(), ..Fake::with(&[&entries]) };
        let (_, out, _) = go(&mut core, "list --json", false, "");
        let ports: Vec<u64> = serde_json::from_str::<Value>(&out).unwrap().as_array().unwrap().iter().map(|e| e["port"].as_u64().unwrap()).collect();
        assert_eq!(ports, [3000]);

        // A store that cannot be read hides nothing, and says so on stderr.
        let mut core = Fake { hidden: Some(Err("settings.json: expected value".into())), ..Fake::with(&[&entries]) };
        let (code, out, err) = go(&mut core, "list", false, "");
        assert_eq!(code, EXIT_OK);
        assert!(out.contains("5000"), "{out}");
        assert_eq!(err, "portreaper: could not read the hidden ports (settings.json: expected value); listing every port\n");

        // A hidden port can still be freed by number: the user named it.
        let mut core = Fake { hidden: hidden(), ..Fake::with(&[&[entry(5000, 77, "flask")]]) };
        assert_eq!(go(&mut core, "5000 --yes", false, "").0, EXIT_OK);
        assert_eq!(core.killed.len(), 1);

        let mut core = Fake::with(&[&[]]);
        assert_eq!(go(&mut core, "list", false, "").1, "No listening ports.\n");
        let mut core = Fake::with(&[&[]]);
        assert_eq!(go(&mut core, "list --json", false, "").1, "[]\n");
        let mut core = Fake::default();
        let (code, _, err) = go(&mut core, "list", false, "");
        assert_eq!(code, EXIT_FAILED);
        assert!(err.starts_with("Could not read listening ports:"), "{err}");
    }

    #[test]
    fn help_and_version_read_nothing() {
        let mut core = Fake::with(&[&[entry(3000, 10, "node")]]);
        let (code, out, err) = go(&mut core, "--help", false, "");
        assert_eq!((code, err.as_str()), (EXIT_OK, ""));
        assert!(out.starts_with("Usage:"));
        let (code, out, _) = go(&mut core, "--version", false, "");
        assert_eq!((code, out), (EXIT_OK, format!("portreaper {}\n", env!("CARGO_PKG_VERSION"))));
        assert_eq!(core.lists, 0);
    }

    #[test]
    fn a_home_directory_is_written_as_a_tilde() {
        assert_eq!(tilde("/Users/ada/work/shop-api", Some("/Users/ada")), "~/work/shop-api");
        assert_eq!(tilde("/Users/ada", Some("/Users/ada")), "~");
        assert_eq!(tilde("/Users/adam/work", Some("/Users/ada")), "/Users/adam/work", "another user's home is not ours");
        assert_eq!(tilde("/tmp/x", Some("/Users/ada")), "/tmp/x");
        assert_eq!(tilde("/tmp/x", None), "/tmp/x");
    }

    /// The whole path against the machine itself. macOS only: the paths and `nc` are its.
    #[cfg(target_os = "macos")]
    mod on_this_machine {
        use super::*;

        /// The variable that turns [`listen_until_killed`] from a no-op into a listener.
        const LISTEN_ON: &str = "PORTREAPER_CLI_TEST_LISTEN";

        /// Not a test of anything: the listener [`Listener::spawn`] starts as a child, by running
        /// this test binary again with `--ignored` and the port in [`LISTEN_ON`]. A copy of
        /// `/usr/bin/nc` would not do (macOS kills a platform binary run from another path), and
        /// `nc` itself is a system path, which the listing protects. Without the variable, as
        /// under `cargo test -- --ignored`, it returns at once. It holds the port for a minute at
        /// most, so a child nobody reaped still ends.
        #[test]
        #[ignore = "a helper the real-listener test runs as its child"]
        fn listen_until_killed() {
            let Some(port) = std::env::var(LISTEN_ON).ok().and_then(|port| port.parse::<u16>().ok()) else {
                return;
            };
            let listener = std::net::TcpListener::bind(("127.0.0.1", port)).expect("bind the port the parent chose");
            std::thread::sleep(std::time::Duration::from_secs(60));
            drop(listener);
        }

        /// A listener this test spawned, on a port nobody else holds. Killed and reaped on drop,
        /// whatever the assertions did.
        struct Listener {
            child: std::process::Child,
            port: u16,
        }

        impl Listener {
            /// A child listening on a free loopback port: `/usr/bin/nc` when `system` (a system
            /// path, so protected), else this test binary as [`listen_until_killed`] (the user's
            /// own, so not).
            fn spawn(system: bool) -> Option<Self> {
                use std::process::{Command, Stdio};

                let port = {
                    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
                    probe.local_addr().unwrap().port()
                };
                let mut command = if system {
                    let nc = std::path::Path::new("/usr/bin/nc");
                    if !nc.exists() {
                        return None;
                    }
                    let mut command = Command::new(nc);
                    command.args(["-l", "127.0.0.1", &port.to_string()]);
                    command
                } else {
                    let mut command = Command::new(std::env::current_exe().expect("this test binary"));
                    command
                        .args(["--exact", "cli::tests::on_this_machine::listen_until_killed", "--ignored"])
                        .env(LISTEN_ON, port.to_string());
                    command
                };
                let child = command
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .expect("spawn a listener");
                Some(Self { child, port })
            }

            /// Waits until the real listing shows this child, and only this child, on the port.
            /// The tests kill by port: they must not run before that is true.
            fn listed(&self) -> Option<PortEntry> {
                for _ in 0..60 {
                    let on_port: Vec<PortEntry> =
                        crate::ports::list().expect("list ports").into_iter().filter(|e| e.port == self.port).collect();
                    if let [only] = on_port.as_slice() {
                        if only.pid == self.child.id() {
                            return Some(only.clone());
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                None
            }

            fn alive(&mut self) -> bool {
                matches!(self.child.try_wait(), Ok(None))
            }
        }

        impl Drop for Listener {
            fn drop(&mut self) {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }

        fn real(line: &str, terminal: bool, typed: &str) -> (u8, String, String) {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let code = run(&args(line), &mut RealCore, terminal, &mut typed.as_bytes(), &mut out, &mut err);
            (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
        }

        /// The whole path against the machine: a real socket, the real listing, a real signal, sent
        /// only to the child this test spawned.
        #[test]
        fn a_real_listener_is_spared_without_consent_and_freed_with_it() {
            let Some(mut listener) = Listener::spawn(false) else {
                return;
            };
            let entry = listener.listed().expect("the listing shows our child alone on its port");
            assert!(!entry.protected, "this test binary, run by the user, is nobody's to protect: {entry:?}");
            let port = listener.port;

            let (code, _, err) = real(&port.to_string(), false, "y\n");
            assert_eq!(code, EXIT_NOT_KILLED, "{err}");
            let (code, out, _) = real(&format!("{port} --dry-run"), false, "");
            assert_eq!(code, EXIT_NOT_KILLED);
            assert!(out.contains(&format!("pid {}", listener.child.id())), "{out}");
            assert!(listener.alive(), "no --yes, no terminal, a dry run: still listening");

            let (code, out, err) = real(&format!("{port} --yes"), false, "");
            assert_eq!(code, EXIT_OK, "{out}{err}");
            assert!(out.contains(&format!("Freed :{port}")), "{out}");
            assert!(crate::ports::list().unwrap().iter().all(|e| e.port != port), "the port is free");
            assert!(!listener.alive());
        }

        /// `/usr/bin/nc` is a system path, so the real listing protects it: no flag kills it without
        /// a terminal, and in one only its name does.
        #[test]
        fn a_real_protected_listener_survives_everything_but_its_name() {
            let Some(mut listener) = Listener::spawn(true) else {
                return;
            };
            let entry = listener.listed().expect("the listing shows our child alone on its port");
            assert!(entry.protected, "{entry:?}");
            let port = listener.port;

            for line in [format!("{port} --yes"), format!("{port} --yes --force"), format!("{port} --yes --json")] {
                let (code, _, err) = real(&line, false, "y\nnc\n");
                assert_eq!(code, EXIT_NOT_KILLED, "{line}");
                assert!(err.contains("needs a terminal"), "{line}: {err}");
            }
            let (code, _, _) = real(&port.to_string(), true, "y\ny\n");
            assert_eq!(code, EXIT_NOT_KILLED);
            assert!(listener.alive(), "nothing short of its name reached it");

            let (code, out, err) = real(&port.to_string(), true, &format!("y\n{}\n", entry.process_name));
            assert_eq!(code, EXIT_OK, "{out}{err}");
            assert!(!listener.alive());
        }
    }
}
