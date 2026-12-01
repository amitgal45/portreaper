//! Start at login starts the installed copy, not the copy that asked first.
//!
//! The autostart plugin's login item is a LaunchAgent, `~/Library/LaunchAgents/PortReaper.plist`,
//! and its `ProgramArguments` name one binary by its full path. The plugin writes the file when
//! start at login goes from off to on, and "on" only means that the file exists. So the copy that
//! ran first kept the item for good: a download opened where it landed, the app opened inside its
//! disk image, a build in a work folder. Whatever was installed or updated afterwards, macOS
//! started that old copy at login, or nothing once it was deleted, while Preferences showed the
//! switch on. An update replaces the copy it runs from and could not help: the item named
//! another one.
//!
//! [`repair`] runs once per launch of a release build, after the first-run rule. When start at
//! login is on and the item names another binary than this one, this copy takes the item if it
//! outranks the copy named there ([`should_take_over`], pure and tested): a copy that is gone
//! loses to any copy, a copy outside the Applications folders loses to one inside them, and two
//! copies of the same [`Standing`] leave the item alone, so it never flips between them. A copy
//! macOS runs from a place that will not be there at the next login ([`is_temporary`]) takes
//! nothing, and neither does a dev build, which would point the item at `target/debug`. Taking
//! it is the plugin's own `enable`, which writes this binary's path. Start at login that is off
//! stays off: no file, nothing to repair.

use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use tauri::{AppHandle, Manager};
#[cfg(target_os = "macos")]
use tauri_plugin_autostart::ManagerExt as _;

#[cfg(target_os = "macos")]
use crate::tray::{info, warn};

/// Where a user's LaunchAgents live, under their home: where the autostart plugin writes its own.
#[cfg(target_os = "macos")]
const LAUNCH_AGENTS: &str = "Library/LaunchAgents";
/// Where apps are installed for every user of the Mac.
const APPLICATIONS: &str = "/Applications";
/// The same for one user, under their home.
const USER_APPLICATIONS: &str = "Applications";
/// Where disk images mount. An app opened inside its image runs from here until the image is
/// ejected.
const VOLUMES: &str = "/Volumes";
/// The folder macOS runs a downloaded app from when it was opened without being moved first
/// (App Translocation): a random read-only path under the temp directory, gone after a restart.
const TRANSLOCATION: &str = "AppTranslocation";

/// How much a copy counts when another one holds the login item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    /// Not on disk any more: deleted, moved or renamed.
    Gone,
    /// On disk, outside the Applications folders: Downloads, a build folder.
    Elsewhere,
    /// Under `/Applications` or `~/Applications`: where the disk image and the cask put it.
    Installed,
}

/// Only a release build looks at the login item: a dev build runs from `target/debug`.
pub fn repairs_login_item(debug: bool) -> bool {
    !debug
}

/// The standing of the copy whose binary is `binary`. `exists` is whether that file is on disk;
/// `home` is the user's home, and without it only `/Applications` counts as installed.
pub fn standing(binary: &Path, exists: bool, home: Option<&Path>) -> Standing {
    if !exists {
        return Standing::Gone;
    }
    let installed =
        binary.starts_with(APPLICATIONS) || home.is_some_and(|home| binary.starts_with(home.join(USER_APPLICATIONS)));
    if installed {
        Standing::Installed
    } else {
        Standing::Elsewhere
    }
}

/// Whether macOS runs `binary` from a place that will not be there at the next login: a mounted
/// disk image, or the folder of App Translocation.
pub fn is_temporary(binary: &Path) -> bool {
    binary.starts_with(VOLUMES) || binary.components().any(|part| part.as_os_str() == TRANSLOCATION)
}

/// Whether the copy that runs now (`running`, its binary) takes the login item from the copy the
/// item names (`registered`, on disk or not). Only a copy of a higher [`Standing`] does, and
/// never one that runs from a temporary place.
pub fn should_take_over(registered: &Path, registered_exists: bool, running: &Path, home: Option<&Path>) -> bool {
    registered != running
        && !is_temporary(running)
        && standing(running, true, home) > standing(registered, registered_exists, home)
}

/// The binary a LaunchAgent starts: the first of its `ProgramArguments`, when that is a full
/// path. Anything else names nothing this module can compare.
pub fn program_of(agent: &plist::Value) -> Option<PathBuf> {
    let program = agent.as_dictionary()?.get("ProgramArguments")?.as_array()?.first()?.as_string()?;
    let program = Path::new(program);
    program.is_absolute().then(|| program.to_path_buf())
}

/// The binary the LaunchAgent in the file at `agent_file` starts. `None` when there is no such
/// file (start at login is off) or it names no binary.
pub fn registered_program(agent_file: &Path) -> Option<PathBuf> {
    program_of(&crate::launchd::read_plist(agent_file)?)
}

