//! Dual-mode binary argument dispatch (Plan Section 7).
//!
//! Decides before any Tauri/GTK initialization whether an invocation of the
//! unified `ghostless` binary should launch the desktop GUI, execute the
//! headless CLI, or exit immediately with a usage error (exit code `2`).
//!
//! Rules (`docs/TAURI_PLAN.md` §7):
//! - Zero arguments launch the GUI (help is `ghostless --help`).
//! - `edit <draft>` and `sessions --open <id>` open the GUI.
//! - Editor launch flags (`--folder`, `--draft`, `--session`, `--link-draft`)
//!   open the GUI with those targets, enforcing `editor/src/session.rs`
//!   exclusivity rules.
//! - Combining any editor launch flag with any CLI or GUI-entry subcommand is
//!   a usage error (exit `2`), while `--session` owned by `finish` or
//!   `snapshot` remains a CLI option.
//! - `--help`, `--version`, bare `--json`, `bridge`, maintenance commands, and
//!   all other subcommands run in CLI mode without initializing Tauri/GTK.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::PathBuf;

use clap::Parser;
use clap::error::ErrorKind;
use serde::{Deserialize, Serialize};

use crate::{Command, harness};

/// Exit code for usage errors (matches `ghostless-cmd` and Python `argparse`).
pub const USAGE_EXIT_CODE: i32 = 2;

/// Environment variable set on Linux in GUI mode to prevent blank WebKitGTK
/// WebViews under Wayland/Hyprland when the user has not explicitly configured it.
pub const WEBKIT_DMABUF_ENV: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Returns `true` when `WEBKIT_DISABLE_DMABUF_RENDERER` should be defaulted to
/// `"1"` on Linux GUI startup (only when unset; any user override, including
/// `"0"` or empty, is preserved).
#[must_use]
pub fn should_set_linux_dmabuf_guard(current: Option<&OsStr>) -> bool {
    current.is_none()
}

/// Editor launch flags that open the GUI when used at the top level.
const EDITOR_LAUNCH_FLAGS: &[&str] = &["--folder", "--draft", "--session", "--link-draft"];

/// CLI subcommands that define `--session` as their own CLI option.
const SUBCOMMANDS_WITH_SESSION_FLAG: &[&str] = &["finish", "snapshot"];

/// Dispatch outcome for the unified dual-mode `ghostless` binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// Launch the Tauri desktop GUI with the parsed launch options.
    Gui(LaunchOptions),
    /// Run the headless CLI (`ghostless_cmd::run`) and exit before Tauri/GTK init.
    Cli,
}

/// Launch configuration handed to the Tauri GUI on startup.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchOptions {
    /// Optional explicit voice project path (`--project DIR`).
    pub project: Option<PathBuf>,
    /// Target opened in the GUI window.
    pub target: LaunchTarget,
}

/// Target requested by a GUI launch invocation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LaunchTarget {
    /// Bare `ghostless` (or `ghostless --project DIR`): restore last workspace or show Welcome.
    #[default]
    Default,
    /// `ghostless --folder DIR`
    Folder { folder: PathBuf },
    /// `ghostless --draft FILE [--link-draft]`
    Draft { draft: PathBuf, link_draft: bool },
    /// `ghostless --session ID [--link-draft FILE]` or `ghostless sessions --open ID [--json]`
    Session {
        session_id: String,
        link_draft: Option<PathBuf>,
        json: bool,
    },
    /// `ghostless edit DRAFT [--section ...] [--origin ...] [--source ...] [--json]`
    Edit {
        draft: PathBuf,
        section: Option<String>,
        origin: String,
        sources: Vec<String>,
        json: bool,
    },
}

/// Usage error detected during dual-mode argument dispatch (always exits `2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchError {
    pub message: String,
    pub exit_code: i32,
}

impl DispatchError {
    #[must_use]
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            exit_code: USAGE_EXIT_CODE,
        }
    }
}

impl fmt::Display for DispatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DispatchError {}

