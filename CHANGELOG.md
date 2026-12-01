# Changelog

The section at the top is the next release's body: `.github/workflows/release.yml` copies the
section whose heading matches the tag (`v0.2.0` → `## 0.2.0`) into the GitHub Release, and the
app shows it in its update dialog. Add a section for every release before tagging it
(the recipe is in `CLAUDE.md`).

## 0.6.1

- **Start at login starts the installed copy:** the login item kept the path of the copy that
  first turned it on. If that was a copy opened from Downloads, or one since moved or deleted,
  login started an old PortReaper or nothing, even after an update. Now the copy in Applications
  takes the item over when it opens. Start at login that is off stays off.

## 0.6.0

- **New look:** a native macOS skin in light and dark: new icons, a flat sidebar with plain
  counts, one summary line where the four cards were, and an Inspector of flat sections.
- **Port list:** shorter rows, a coral selected row, and Kill only on the selected row and the
  one under the pointer or the keyboard focus.
- **Readable:** every text clears WCAG AA (4.5:1), light and dark.
- **⌘1–⌘4:** All ports, Dev servers, Local AI, Databases.
- **Look only:** apart from ⌘1–⌘4, the app behaves as in 0.5.2.

## 0.5.2

- **Safer kills:** before any signal, a kill checks that the pid is still the process you chose.
  A pid that now belongs to another process is refused, with a line that says so.
- **⌘⇧K frees only what it showed:** a process that took the port after the strip listed it is
  refused and named, and a database, Docker or system process is never killed without its
  second Enter.

## 0.5.1

- **New look:** the Prismatic Cut Socket icon in the Dock, Finder, menu bar, app and ⌘⇧K.
- **Hidden ports:** Preferences → General → Hidden ports, or "Hide :5000" in a row's menu.
- **launchd and brew services:** a launchd job is never a Zombie or reaped. A kill asks first
  unless it stays down, and offers the command that stops it for good; macOS's own always ask
  and get none.
- **Homebrew:** `brew install --cask amitgal45/tap/portreaper`, updated by every release.
- **Safer kills:** a process protected on one port asks on all of them, and no key typed outside
  the port list kills.

## 0.4.0

- **Agent & MCP Zombie Reaper (WP-23):** Detects orphaned background dev and agent processes that
  have been re-parented to `launchd` (`PID 1`) even when they hold no listening port (`stdio`),
  including `mcp-server-*` / `@modelcontextprotocol/*` / `fastmcp`, Playwright
  `chrome-headless-shell`, `vitest`, `jest`, `esbuild`, and `rust-analyzer`.
- Portless orphans show `stdio` in the Port column, Inspector, and Quick strip (`⌘⇧K`), are
  grouped by project and git branch, count toward the `Zombie` filter and reclaimable RAM total,
  and are reaped in one click via **Reap zombies** or the menu bar's **Kill lost-terminal
  servers**.
- Added Homebrew Cask (`packaging/homebrew/portreaper.rb`) for one-command installation.

## 0.3.0

- Preferences that take effect the moment they change: the Dock icon (or menu bar only), start
  at login, the two global shortcuts, the refresh rate, the kill default and notifications are
  stored, applied by the core and shared by the window and the menu bar. "Preferences…" in the
  menu-bar menu; "Start at login" there and in the window are one switch.
- One universal build: the same `.dmg` runs on Intel and Apple Silicon Macs.
- Preferences, in the window (⌘, or the sidebar's Settings): Show in Dock, Start at login, the refresh rate, both shortcuts with a recorder, Kill sends SIGKILL at once, Notifications, and Check for Updates. Every change saves as you make it. A first-run card says where the app lives and what ⌘⇧K does.
- Watch a port: "Watch :3000" in the row menu and the eye in the inspector. A notification and a
  toast when it frees up ("Port 3000 is free · node (48213) stopped listening.") or gets taken
  ("Port 3000 taken · node (51022) · shop-api"); a freed port lands in the Taskline. The sidebar's
  "Watching" counts the watched ports that are free and lists them with "Stop watching". Watches
  survive a restart.
- Every small text clears WCAG AA: the status pills are a tint with their ink, the filled buttons and badges use the ink shades, the tertiary grey is darker. The window opens at 1040×660 with a 340 px inspector.
- Docker containers by name: a port a container publishes shows the container instead of
  `com.docker.backend`, its image names the stack (PostgreSQL, Redis, Ollama…), and Kill stops
  the container (`docker stop`; ⌥ for `docker kill`) instead of taking Docker Desktop down.
- Signed with a Developer ID and notarized by Apple: a downloaded build opens on first launch,
  with no "Open Anyway".

## 0.2.1

- The repository is public and releases are published here. No change in the app.

## 0.2.0

- Every listening port, classified: TCP and UDP, IPv4 and IPv6 merged, with the process behind
  it and a category (web, api, db, ai, system, other); the stack named when the command line
  gives it away (Next.js, NestJS, PostgreSQL, Ollama); a public-LAN badge; zombies (dev servers
  that lost their terminal) and "Reap zombies" to free them all at once.
- The project behind the port: name from `package.json`, `Cargo.toml`, `pyproject.toml` or
  `go.mod`, the git branch, and the tool from the command line. Nothing is shown when unsure.
- The Board: a sidebar with category filters and the two alarms, summary cards, the table
  grouped by project, and the inspector (process tree, working directory, branch, bind address,
  full command, Kill and Restart) as a third column or a slide-over.
- The Taskline: everything PortReaper did this session, with timing and memory given back;
  kills from the menu bar and the strip included. Relaunch brings a killed process back.
- Kill in one click: SIGTERM, up to 3 s, then SIGKILL; ⌥-click forces; "Kill all" frees a project.
- Guards: never pid 0, pid 1 or itself; databases, Docker, system daemons and other users'
  processes are protected and ask a second time.
- ⌘⇧K from anywhere: the strip with the port most likely in your way already selected.
- Menu bar: the open-port count, one "Free :3000 · shop-api" item per port, ⌘⇧P for the window.
- Updates itself from GitHub Releases: signed bundles, checked at launch and every six hours,
  offered in a dialog and in the sidebar; "Check for Updates…" in the menu bar.
- Nothing leaves the machine besides the update check: no analytics, no crash reporting.