/// Called once from `setup`, after the first-run rule: when start at login is on and its item
/// names another copy that this one outranks, the item is rewritten to start this copy. Every
/// failure is a warning; the app starts either way.
#[cfg(target_os = "macos")]
pub fn repair(app: &AppHandle) {
    if !repairs_login_item(cfg!(debug_assertions)) {
        return;
    }
    let home = match app.path().home_dir() {
        Ok(home) => home,
        Err(e) => {
            warn(format_args!("could not find the home folder; the login item is left as it is: {e}"));
            return;
        }
    };
    // The plugin's own file name: the app's name, as `tauri_plugin_autostart::init` was given none.
    let agent_file = home.join(LAUNCH_AGENTS).join(format!("{}.plist", app.package_info().name));
    let Some(registered) = registered_program(&agent_file) else {
        if agent_file.exists() {
            warn(format_args!(
                "the login item at {} names no binary; turn Start at login off and on to rewrite it",
                agent_file.display()
            ));
        }
        return;
    };
    // What the plugin's `enable` writes: this binary, with every symlink resolved.
    let running = match std::env::current_exe().and_then(|exe| exe.canonicalize()) {
        Ok(running) => running,
        Err(e) => {
            warn(format_args!("could not find this copy's own path; the login item is left as it is: {e}"));
            return;
        }
    };
    if !should_take_over(&registered, registered.exists(), &running, Some(&home)) {
        return;
    }
    match app.autolaunch().enable() {
        Ok(()) => info(format_args!(
            "start at login now starts this copy ({}); it named {}",
            running.display(),
            registered.display()
        )),
        Err(e) => warn(format_args!(
            "start at login still names {}; could not point it at this copy: {e}",
            registered.display()
        )),
    }
}