#[derive(Debug, Parser)]
#[command(
    name = "ghostless",
    disable_version_flag = true,
    disable_help_subcommand = true
)]
struct DualModeCli {
    #[arg(short = 'V', long = "version")]
    version: bool,

    #[arg(long, value_name = "DIR")]
    folder: Option<PathBuf>,

    #[arg(long, value_name = "FILE")]
    draft: Option<PathBuf>,

    #[arg(long, value_name = "ID")]
    session: Option<String>,

    #[arg(long = "link-draft", value_name = "FILE", num_args = 0..=1)]
    link_draft: Option<Option<PathBuf>>,

    #[arg(long, value_name = "DIR")]
    project: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

/// Parse `args` (including `argv[0]`) and decide between GUI mode, CLI mode,
/// or a usage error (exit `2`) before any Tauri/GTK initialization.
pub fn dispatch<I, T>(args: I) -> Result<Mode, DispatchError>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString>,
{
    let raw_args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if raw_args.len() <= 1 {
        return Ok(Mode::Gui(LaunchOptions::default()));
    }

    let user_args = &raw_args[1..];

    // Maintenance commands (`install-skills`, `doctor`, `update`, ...) are
    // handled outside `enum Command`. Reject any editor launch flag combined
    // with a maintenance command; otherwise route directly to CLI mode.
    if let Some(first) = user_args.first() {
        let cmd_name = first.to_string_lossy();
        if harness::is_maintenance_command(&cmd_name) {
            if let Some(flag) = find_launch_flag_after_subcommand(&user_args[1..], &cmd_name) {
                return Err(DispatchError::usage(format!(
                    "ghostless: error: cannot combine editor launch flag {flag} with subcommand '{cmd_name}'"
                )));
            }
            return Ok(Mode::Cli);
        }
    }

    match DualModeCli::try_parse_from(&raw_args) {
        Ok(parsed) => classify_parsed(parsed),
        Err(err) => classify_parse_error(user_args, &err),
    }
}

fn classify_parsed(parsed: DualModeCli) -> Result<Mode, DispatchError> {
    let first_launch_flag = first_present_launch_flag(&parsed);

    if parsed.version {
        if let Some(flag) = first_launch_flag {
            return Err(DispatchError::usage(format!(
                "ghostless: error: cannot combine editor launch flag {flag} with --version"
            )));
        }
        return Ok(Mode::Cli);
    }

    if let Some(cmd) = parsed.command {
        if let Some(flag) = first_launch_flag {
            return Err(DispatchError::usage(format!(
                "ghostless: error: cannot combine editor launch flag {flag} with subcommand '{}'",
                cmd.name()
            )));
        }
        return match cmd {
            Command::Edit {
                draft,
                section,
                origin,
                sources,
                json,
                project,
            } => {
                let project = merge_project(parsed.project, project)?;
                Ok(Mode::Gui(LaunchOptions {
                    project,
                    target: LaunchTarget::Edit {
                        draft,
                        section,
                        origin,
                        sources,
                        json,
                    },
                }))
            }
            Command::Sessions {
                open: Some(session_id),
                json,
                project,
            } if !session_id.is_empty() => {
                let project = merge_project(parsed.project, project)?;
                Ok(Mode::Gui(LaunchOptions {
                    project,
                    target: LaunchTarget::Session {
                        session_id,
                        link_draft: None,
                        json,
                    },
                }))
            }
            _ => Ok(Mode::Cli),
        };
    }

    let link_flag = parsed.link_draft.is_some();
    let link_path = parsed.link_draft.flatten();

    if parsed.folder.is_some() && (parsed.draft.is_some() || parsed.session.is_some() || link_flag)
    {
        return Err(DispatchError::usage(
            "ghostless: error: cannot combine workspace and session targets",
        ));
    }
    if parsed.draft.is_some() && parsed.session.is_some() {
        return Err(DispatchError::usage(
            "ghostless: error: pass exactly one of --draft FILE or --session ID",
        ));
    }
    if link_path.is_some() && parsed.draft.is_some() {
        return Err(DispatchError::usage(
            "ghostless: error: pass the draft once, either as --draft or after --link-draft",
        ));
    }
    if link_flag && parsed.draft.is_none() && link_path.is_none() {
        return Err(DispatchError::usage(
            "ghostless: error: --link-draft requires a draft file",
        ));
    }
    if link_flag && parsed.draft.is_none() && parsed.session.is_none() {
        return Err(DispatchError::usage(
            "ghostless: error: --link-draft requires --draft FILE or --session ID",
        ));
    }

    let target = if let Some(folder) = parsed.folder {
        LaunchTarget::Folder { folder }
    } else if let Some(draft) = parsed.draft {
        LaunchTarget::Draft {
            draft,
            link_draft: link_flag,
        }
    } else if let Some(session_id) = parsed.session {
        LaunchTarget::Session {
            session_id,
            link_draft: link_path,
            json: false,
        }
    } else {
        LaunchTarget::Default
    };

    Ok(Mode::Gui(LaunchOptions {
        project: parsed.project,
        target,
    }))
}

fn classify_parse_error(user_args: &[OsString], err: &clap::Error) -> Result<Mode, DispatchError> {
    if matches!(
        err.kind(),
        ErrorKind::DisplayHelp | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
    ) {
        return Ok(Mode::Cli);
    }

    if let Some((flag, subcmd)) = find_misused_launch_flag(user_args) {
        let message = match subcmd {
            Some(cmd) => format!(
                "ghostless: error: cannot combine editor launch flag {flag} with subcommand '{cmd}'"
            ),
            None => format!("ghostless: error: {}", summarize_clap_error(err)),
        };
        return Err(DispatchError::usage(message));
    }

    // Bare malformed top-level `--project` (e.g. `ghostless --project` with no
    // value and no subcommand) is a GUI-flag usage error rather than an
    // unrecognized CLI flag.
    if user_args
        .first()
        .is_some_and(|arg| flag_matches(arg, "--project"))
        && find_subcommand_token(user_args).is_none()
    {
        return Err(DispatchError::usage(format!(
            "ghostless: error: {}",
            summarize_clap_error(err)
        )));
    }

    Ok(Mode::Cli)
}

fn first_present_launch_flag(parsed: &DualModeCli) -> Option<&'static str> {
    if parsed.folder.is_some() {
        Some("--folder")
    } else if parsed.draft.is_some() {
        Some("--draft")
    } else if parsed.session.is_some() {
        Some("--session")
    } else if parsed.link_draft.is_some() {
        Some("--link-draft")
    } else {
        None
    }
}

fn merge_project(
    top: Option<PathBuf>,
    sub: Option<PathBuf>,
) -> Result<Option<PathBuf>, DispatchError> {
    match (top, sub) {
        (Some(_), Some(_)) => Err(DispatchError::usage(
            "ghostless: error: --project may only be passed once",
        )),
        (Some(p), None) | (None, Some(p)) => Ok(Some(p)),
        (None, None) => Ok(None),
    }
}

fn flag_matches(arg: &OsString, flag: &str) -> bool {
    let s = arg.to_string_lossy();
    s == flag || s.starts_with(&format!("{flag}="))
}

fn match_launch_flag(arg: &OsString) -> Option<&'static str> {
    EDITOR_LAUNCH_FLAGS
        .iter()
        .copied()
        .find(|flag| flag_matches(arg, flag))
}

fn is_known_subcommand(token: &str) -> bool {
    harness::is_maintenance_command(token) || Command::is_known_name(token)
}

fn find_launch_flag_after_subcommand(
    after_subcommand: &[OsString],
    subcommand: &str,
) -> Option<&'static str> {
    let owns_session = SUBCOMMANDS_WITH_SESSION_FLAG.contains(&subcommand);
    for arg in after_subcommand {
        if arg == "--" {
            break;
        }
        if let Some(flag) = match_launch_flag(arg) {
            if flag == "--session" && owns_session {
                continue;
            }
            return Some(flag);
        }
    }
    None
}