/// The login item is a LaunchAgent on macOS only; elsewhere the plugin keeps its own record.
#[cfg(not(target_os = "macos"))]
pub fn repair<R: tauri::Runtime>(_app: &tauri::AppHandle<R>) {}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/dev";
    const INSTALLED: &str = "/Applications/PortReaper.app/Contents/MacOS/portreaper";
    const BUILD: &str = "/Users/dev/work/portreaper/builds/PortReaper.app/Contents/MacOS/portreaper";
    const DOWNLOADS: &str = "/Users/dev/Downloads/PortReaper.app/Contents/MacOS/portreaper";
    const TRANSLOCATED: &str =
        "/private/var/folders/zz/pz2x/T/AppTranslocation/7C1D2A54-9A0B-4D7E-8C59-1F2E3D4C5B6A/d/PortReaper.app/Contents/MacOS/portreaper";
    const DISK_IMAGE: &str = "/Volumes/PortReaper/PortReaper.app/Contents/MacOS/portreaper";

    fn takes_over(registered: &str, registered_exists: bool, running: &str) -> bool {
        should_take_over(Path::new(registered), registered_exists, Path::new(running), Some(Path::new(HOME)))
    }

    /// The report this module answers: the item named a build of 0.2.0 in a work folder, written
    /// by the first release build that ever ran, while /Applications had been updated ever since.
    #[test]
    fn the_installed_copy_takes_the_item_from_a_copy_in_a_build_folder() {
        assert!(takes_over(BUILD, true, INSTALLED));
        assert!(takes_over(DOWNLOADS, true, INSTALLED), "first opened from Downloads, then moved");
    }

    #[test]
    fn a_copy_that_is_gone_gives_the_item_to_the_copy_that_runs() {
        assert!(takes_over(DOWNLOADS, false, INSTALLED));
        assert!(takes_over(DOWNLOADS, false, BUILD), "wherever it runs from: nothing else would start at login");
        assert!(takes_over(TRANSLOCATED, false, INSTALLED), "first opened in place; that folder is gone after a restart");
        assert!(takes_over(INSTALLED, false, DOWNLOADS), "the installed one was deleted");
    }

    #[test]
    fn the_copy_the_item_already_names_changes_nothing() {
        assert!(!takes_over(INSTALLED, true, INSTALLED));
        assert!(!takes_over(BUILD, true, BUILD));
    }

    #[test]
    fn a_stray_copy_never_takes_the_item_from_the_installed_one() {
        assert!(!takes_over(INSTALLED, true, BUILD), "a build run once must not become what starts at login");
        assert!(!takes_over(INSTALLED, true, DOWNLOADS));
    }

    #[test]
    fn two_copies_of_the_same_standing_leave_the_item_where_it_is() {
        assert!(!takes_over(BUILD, true, DOWNLOADS), "neither is installed: the one that was chosen stays");
        assert!(!takes_over(INSTALLED, true, "/Users/dev/Applications/PortReaper.app/Contents/MacOS/portreaper"));
        assert!(!takes_over(INSTALLED, true, "/Applications/PortReaper 2.app/Contents/MacOS/portreaper"));
    }

    #[test]
    fn a_copy_macos_runs_from_a_temporary_place_never_takes_the_item() {
        assert!(is_temporary(Path::new(TRANSLOCATED)));
        assert!(is_temporary(Path::new(DISK_IMAGE)));
        assert!(!is_temporary(Path::new(INSTALLED)));
        assert!(!is_temporary(Path::new(BUILD)));
        assert!(!takes_over(DOWNLOADS, false, TRANSLOCATED), "that path is random and read-only: nothing is there at login");
        assert!(!takes_over(DOWNLOADS, false, DISK_IMAGE), "the image is ejected");
        assert!(!takes_over(BUILD, true, TRANSLOCATED));
    }

    #[test]
    fn standing_is_gone_elsewhere_or_installed() {
        let home = Some(Path::new(HOME));
        assert_eq!(standing(Path::new(INSTALLED), true, home), Standing::Installed);
        assert_eq!(standing(Path::new("/Applications/Utilities/PortReaper.app/Contents/MacOS/portreaper"), true, home), Standing::Installed);
        assert_eq!(standing(Path::new("/Users/dev/Applications/PortReaper.app/Contents/MacOS/portreaper"), true, home), Standing::Installed);
        assert_eq!(standing(Path::new(BUILD), true, home), Standing::Elsewhere);
        assert_eq!(standing(Path::new(TRANSLOCATED), true, home), Standing::Elsewhere, "still mounted: on disk for now");
        assert_eq!(standing(Path::new(INSTALLED), false, home), Standing::Gone, "wherever it was");
        assert_eq!(standing(Path::new(BUILD), false, home), Standing::Gone);
        assert!(Standing::Gone < Standing::Elsewhere && Standing::Elsewhere < Standing::Installed);
    }

    #[test]
    fn only_a_real_applications_folder_counts_as_installed() {
        let home = Some(Path::new(HOME));
        for stray in [
            "/Users/dev/work/Applications/PortReaper.app/Contents/MacOS/portreaper",
            "/ApplicationsOld/PortReaper.app/Contents/MacOS/portreaper",
            "/Users/other/Applications/PortReaper.app/Contents/MacOS/portreaper",
            "/Users/dev/ApplicationsBackup/PortReaper.app/Contents/MacOS/portreaper",
        ] {
            assert_eq!(standing(Path::new(stray), true, home), Standing::Elsewhere, "{stray}");
        }
        let own = Path::new("/Users/dev/Applications/PortReaper.app/Contents/MacOS/portreaper");
        assert_eq!(standing(own, true, None), Standing::Elsewhere, "no home known: only /Applications is sure");
    }

    #[test]
    fn only_a_release_build_touches_the_login_item() {
        assert!(repairs_login_item(false));
        assert!(!repairs_login_item(true), "a dev build would point the item at target/debug");
    }

    /// The file exactly as the autostart plugin writes it (auto-launch 0.6.0), as found on the
    /// machine of the report.
    fn agent(program_arguments: &str) -> plist::Value {
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n  <dict>\n  <key>Label</key>\n  <string>PortReaper</string>\n  \
             <key>AssociatedBundleIdentifiers</key>\n  <array></array>\n  \
             <key>ProgramArguments</key>\n  {program_arguments}\n  \
             <key>RunAtLoad</key>\n  <true/>\n  </dict>\n</plist>"
        );
        plist::Value::from_reader_xml(xml.as_bytes()).expect("the fixture is a plist")
    }

    #[test]
    fn the_registered_binary_is_the_first_program_argument() {
        let written = agent(&format!("<array><string>{BUILD}</string></array>"));
        assert_eq!(program_of(&written).as_deref(), Some(Path::new(BUILD)));
        let with_args = agent(&format!("<array><string>{INSTALLED}</string><string>--hidden</string></array>"));
        assert_eq!(program_of(&with_args).as_deref(), Some(Path::new(INSTALLED)));
    }

    #[test]
    fn an_agent_that_names_no_binary_has_none() {
        assert_eq!(program_of(&agent("<array></array>")), None, "no argument");
        assert_eq!(program_of(&agent("<array><integer>7</integer></array>")), None, "not a string");
        assert_eq!(program_of(&agent("<array><string></string></array>")), None, "an empty path");
        assert_eq!(program_of(&agent("<array><string>portreaper</string></array>")), None, "not a full path");
        assert_eq!(program_of(&agent("<string>/Applications/PortReaper.app</string>")), None, "not a list");
        assert_eq!(program_of(&plist::Value::String("PortReaper".into())), None, "not a dictionary");
        let no_key = plist::Value::from_reader_xml(
            "<plist version=\"1.0\"><dict><key>Label</key><string>PortReaper</string></dict></plist>".as_bytes(),
        )
        .expect("the fixture is a plist");
        assert_eq!(program_of(&no_key), None, "no ProgramArguments");
    }

    #[test]
    fn the_registered_binary_is_read_from_the_agent_file() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let file = dir.path().join("PortReaper.plist");
        let mut written = Vec::new();
        agent(&format!("<array><string>{BUILD}</string></array>")).to_writer_xml(&mut written).expect("the fixture serializes");
        std::fs::write(&file, written).expect("the fixture is written");
        assert_eq!(registered_program(&file).as_deref(), Some(Path::new(BUILD)));
        assert_eq!(registered_program(&dir.path().join("missing.plist")), None, "no file: start at login is off");
        std::fs::write(&file, "not a plist").expect("the fixture is written");
        assert_eq!(registered_program(&file), None, "a file that is not a plist names nothing");
    }
}