fn find_subcommand_token(user_args: &[OsString]) -> Option<String> {
    let mut i = 0;
    while i < user_args.len() {
        let arg = &user_args[i];
        if arg == "--" {
            break;
        }
        let s = arg.to_string_lossy();
        if s == "--folder" || s == "--draft" || s == "--session" || s == "--project" {
            i += 2;
            continue;
        }
        if s == "--link-draft" {
            if let Some(next) = user_args.get(i + 1) {
                let next_s = next.to_string_lossy();
                if !next_s.starts_with('-') && !is_known_subcommand(&next_s) {
                    i += 2;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        if s.starts_with('-') {
            i += 1;
            continue;
        }
        if is_known_subcommand(&s) {
            return Some(s.into_owned());
        }
        return None;
    }
    None
}

fn find_misused_launch_flag(user_args: &[OsString]) -> Option<(&'static str, Option<String>)> {
    let subcmd = find_subcommand_token(user_args);
    let mut seen_subcmd = false;
    let mut i = 0;
    while i < user_args.len() {
        let arg = &user_args[i];
        if arg == "--" {
            break;
        }
        let s = arg.to_string_lossy();
        if !seen_subcmd
            && let Some(ref name) = subcmd
            && s == name.as_str()
        {
            seen_subcmd = true;
            i += 1;
            continue;
        }
        if let Some(flag) = match_launch_flag(arg) {
            let subcmd_owns_session = seen_subcmd
                && flag == "--session"
                && subcmd
                    .as_deref()
                    .is_some_and(|name| SUBCOMMANDS_WITH_SESSION_FLAG.contains(&name));
            if !subcmd_owns_session {
                return Some((flag, subcmd));
            }
        }
        if !seen_subcmd
            && matches!(
                s.as_ref(),
                "--folder" | "--draft" | "--session" | "--project"
            )
        {
            i += 2;
            continue;
        }
        i += 1;
    }
    None
}

fn summarize_clap_error(err: &clap::Error) -> String {
    let rendered = err.to_string();
    let first_line = rendered.lines().next().unwrap_or("invalid arguments");
    first_line
        .strip_prefix("error: ")
        .unwrap_or(first_line)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn gui(project: Option<&str>, target: LaunchTarget) -> Result<Mode, DispatchError> {
        Ok(Mode::Gui(LaunchOptions {
            project: project.map(PathBuf::from),
            target,
        }))
    }

    #[test]
    fn dual_mode_dispatch_table() {
        let ok_cases: &[(&str, &[&str], Result<Mode, DispatchError>)] = &[
            // No args -> GUI
            (
                "no args (binary only)",
                &["ghostless"],
                gui(None, LaunchTarget::Default),
            ),
            ("empty iterator", &[], gui(None, LaunchTarget::Default)),
            (
                "project only opens GUI",
                &["ghostless", "--project", "/voice"],
                gui(Some("/voice"), LaunchTarget::Default),
            ),
            // Launch flags -> GUI with targets
            (
                "folder flag",
                &["ghostless", "--folder", "~/writing"],
                gui(
                    None,
                    LaunchTarget::Folder {
                        folder: p("~/writing"),
                    },
                ),
            ),
            (
                "folder equals syntax with project",
                &["ghostless", "--folder=/writing", "--project=/voice"],
                gui(
                    Some("/voice"),
                    LaunchTarget::Folder {
                        folder: p("/writing"),
                    },
                ),
            ),
            (
                "draft flag alone",
                &["ghostless", "--draft", "draft.md"],
                gui(
                    None,
                    LaunchTarget::Draft {
                        draft: p("draft.md"),
                        link_draft: false,
                    },
                ),
            ),
            (
                "draft flag with --link-draft",
                &["ghostless", "--draft", "draft.md", "--link-draft"],
                gui(
                    None,
                    LaunchTarget::Draft {
                        draft: p("draft.md"),
                        link_draft: true,
                    },
                ),
            ),
            (
                "link-draft before --draft",
                &["ghostless", "--link-draft", "--draft", "draft.md"],
                gui(
                    None,
                    LaunchTarget::Draft {
                        draft: p("draft.md"),
                        link_draft: true,
                    },
                ),
            ),
            (
                "session flag alone",
                &["ghostless", "--session", "2026-01-02-notes"],
                gui(
                    None,
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: None,
                        json: false,
                    },
                ),
            ),
            (
                "session flag with --link-draft FILE",
                &[
                    "ghostless",
                    "--project",
                    "/voice",
                    "--session",
                    "2026-01-02-notes",
                    "--link-draft",
                    "draft.md",
                ],
                gui(
                    Some("/voice"),
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: Some(p("draft.md")),
                        json: false,
                    },
                ),
            ),
            (
                "link-draft FILE before --session",
                &[
                    "ghostless",
                    "--link-draft",
                    "draft.md",
                    "--session",
                    "2026-01-02-notes",
                ],
                gui(
                    None,
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: Some(p("draft.md")),
                        json: false,
                    },
                ),
            ),
            (
                "session with --link-draft=FILE",
                &[
                    "ghostless",
                    "--session=2026-01-02-notes",
                    "--link-draft=draft.md",
                ],
                gui(
                    None,
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: Some(p("draft.md")),
                        json: false,
                    },
                ),
            ),
            // GUI-entry subcommands: `edit` and `sessions --open`
            (
                "edit draft",
                &["ghostless", "edit", "draft.md"],
                gui(
                    None,
                    LaunchTarget::Edit {
                        draft: p("draft.md"),
                        section: None,
                        origin: "ai-first".into(),
                        sources: vec![],
                        json: false,
                    },
                ),
            ),
            (
                "edit draft with all options",
                &[
                    "ghostless",
                    "edit",
                    "draft.md",
                    "--section",
                    "notes",
                    "--origin",
                    "writer-first",
                    "--source",
                    "a.md",
                    "--source",
                    "b.md",
                    "--json",
                    "--project",
                    "/voice",
                ],
                gui(
                    Some("/voice"),
                    LaunchTarget::Edit {
                        draft: p("draft.md"),
                        section: Some("notes".into()),
                        origin: "writer-first".into(),
                        sources: vec!["a.md".into(), "b.md".into()],
                        json: true,
                    },
                ),
            ),
            (
                "edit with top-level --project",
                &["ghostless", "--project", "/voice", "edit", "draft.md"],
                gui(
                    Some("/voice"),
                    LaunchTarget::Edit {
                        draft: p("draft.md"),
                        section: None,
                        origin: "ai-first".into(),
                        sources: vec![],
                        json: false,
                    },
                ),
            ),
            (
                "sessions --open ID",
                &["ghostless", "sessions", "--open", "2026-01-02-notes"],
                gui(
                    None,
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: None,
                        json: false,
                    },
                ),
            ),
            (
                "sessions --open ID with --project and --json",
                &[
                    "ghostless",
                    "sessions",
                    "--open",
                    "2026-01-02-notes",
                    "--project",
                    "/voice",
                    "--json",
                ],
                gui(
                    Some("/voice"),
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: None,
                        json: true,
                    },
                ),
            ),
            (
                "top-level --project with sessions --open ID",
                &[
                    "ghostless",
                    "--project",
                    "/voice",
                    "sessions",
                    "--open",
                    "2026-01-02-notes",
                ],
                gui(
                    Some("/voice"),
                    LaunchTarget::Session {
                        session_id: "2026-01-02-notes".into(),
                        link_draft: None,
                        json: false,
                    },
                ),
            ),
            // Help, version, --json alone -> CLI
            ("--help", &["ghostless", "--help"], Ok(Mode::Cli)),
            ("-h", &["ghostless", "-h"], Ok(Mode::Cli)),
            ("--version", &["ghostless", "--version"], Ok(Mode::Cli)),
            ("-V", &["ghostless", "-V"], Ok(Mode::Cli)),
            ("--json alone", &["ghostless", "--json"], Ok(Mode::Cli)),
            (
                "edit --help",
                &["ghostless", "edit", "--help"],
                Ok(Mode::Cli),
            ),
            (
                "sessions --help",
                &["ghostless", "sessions", "--help"],
                Ok(Mode::Cli),
            ),
            (
                "edit missing required draft -> CLI usage error",
                &["ghostless", "edit"],
                Ok(Mode::Cli),
            ),
            (
                "sessions --open missing value -> CLI usage error",
                &["ghostless", "sessions", "--open"],
                Ok(Mode::Cli),
            ),
            (
                "sessions --open empty string lists sessions in CLI",
                &["ghostless", "sessions", "--open", ""],
                Ok(Mode::Cli),
            ),
            (
                "--folder with --help prints CLI help",
                &["ghostless", "--folder", "/w", "--help"],
                Ok(Mode::Cli),
            ),
            // Bridge -> CLI
            ("bridge", &["ghostless", "bridge"], Ok(Mode::Cli)),
            (
                "bridge --help",
                &["ghostless", "bridge", "--help"],
                Ok(Mode::Cli),
            ),
            // All CLI voice subcommands -> CLI
            ("init", &["ghostless", "init", "./voice"], Ok(Mode::Cli)),
            ("migrate", &["ghostless", "migrate"], Ok(Mode::Cli)),
            ("build", &["ghostless", "build"], Ok(Mode::Cli)),
            (
                "build --json",
                &["ghostless", "build", "--json"],
                Ok(Mode::Cli),
            ),
            ("judge", &["ghostless", "judge", "draft.md"], Ok(Mode::Cli)),
            (
                "judge with positional named --folder after --",
                &["ghostless", "judge", "--", "--folder"],
                Ok(Mode::Cli),
            ),
            (
                "learn",
                &["ghostless", "learn", "--before", "a.md", "--after", "b.md"],
                Ok(Mode::Cli),
            ),
            (
                "promote",
                &["ghostless", "promote", "2026-01-02-notes"],
                Ok(Mode::Cli),
            ),
            ("start", &["ghostless", "start", "draft.md"], Ok(Mode::Cli)),
            (
                "finish owns --session",
                &["ghostless", "finish", "--session", "2026-01-02-notes"],
                Ok(Mode::Cli),
            ),
            (
                "finish owns --session=ID",
                &["ghostless", "finish", "--session=2026-01-02-notes"],
                Ok(Mode::Cli),
            ),
            (
                "finish --session missing value stays CLI error",
                &["ghostless", "finish", "--session"],
                Ok(Mode::Cli),
            ),
            ("sessions list", &["ghostless", "sessions"], Ok(Mode::Cli)),
            (
                "sessions list --json",
                &["ghostless", "sessions", "--json"],
                Ok(Mode::Cli),
            ),
            (
                "snapshot owns --session",
                &["ghostless", "snapshot", "--session", "2026-01-02-notes"],
                Ok(Mode::Cli),
            ),
            (
                "save",
                &["ghostless", "save", "--style", "Keep it crisp."],
                Ok(Mode::Cli),
            ),
            ("export", &["ghostless", "export"], Ok(Mode::Cli)),
            ("rules", &["ghostless", "rules"], Ok(Mode::Cli)),
            ("checks", &["ghostless", "checks"], Ok(Mode::Cli)),
            ("eval", &["ghostless", "eval"], Ok(Mode::Cli)),
            ("locate", &["ghostless", "locate"], Ok(Mode::Cli)),
            ("use", &["ghostless", "use", "./voice"], Ok(Mode::Cli)),
            ("which", &["ghostless", "which"], Ok(Mode::Cli)),
            // All maintenance commands -> CLI
            (
                "install-skills",
                &["ghostless", "install-skills"],
                Ok(Mode::Cli),
            ),
            ("setup", &["ghostless", "setup"], Ok(Mode::Cli)),
            ("update", &["ghostless", "update"], Ok(Mode::Cli)),
            ("doctor", &["ghostless", "doctor"], Ok(Mode::Cli)),
            (
                "doctor --help",
                &["ghostless", "doctor", "--help"],
                Ok(Mode::Cli),
            ),
            ("agents", &["ghostless", "agents"], Ok(Mode::Cli)),
            ("routing", &["ghostless", "routing"], Ok(Mode::Cli)),
            ("reset", &["ghostless", "reset", "--yes"], Ok(Mode::Cli)),
            (
                "uninstall",
                &["ghostless", "uninstall", "--yes"],
                Ok(Mode::Cli),
            ),
            // Unknown flags/subcommands without launch flags -> CLI (exits 2 via argparse)
            ("unknown flag", &["ghostless", "--bogus"], Ok(Mode::Cli)),
            (
                "unknown subcommand",
                &["ghostless", "no-such-cmd"],
                Ok(Mode::Cli),
            ),
        ];

        for &(label, argv, ref expected) in ok_cases {
            let actual = dispatch(argv);
            assert_eq!(
                &actual, expected,
                "case '{label}' (argv={argv:?}): expected {expected:?}, got {actual:?}"
            );
        }
    }

    #[test]
    fn dual_mode_dispatch_usage_errors_table() {
        let error_cases: &[(&str, &[&str])] = &[
            // Launch flag + CLI subcommand (before or after)
            (
                "judge + --folder after",
                &["ghostless", "judge", "draft.md", "--folder", "/w"],
            ),
            (
                "judge + --folder=DIR after",
                &["ghostless", "judge", "draft.md", "--folder=/w"],
            ),
            (
                "judge + --folder before",
                &["ghostless", "--folder", "/w", "judge", "draft.md"],
            ),
            (
                "judge missing draft + --folder",
                &["ghostless", "judge", "--folder", "/w"],
            ),
            (
                "build + --draft after",
                &["ghostless", "build", "--draft", "a.md"],
            ),
            (
                "build + --draft before",
                &["ghostless", "--draft", "a.md", "build"],
            ),
            (
                "build + --session after",
                &["ghostless", "build", "--session", "2026-01-02-notes"],
            ),
            (
                "build + --session before",
                &["ghostless", "--session", "2026-01-02-notes", "build"],
            ),
            (
                "build + --link-draft after",
                &["ghostless", "build", "--link-draft"],
            ),
            (
                "build + --link-draft before",
                &["ghostless", "--link-draft", "build"],
            ),
            (
                "bridge + --folder after",
                &["ghostless", "bridge", "--folder", "/w"],
            ),
            (
                "bridge + --folder before",
                &["ghostless", "--folder", "/w", "bridge"],
            ),
            (
                "finish + --session after + --folder after",
                &[
                    "ghostless",
                    "finish",
                    "--session",
                    "2026-01-02-notes",
                    "--folder",
                    "/w",
                ],
            ),
            (
                "--session before finish is a launch flag",
                &["ghostless", "--session", "2026-01-02-notes", "finish"],
            ),
            (
                "--session before snapshot is a launch flag",
                &["ghostless", "--session", "2026-01-02-notes", "snapshot"],
            ),
            // Launch flag + maintenance commands
            (
                "doctor + --folder after",
                &["ghostless", "doctor", "--folder", "/w"],
            ),
            (
                "doctor + --folder before",
                &["ghostless", "--folder", "/w", "doctor"],
            ),
            (
                "doctor + --folder=DIR before",
                &["ghostless", "--folder=/w", "doctor"],
            ),
            (
                "update + --draft after",
                &["ghostless", "update", "--draft", "a.md"],
            ),
            (
                "install-skills + --session before",
                &["ghostless", "--session", "id", "install-skills"],
            ),
            (
                "reset + --link-draft after",
                &["ghostless", "reset", "--link-draft"],
            ),
            // Launch flag + GUI-entry commands (`edit` and `sessions --open`)
            (
                "edit + --folder after",
                &["ghostless", "edit", "draft.md", "--folder", "/w"],
            ),
            (
                "edit + --folder before",
                &["ghostless", "--folder", "/w", "edit", "draft.md"],
            ),
            (
                "edit + --draft before",
                &["ghostless", "--draft", "a.md", "edit", "draft.md"],
            ),
            (
                "edit + --link-draft after",
                &["ghostless", "edit", "draft.md", "--link-draft"],
            ),
            (
                "sessions --open + --folder after",
                &[
                    "ghostless",
                    "sessions",
                    "--open",
                    "2026-01-02-notes",
                    "--folder",
                    "/w",
                ],
            ),
            (
                "sessions --open + --folder before",
                &[
                    "ghostless",
                    "--folder",
                    "/w",
                    "sessions",
                    "--open",
                    "2026-01-02-notes",
                ],
            ),
            (
                "sessions --open + --link-draft after",
                &[
                    "ghostless",
                    "sessions",
                    "--open",
                    "2026-01-02-notes",
                    "--link-draft",
                    "draft.md",
                ],
            ),
            // Launch flag + --version / --json / unknown / duplicate
            (
                "--folder + --version",
                &["ghostless", "--folder", "/w", "--version"],
            ),
            (
                "--folder + --json",
                &["ghostless", "--folder", "/w", "--json"],
            ),
            (
                "--folder + unknown flag",
                &["ghostless", "--folder", "/w", "--bogus"],
            ),
            (
                "duplicate --folder",
                &["ghostless", "--folder", "/a", "--folder", "/b"],
            ),
            // Editor target exclusivity & missing values
            (
                "--draft + --session",
                &["ghostless", "--draft", "a.md", "--session", "id"],
            ),
            (
                "--folder + --draft",
                &["ghostless", "--folder", "/w", "--draft", "a.md"],
            ),
            (
                "--folder + --session",
                &["ghostless", "--folder", "/w", "--session", "id"],
            ),
            (
                "--folder + --link-draft",
                &["ghostless", "--folder", "/w", "--link-draft"],
            ),
            (
                "--draft + --link-draft FILE (duplicate draft)",
                &["ghostless", "--draft", "a.md", "--link-draft", "b.md"],
            ),
            (
                "--draft=FILE + --link-draft=FILE (duplicate draft)",
                &["ghostless", "--draft=a.md", "--link-draft=b.md"],
            ),
            (
                "--link-draft alone (no file)",
                &["ghostless", "--link-draft"],
            ),
            (
                "--link-draft FILE alone (no session)",
                &["ghostless", "--link-draft", "a.md"],
            ),
            (
                "--session + --link-draft without file",
                &["ghostless", "--session", "2026-01-02-notes", "--link-draft"],
            ),
            ("--folder missing value", &["ghostless", "--folder"]),
            ("--draft missing value", &["ghostless", "--draft"]),
            ("--session missing value", &["ghostless", "--session"]),
            ("--project missing value", &["ghostless", "--project"]),
            (
                "duplicate --project across top-level and edit",
                &[
                    "ghostless",
                    "--project",
                    "/a",
                    "edit",
                    "d.md",
                    "--project",
                    "/b",
                ],
            ),
            (
                "duplicate --project across top-level and sessions --open",
                &[
                    "ghostless",
                    "--project",
                    "/a",
                    "sessions",
                    "--open",
                    "2026-01-02-notes",
                    "--project",
                    "/b",
                ],
            ),
        ];

        for &(label, argv) in error_cases {
            let err = dispatch(argv).expect_err(&format!(
                "case '{label}' (argv={argv:?}) should return DispatchError"
            ));
            assert_eq!(
                err.exit_code, USAGE_EXIT_CODE,
                "case '{label}' must exit with code 2"
            );
            assert!(
                !err.message.is_empty(),
                "case '{label}' must have a non-empty error message"
            );
        }
    }

    #[test]
    fn linux_dmabuf_guard_respects_user_overrides() {
        assert!(should_set_linux_dmabuf_guard(None));
        assert!(!should_set_linux_dmabuf_guard(Some(OsStr::new("0"))));
        assert!(!should_set_linux_dmabuf_guard(Some(OsStr::new("1"))));
        assert!(!should_set_linux_dmabuf_guard(Some(OsStr::new(""))));
    }
}
