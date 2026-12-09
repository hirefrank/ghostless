//! `ghostless` command-line interface backed by `ghostless-core`.

pub mod argparse;
pub mod bridge;
pub mod dispatch;
pub mod format;
pub mod harness;
pub mod launch;

pub use dispatch::{DispatchError, LaunchOptions, LaunchTarget, Mode, dispatch};

#[cfg(test)]
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use clap::{ArgGroup, CommandFactory, Parser, Subcommand};
use serde_json::{Map, Value};

use ghostless_core::CoreError;
use ghostless_core::build::{build_voice, stale_inputs};
use ghostless_core::checks::{checks_summary, confirm_check, reject_check, write_pair_checks};
use ghostless_core::eval::{evaluate, format_eval};
use ghostless_core::export::write_export;
use ghostless_core::io::{JsonStyle, to_python_json};
use ghostless_core::judge::{JudgeOptions, format_report, judge_text};
use ghostless_core::learn::{LearnEditArgs, learn_edit, promote_final};
use ghostless_core::paths::{
    data_home, find_project, find_project_with_source, resolve_path, set_default_project,
    suite_root, version,
};
use ghostless_core::project::{
    TRACKED_PATHS, discover, ensure_local_git, init_project, load_manifest, migrate_project,
    placement_for, read_provenance, save_note, sorted_gold_metas,
};
use ghostless_core::rules::{confirm_rule, reject_rule, retire_rule, rules_summary};
use ghostless_core::schema::{Kind, PyNumber, Tier};
use ghostless_core::sessions::{finish_session, list_sessions, snapshot_session, start_session};
use ghostless_core::updatecheck::run_once as check_for_update;

const EPILOG: &str = "\
Maintenance commands:
  install-skills    Link skills into detected harnesses
  update            Install the latest release and relink skills
  doctor            Check Python, the launcher, the editor, and skill links
  agents            List harnesses and skill directories
  routing           Print a project-instruction snippet
  reset             Remove installed skill links
  uninstall         reset --data

Disable the daily release check with GHOSTLESS_NO_UPDATE=1, GHOSTLESS_UPDATE_CHECK=0,
~/.ghostless/config.json {\"updateCheck\": false}, or \"updateCheck\": false in the manifest.
The check only GETs the public GitHub release. It does not send your writing.
";

#[derive(Debug, Parser)]
#[command(
    name = "ghostless",
    about = "Measure a local writing corpus and judge drafts against that voice.",
    after_help = EPILOG,
    disable_version_flag = true,
    disable_help_subcommand = true
)]
struct Cli {
    /// Print the version and exit
    #[arg(short = 'V', long = "version")]
    version: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Create a voice project directory and manifest
    Init {
        /// Project directory (default: ./voice)
        directory: Option<PathBuf>,
        /// Use the current directory
        #[arg(long)]
        here: bool,
        /// Rewrite manifest defaults
        #[arg(long)]
        force: bool,
        /// Do not create local Git history (ignore rules are still written)
        #[arg(long = "no-git")]
        no_git: bool,
    },
    /// Upgrade a v0.1 voice directory to the voice-data repository layout
    Migrate {
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
        /// Do not create local Git history (ignore rules are still written)
        #[arg(long = "no-git")]
        no_git: bool,
    },
    /// Compute weighted stats and write voice-guide.md
    Build {
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
        /// Print voice-stats.json
        #[arg(long)]
        json: bool,
    },
    /// Score a draft against the voice guide
    Judge {
        /// Draft markdown file
        draft: PathBuf,
        /// Use targets for this section
        #[arg(long)]
        section: Option<String>,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Store a before/after edit and its provenance
    Learn {
        /// Earlier draft (often the AI draft)
        #[arg(long)]
        before: PathBuf,
        /// Writer's final
        #[arg(long)]
        after: PathBuf,
        /// Section tag stored on the learned piece
        #[arg(long)]
        section: Option<String>,
        #[arg(
            long,
            default_value = "ai-first",
            value_parser = ["ai-first", "writer-first"],
            help = "ai-first: AI draft then the writer's edit (default). writer-first: the writer drafted first."
        )]
        origin: String,
        /// Model that wrote the first draft, when known
        #[arg(long)]
        model: Option<String>,
        /// Tool or harness that produced the first draft, when known
        #[arg(long)]
        tool: Option<String>,
        #[arg(
            long,
            help = "Count this final as gold now instead of edited. Prints what that changes."
        )]
        promote: bool,
        /// YYYY-MM-DD (default: today, UTC)
        #[arg(long)]
        date: Option<String>,
        #[arg(
            long = "check",
            value_name = "CHECK",
            help = "Yes/no judgment from this edit that judge cannot see. Quote the span the edit added or cut. Inactive until you confirm it."
        )]
        checks: Vec<String>,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Deliberately count a learned final as gold (or return it to edited)
    Promote {
        /// Pair id under gold/, e.g. 2026-01-02-notes
        slug: String,
        /// Move it back to the edited tier without deleting the edit receipt
        #[arg(long)]
        demote: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Capture an immutable draft and a working copy for a later finish
    Start {
        /// Draft markdown file
        draft: PathBuf,
        /// Section tag for the learned final
        #[arg(long)]
        section: Option<String>,
        #[arg(long, default_value = "ai-first", value_parser = ["ai-first", "writer-first"])]
        origin: String,
        /// Source reference; repeat as needed
        #[arg(long = "source", value_name = "SOURCE")]
        sources: Vec<String>,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Start an edit session and open it in the desktop editor
    Edit {
        /// Draft markdown file
        draft: PathBuf,
        /// Section tag for the learned final
        #[arg(long)]
        section: Option<String>,
        #[arg(long, default_value = "ai-first", value_parser = ["ai-first", "writer-first"])]
        origin: String,
        /// Source reference; repeat as needed
        #[arg(long = "source", value_name = "SOURCE")]
        sources: Vec<String>,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Finalize an edit session and learn its changes once
    Finish {
        /// Final markdown file (default: session after.md)
        #[arg(id = "final", value_name = "final")]
        final_path: Option<PathBuf>,
        /// Session ID; optional if exactly one is unfinished
        #[arg(long)]
        session: Option<String>,
        /// Short note about the edit
        #[arg(long)]
        note: Option<String>,
        #[arg(
            long = "check",
            value_name = "CHECK",
            help = "Yes/no judgment from this edit that judge cannot see. Quote the span the edit added or cut. Inactive until you confirm it."
        )]
        checks: Vec<String>,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// List edit sessions
    Sessions {
        /// Open this session in the desktop editor
        #[arg(long, value_name = "ID")]
        open: Option<String>,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Save working text and notes from JSON on stdin
    Snapshot {
        /// Session ID
        #[arg(long)]
        session: String,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Append a confirmed editorial rule to STYLE.md or AUDIENCE.md
    #[command(group(ArgGroup::new("note_kind").required(true).args(["style", "audience"])))]
    Save {
        /// Substantive rule (argument, evidence, structure, readiness): append to STYLE.md
        #[arg(long, conflicts_with = "audience")]
        style: Option<String>,
        /// Reader note (situation, knowledge, wants, resistance): append to AUDIENCE.md
        #[arg(long, conflicts_with = "style")]
        audience: Option<String>,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Write one paste-ready voice guide
    Export {
        #[arg(
            long,
            help = "Also include a few short gold excerpts. Off by default; the export already contains targets, the ban list, signature phrases, per-section targets, and edit vocabulary."
        )]
        excerpts: bool,
        /// Output path (default: voice-guide.paste.md)
        #[arg(long)]
        out: Option<PathBuf>,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Review, confirm, reject, or retire voice rules mined from your edits
    Rules {
        /// list candidates (default), or decide one
        #[arg(default_value = "list", value_parser = ["list", "confirm", "reject", "retire"])]
        action: String,
        /// Rule id, e.g. cut:delve, add:honestly, or struct:cut-em-dash
        rule_id: Option<String>,
        /// Limit a confirmed rule to this section
        #[arg(long)]
        section: Option<String>,
        /// Return a confirmed rule to every section
        #[arg(long = "global")]
        make_global: bool,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Review, confirm, or reject yes/no checks saved from an edit
    Checks {
        /// list checks (default), confirm or reject one, or add one to a learned pair
        #[arg(default_value = "list", value_parser = ["list", "confirm", "reject", "add"])]
        action: String,
        /// Check id or sentence, or for add, the gold pair slug
        target: Option<String>,
        /// Check sentence from the edit (add only)
        #[arg(long)]
        text: Option<String>,
        /// Limit a confirmed check to this section
        #[arg(long)]
        section: Option<String>,
        /// Return a confirmed check to every section
        #[arg(long = "global")]
        make_global: bool,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Hold out part of the corpus and test whether judge scores track your edits
    Eval {
        /// Edit pairs or gold pieces to hold out (default: about a third)
        #[arg(long, allow_hyphen_values = true)]
        holdout: Option<i64>,
        /// Use leave-one-out cross-validation across all edit pairs (automatic for 3–30 pairs when --holdout is omitted)
        #[arg(long)]
        cv: bool,
        /// Split seed (default: 0)
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        seed: i64,
        #[arg(long)]
        json: bool,
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Run a local NDJSON stdio worker for desktop editor integration
    Bridge,
    /// Print the voice project directory
    Locate,
    /// Remember a voice project as the default (writes defaultProject to ~/.ghostless/config.json)
    Use {
        /// Voice project directory
        directory: PathBuf,
    },
    /// Print suite, data, and project paths
    Which {
        /// Voice project directory (default: search from cwd)
        #[arg(long)]
        project: Option<PathBuf>,
    },
}

impl Command {
    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Init { .. } => "init",
            Self::Migrate { .. } => "migrate",
            Self::Build { .. } => "build",
            Self::Judge { .. } => "judge",
            Self::Learn { .. } => "learn",
            Self::Promote { .. } => "promote",
            Self::Start { .. } => "start",
            Self::Edit { .. } => "edit",
            Self::Finish { .. } => "finish",
            Self::Sessions { .. } => "sessions",
            Self::Snapshot { .. } => "snapshot",
            Self::Save { .. } => "save",
            Self::Export { .. } => "export",
            Self::Rules { .. } => "rules",
            Self::Checks { .. } => "checks",
            Self::Eval { .. } => "eval",
            Self::Bridge => "bridge",
            Self::Locate => "locate",
            Self::Use { .. } => "use",
            Self::Which { .. } => "which",
        }
    }

    pub(crate) fn is_known_name(name: &str) -> bool {
        Cli::command()
            .get_subcommands()
            .any(|sub| sub.get_name() == name)
    }

    fn project_arg(&self) -> Option<&Path> {
        let project = match self {
            Self::Migrate { project, .. }
            | Self::Build { project, .. }
            | Self::Judge { project, .. }
            | Self::Learn { project, .. }
            | Self::Promote { project, .. }
            | Self::Start { project, .. }
            | Self::Edit { project, .. }
            | Self::Finish { project, .. }
            | Self::Sessions { project, .. }
            | Self::Snapshot { project, .. }
            | Self::Save { project, .. }
            | Self::Export { project, .. }
            | Self::Rules { project, .. }
            | Self::Checks { project, .. }
            | Self::Eval { project, .. }
            | Self::Which { project } => project.as_deref(),
            Self::Init { .. } | Self::Bridge | Self::Locate | Self::Use { .. } => None,
        };
        project.filter(|p| !p.as_os_str().is_empty())
    }
}

fn maybe_check_for_update(project: Option<&Path>) {
    maybe_check_for_update_with(project, check_for_update, &mut io::stderr());
}

fn maybe_check_for_update_with<F, W>(project: Option<&Path>, checker: F, stderr: &mut W)
where
    F: FnOnce(Option<&Path>) -> String,
    W: Write,
{
    if env::var("GHOSTLESS_LAUNCHER").as_deref() != Ok("npm") {
        return;
    }
    let decision = checker(project);
    if let Some(remote_version) = decision.strip_prefix("update ") {
        let _ = writeln!(
            stderr,
            "ghostless: {remote_version} is available. Run 'ghostless update' to install it."
        );
    }
}

/// Entry point matching Python's `ghostless.cli.main` exit-code contract:
/// - `0`: success
/// - `1`: failed `judge`/`eval` threshold
/// - `2`: usage error, `ProjectError`, or `OSError`
pub fn run<I, T>(args: I) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let raw_args: Vec<OsString> = args.into_iter().map(Into::into).collect();
    if let Some(first) = raw_args.get(1) {
        let cmd_name = first.to_string_lossy();
        if harness::is_maintenance_command(&cmd_name) {
            if cmd_name != "update" {
                maybe_check_for_update(None);
            }
            return match harness::dispatch(&raw_args[1..]) {
                Ok(code) => code,
                Err(err) => {
                    eprintln!("ghostless: {err}");
                    2
                }
            };
        }
    }
    let parsed = match Cli::try_parse_from(&raw_args) {
        Ok(cli) => cli,
        Err(err) => {
            let root = Cli::command();
            return argparse::handle_clap_error(&root, &err, &raw_args);
        }
    };

    if parsed.version {
        println!("ghostless {}", version());
        return 0;
    }

    let Some(command) = parsed.command else {
        let root = Cli::command();
        let help = argparse::render_help(&root, "ghostless");
        let _ = io::stdout().write_all(help.as_bytes());
        return 0;
    };

    if !matches!(command, Command::Bridge) {
        maybe_check_for_update(command.project_arg());
    }

    match dispatch_command(command) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("ghostless: {err}");
            2
        }
    }
}

fn dispatch_command(command: Command) -> Result<i32, CoreError> {
    match command {
        Command::Bridge => Ok(bridge::serve_stdio()),
        Command::Init {
            directory,
            here,
            force,
            no_git,
        } => cmd_init(directory, here, force, no_git),
        Command::Migrate { project, no_git } => cmd_migrate(project.as_deref(), no_git),
        Command::Build { project, json } => cmd_build(project.as_deref(), json),
        Command::Judge {
            draft,
            section,
            project,
            json,
        } => cmd_judge(&draft, section.as_deref(), project.as_deref(), json),
        Command::Learn {
            before,
            after,
            section,
            origin,
            model,
            tool,
            promote,
            date,
            checks,
            project,
        } => cmd_learn(
            project.as_deref(),
            &LearnEditArgs {
                before: &before,
                after: &after,
                section: section.as_deref(),
                origin: &origin,
                date: date.as_deref(),
                model: model.as_deref(),
                tool: tool.as_deref(),
                promote,
                checks: &checks,
            },
        ),
        Command::Promote {
            slug,
            demote,
            project,
        } => cmd_promote(project.as_deref(), &slug, demote),
        Command::Start {
            draft,
            section,
            origin,
            sources,
            json,
            project,
        } => cmd_start(
            project.as_deref(),
            &draft,
            section.as_deref(),
            &origin,
            &sources,
            json,
        ),
        Command::Edit {
            draft,
            section,
            origin,
            sources,
            json,
            project,
        } => cmd_edit(
            project.as_deref(),
            &draft,
            section.as_deref(),
            &origin,
            &sources,
            json,
        ),
        Command::Finish {
            final_path,
            session,
            note,
            checks,
            json,
            project,
        } => cmd_finish(
            project.as_deref(),
            final_path.as_deref(),
            session.as_deref(),
            note.as_deref(),
            &checks,
            json,
        ),
        Command::Sessions {
            open,
            json,
            project,
        } => cmd_sessions(project.as_deref(), open.as_deref(), json),
        Command::Snapshot { session, project } => cmd_snapshot(project.as_deref(), &session),
        Command::Save {
            style,
            audience,
            project,
        } => cmd_save(project.as_deref(), style.as_deref(), audience.as_deref()),
        Command::Export {
            excerpts,
            out,
            project,
        } => cmd_export(project.as_deref(), excerpts, out.as_deref()),
        Command::Rules {
            action,
            rule_id,
            section,
            make_global,
            json,
            project,
        } => cmd_rules(
            project.as_deref(),
            &action,
            rule_id.as_deref(),
            section.as_deref(),
            make_global,
            json,
        ),
        Command::Checks {
            action,
            target,
            text,
            section,
            make_global,
            json,
            project,
        } => cmd_checks(
            project.as_deref(),
            &action,
            target.as_deref(),
            text.as_deref(),
            section.as_deref(),
            make_global,
            json,
        ),
        Command::Eval {
            holdout,
            cv,
            seed,
            json,
            project,
        } => cmd_eval(project.as_deref(), holdout, seed, cv, json),
        Command::Locate => {
            let (project, source) = find_project_with_source(None)?;
            println!("{} (via {source})", project.display());
            Ok(0)
        }
        Command::Use { directory } => {
            let resolved = set_default_project(&directory)?;
            println!("Default project: {}", resolved.display());
            println!("Precedence: --project > GHOSTLESS_PROJECT > cwd manifest > defaultProject.");
            println!("Run `ghostless locate` from anywhere to confirm which project wins.");
            Ok(0)
        }
        Command::Which { project } => {
            let root = suite_root();
            match root {
                Some(path) => println!("suite={}", path.display()),
                None => println!("suite=none"),
            }
            println!("data={}", data_home().display());
            println!("version={}", version());
            match find_project_with_source(project.as_deref()) {
                Ok((found, source)) => {
                    println!("project={}", found.display());
                    println!("project_source={source}");
                }
                Err(CoreError::Project(_)) => {
                    println!("project=none");
                }
                Err(other) => return Err(other),
            }
            Ok(0)
        }
    }
}

fn cmd_init(
    directory: Option<PathBuf>,
    here: bool,
    force: bool,
    no_git: bool,
) -> Result<i32, CoreError> {
    if here && directory.is_some() {
        eprintln!("ghostless: pass either a directory or --here.");
        return Ok(2);
    }
    let dir = if here {
        env::current_dir()?
    } else if let Some(d) = directory {
        d
    } else {
        env::current_dir()?.join("voice")
    };
    let created = init_project(&dir, force, false)?;
    println!("Created {}", resolve_path(&created).display());
    println!("  manifest.json");
    println!("  corpus/gold  corpus/silver  corpus/bronze  corpus/spoken");
    println!("  transcripts/  gold/  sessions/  holdouts/");
    report_git(&created, no_git)?;
    println!("Next:");
    println!("  Put your own writing in corpus/gold (best), corpus/silver, and corpus/bronze.");
    println!("  Put transcripts of your speech in corpus/spoken (your lines only).");
    println!("  Optionally add STYLE.md (what a piece must prove) and AUDIENCE.md (who reads it).");
    println!("  ghostless build");
    Ok(0)
}

fn cmd_migrate(project: Option<&Path>, no_git: bool) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let result = migrate_project(&root)?;
    println!("Voice data: {}", root.display());
    if result.legacy_removed {
        println!(
            "  .gitignore: removed the v0.1 block that kept corpus/, transcripts/, and gold/ out of Git"
        );
    }
    if result.changed {
        println!(
            "  .gitignore: now tracks writing and ignores generated files, drafts, and raw media"
        );
    } else {
        println!("  .gitignore: already on the voice-data layout");
    }
    if !result.created.is_empty() {
        println!("  created {}", result.created.join(", "));
    }
    let (gold_count, edited_count) = learned_placements(&root);
    if gold_count > 0 || edited_count > 0 {
        println!(
            "  gold/: {gold_count} pair(s) stay gold, {edited_count} AI-first pair(s) are measured as edited"
        );
        if edited_count > 0 {
            println!("  Promote one you stand behind: ghostless promote <slug>");
        }
    }
    let state = report_git(&root, no_git)?;
    println!("Nothing was staged, committed, or pushed, and no remote was added.");
    if matches!(state.as_deref(), Some("created" | "existing")) {
        println!("Next, review what Git would track, then add it on purpose:");
        println!("  cd {}", root.display());
        println!("  git status");
        println!("  git add -- {}", TRACKED_PATHS.join(" "));
        println!("  git commit -m \"Start voice-data history\"");
        println!("Optional private remote. Pushing sends your writing to that host:");
        println!("  git remote add origin <private-repo-url>");
        println!("  git push -u origin HEAD");
    } else if let Some(parent) = state.as_deref().and_then(|s| s.strip_prefix("parent:")) {
        println!("Next, review in the parent repository at {parent}:");
        println!("  cd {}", root.display());
        println!("  git status");
        println!("  git add -- {}", TRACKED_PATHS.join(" "));
        println!("Do not add a remote here; that would attach to the parent repository.");
    }
    Ok(0)
}

fn report_git(root: &Path, skip: bool) -> Result<Option<String>, CoreError> {
    if skip {
        println!("Git: skipped (--no-git). No repository was created.");
        return Ok(None);
    }
    let state = ensure_local_git(root)?;
    match state.as_str() {
        "created" => {
            println!(
                "Git: created local history at {} (no remote, nothing pushed).",
                root.display()
            );
        }
        "existing" => {
            println!(
                "Git: using the existing local repository at {} (no remote, nothing pushed).",
                root.display()
            );
        }
        "unavailable" => {
            println!("Git: unavailable; install git to version this voice data.");
        }
        other => {
            if let Some(parent) = other.strip_prefix("parent:") {
                println!(
                    "Git: {} is inside the existing repository at {parent}; no nested repository was created.",
                    root.display()
                );
            } else {
                println!("Git: {other}");
            }
        }
    }
    println!("  Nothing was staged or committed. Commit when you choose.");
    Ok(Some(state))
}

fn cmd_build(project: Option<&Path>, as_json: bool) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let stats = build_voice(&root)?;
    if as_json {
        println!(
            "{}",
            to_python_json(&stats, JsonStyle::Pretty, false, false)?
        );
    } else {
        println!("{}", format::format_build(&root, &stats));
    }
    Ok(0)
}

fn cmd_judge(
    draft_path: &Path,
    section: Option<&str>,
    project: Option<&Path>,
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    if !draft_path.is_file() {
        eprintln!("ghostless: draft not found: {}", draft_path.display());
        return Ok(2);
    }
    let stats = load_stats(&root)?;
    let stale = stale_inputs(&root);
    warn_if_stale(&stale);
    let manifest = load_manifest(&root)?;
    let mut overrides_map = Map::new();
    for (k, v) in &manifest.overrides {
        if let Some(num) = serde_json::Number::from_f64(*v) {
            overrides_map.insert(k.clone(), Value::Number(num));
        }
    }
    let draft_text = fs::read_to_string(draft_path)?;
    let opts = JudgeOptions {
        section,
        fail_under: manifest.fail_under,
        overrides: Some(&overrides_map),
        placeholder: Some(&manifest.placeholder),
    };
    let mut report = judge_text(&draft_text, &stats, &opts)?;
    report.stale = Some(!stale.is_empty());
    report.stale_sources = Some(stale);
    if as_json {
        println!(
            "{}",
            to_python_json(&report, JsonStyle::Pretty, false, false)?
        );
    } else {
        print!("{}", format_report(&report));
    }
    Ok(if report.ok { 0 } else { 1 })
}

fn cmd_learn(project: Option<&Path>, args: &LearnEditArgs<'_>) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let result = learn_edit(&root, args)?;
    let slug = result.get("slug").and_then(Value::as_str).unwrap_or("");
    let Some(meta) = result.get("meta").and_then(Value::as_object) else {
        eprintln!("Stored gold/{slug}");
        return Ok(0);
    };
    println!("gold/{slug}");
    let section = meta
        .get("section")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("unsectioned");
    println!(
        "  origin {}  section {section}",
        display_val(meta.get("origin"))
    );
    let model = result
        .get("model")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let tool = result
        .get("tool")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    if model.is_some() || tool.is_some() {
        let m = model.unwrap_or("unnamed model");
        let via = tool.map(|t| format!(" via {t}")).unwrap_or_default();
        println!("  model/tool {m}{via}");
    }
    println!(
        "  words {} → {} (removed {}, added {})",
        display_val(meta.get("wordsBefore")),
        display_val(meta.get("wordsAfter")),
        display_val(meta.get("wordsRemoved")),
        display_val(meta.get("wordsAdded")),
    );
    println!(
        "  edit rate {} ({} token edits / {} aligned positions), {} moved tokens, {} structural changes",
        display_val(meta.get("editRate")),
        display_val(meta.get("tokenEdits")),
        display_val(meta.get("editRateDenominator")),
        display_val(meta.get("movedTokens")),
        display_val(meta.get("structuralChangeCount")),
    );
    println!(
        "  sentence length {} → {}",
        display_val(meta.get("medianSentenceLengthBefore")),
        display_val(meta.get("medianSentenceLengthAfter")),
    );
    println!(
        "  contractions per 1k {} → {}",
        display_val(meta.get("contractionsPer1kBefore")),
        display_val(meta.get("contractionsPer1kAfter")),
    );
    let tier = result.get("tier").and_then(Value::as_str).unwrap_or("");
    println!("  measured as {tier} ({})", placement_note(tier));
    if let Some(warning) = result.get("warning").and_then(Value::as_str) {
        println!("  warning: {warning}");
    }
    println!(
        "  The before/after pair is kept either way, and its diff feeds the guide's edit section."
    );
    format::print_saved_checks(result.get("checks"));
    if tier == "gold" {
        println!("  after.md is gold. Run ghostless build to fold it into the guide.");
    } else {
        println!(
            "  after.md is edited, not gold: it shapes paragraph length only and never the ban list or rhythm."
        );
        println!("  To count it as gold later: ghostless promote {slug}");
    }
    Ok(0)
}

fn cmd_promote(project: Option<&Path>, slug: &str, demote: bool) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let manifest = load_manifest(&root)?;
    let minimum = manifest.gold_voice_minimum;
    let before = gold_prose_pieces(&root)?;
    let result = promote_final(&root, slug, !demote)?;
    let after = gold_prose_pieces(&root)?;
    let tier = result.get("tier").and_then(Value::as_str).unwrap_or("");
    println!("gold/{}", display_val(result.get("slug")));
    if result
        .get("changed")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        println!("  {} → {tier}", display_val(result.get("previous")));
    } else {
        println!("  unchanged: already {tier}");
    }
    let origin = result
        .get("origin")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("unspecified");
    println!(
        "  origin {origin}, confirmation {}",
        display_val(result.get("confirmation"))
    );
    if let Some(warning) = result.get("warning").and_then(Value::as_str) {
        println!("  warning: {warning}");
    }
    let bronze_state = if after >= minimum {
        "format-only"
    } else {
        "still in voice"
    };
    println!(
        "  gold prose pieces: {before} → {after} (threshold {minimum}; bronze is {bronze_state})"
    );
    if tier == "gold" {
        println!("  This final now counts at gold weight and toward goldVoiceMinimum.");
    } else {
        println!(
            "  This final is back in the edited tier. Its edit receipt and vocabulary evidence stay in place."
        );
    }
    println!("Run ghostless build to fold the change into the guide.");
    Ok(0)
}

fn cmd_start(
    project: Option<&Path>,
    draft: &Path,
    section: Option<&str>,
    origin: &str,
    sources: &[String],
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let result = start_session(&root, draft, section, origin, sources)?;
    if as_json {
        println!(
            "{}",
            to_python_json(&Value::Object(result), JsonStyle::Pretty, false, false)?
        );
    } else {
        format::print_started(&root, &result);
    }
    Ok(0)
}

fn cmd_edit(
    project: Option<&Path>,
    draft: &Path,
    section: Option<&str>,
    origin: &str,
    sources: &[String],
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let result = start_session(&root, draft, section, origin, sources)?;
    let session_id = result
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if as_json {
        println!(
            "{}",
            to_python_json(&Value::Object(result), JsonStyle::Pretty, false, false)?
        );
    } else {
        format::print_started(&root, &result);
        println!("Opening the desktop editor for {session_id}");
    }
    let _ = io::stdout().flush();
    let code = launch::launch_editor(&root, None, Some(&session_id), Some(draft))?;
    if code != 0 {
        eprintln!("Finish later with: ghostless finish --session {session_id}");
    }
    Ok(code)
}

fn cmd_finish(
    project: Option<&Path>,
    final_path: Option<&Path>,
    session: Option<&str>,
    note: Option<&str>,
    checks: &[String],
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let result = finish_session(&root, final_path, session, note, checks)?;
    if as_json {
        println!(
            "{}",
            to_python_json(&Value::Object(result), JsonStyle::Pretty, false, false)?
        );
    } else {
        let sid = result
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let learned = result
            .get("learnedPath")
            .and_then(Value::as_str)
            .unwrap_or("");
        println!("Finished {sid}");
        println!(
            "  final:   {}",
            root.join("sessions").join(sid).join("after.md").display()
        );
        println!(
            "  receipt: {}",
            root.join("sessions")
                .join(sid)
                .join("receipt.json")
                .display()
        );
        println!("  learned: {}", root.join(learned).display());
        if let Some(tier) = result
            .get("tier")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            println!("  measured as {tier}");
        }
        format::print_saved_checks(result.get("checks"));
    }
    Ok(0)
}

fn cmd_sessions(
    project: Option<&Path>,
    open: Option<&str>,
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let found = list_sessions(&root)?;
    if let Some(open_id) = open.filter(|s| !s.is_empty()) {
        let Some(matched) = found
            .iter()
            .find(|item| item.get("id").and_then(Value::as_str) == Some(open_id))
        else {
            return Err(CoreError::project(format!(
                "No edit session {open_id}. Run `ghostless sessions` to list them."
            )));
        };
        if as_json {
            println!(
                "{}",
                to_python_json(
                    &Value::Object(matched.clone()),
                    JsonStyle::Pretty,
                    false,
                    false
                )?
            );
        } else {
            println!("Opening {open_id}");
        }
        let _ = io::stdout().flush();
        return launch::launch_editor(&root, None, Some(open_id), None);
    }
    if as_json {
        let arr = Value::Array(found.into_iter().map(Value::Object).collect());
        println!("{}", to_python_json(&arr, JsonStyle::Pretty, false, false)?);
    } else if found.is_empty() {
        println!("No edit sessions yet.");
    } else {
        for item in found {
            println!(
                "{}  {}  {}",
                display_val(item.get("id")),
                display_val(item.get("status")),
                display_val(item.get("sourceDraftName")),
            );
        }
    }
    Ok(0)
}

fn cmd_snapshot(project: Option<&Path>, session: &str) -> Result<i32, CoreError> {
    let mut raw = String::new();
    io::stdin().read_to_string(&mut raw)?;
    let payload: Value = serde_json::from_str(&raw).map_err(|exc| {
        CoreError::project(format!(
            "Snapshot input is not JSON: {}",
            bridge::python_json_decode_error(&raw, &exc)
        ))
    })?;
    let Some(obj) = payload.as_object() else {
        return Err(CoreError::project(
            "Snapshot input must contain string `after` and `notes` fields.",
        ));
    };
    let (Some(after), Some(notes)) = (
        obj.get("after").and_then(Value::as_str),
        obj.get("notes").and_then(Value::as_str),
    ) else {
        return Err(CoreError::project(
            "Snapshot input must contain string `after` and `notes` fields.",
        ));
    };
    let root = find_project(project)?;
    let result = snapshot_session(&root, session, after, notes)?;
    println!(
        "{}",
        to_python_json(&Value::Object(result), JsonStyle::Default, false, false)?
    );
    Ok(0)
}

fn cmd_save(
    project: Option<&Path>,
    style: Option<&str>,
    audience: Option<&str>,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let (kind, text) = match (style, audience) {
        (Some(s), None) => ("style", s),
        (None, Some(a)) => ("audience", a),
        _ => return Err(CoreError::project("save needs --style or --audience.")),
    };
    let result = save_note(&root, kind, text)?;
    if result.appended {
        println!("appended to {}", result.path.display());
    } else {
        println!("already in {}", result.path.display());
    }
    println!("Tracked, not uploaded. Review with `git diff` before committing.");
    println!("Run `ghostless build` to fold it into the guide.");
    Ok(0)
}

fn cmd_export(
    project: Option<&Path>,
    excerpts: bool,
    out: Option<&Path>,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let stats = load_stats(&root)?;
    warn_if_stale(&stale_inputs(&root));
    let destination = write_export(&root, &stats, excerpts, out)?;
    println!("{}", destination.display());
    if excerpts {
        println!("Included short gold excerpts.");
    } else {
        println!("Excerpts omitted. Pass --excerpts to include short gold samples.");
    }
    Ok(0)
}

fn cmd_rules(
    project: Option<&Path>,
    action: &str,
    rule_id: Option<&str>,
    section: Option<&str>,
    make_global: bool,
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    if action == "list" {
        let summary = rules_summary(&root, None)?;
        if as_json {
            println!(
                "{}",
                to_python_json(&summary, JsonStyle::Pretty, false, false)?
            );
        } else {
            println!("{}", format::format_rules(&summary));
        }
        return Ok(0);
    }
    let Some(rid) = rule_id else {
        return Err(CoreError::project(format!(
            "`ghostless rules {action}` needs a rule id, for example cut:delve."
        )));
    };
    if action != "confirm" && make_global {
        return Err(CoreError::project("--global only applies to confirm."));
    }
    if matches!(action, "reject" | "retire") && section.is_some() {
        return Err(CoreError::project("--section only applies to confirm."));
    }
    if action == "confirm" && section.is_some() && make_global {
        return Err(CoreError::project(
            "--global cannot be combined with --section.",
        ));
    }
    let result = match action {
        "confirm" => confirm_rule(&root, rid, if make_global { None } else { section })?,
        "reject" => reject_rule(&root, rid)?,
        _ => retire_rule(&root, rid)?,
    };
    if as_json {
        println!(
            "{}",
            to_python_json(&Value::Object(result), JsonStyle::Pretty, false, false)?
        );
        return Ok(0);
    }
    let status = result.get("status").and_then(Value::as_str).unwrap_or("");
    println!("{}: {status}", display_val(result.get("id")));
    if let Some(scope) = result.get("scope").and_then(Value::as_str) {
        println!("  scope: {scope}");
    }
    if let Some(receipts) = result
        .get("receipts")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        let joined = receipts
            .iter()
            .map(|v| display_val(Some(v)))
            .collect::<Vec<_>>()
            .join(", ");
        println!("  receipts: {joined}");
    }
    if status == "confirmed" {
        println!("  Active on the next build.");
    } else if status == "rejected" {
        println!("  Suppressed for good; rebuilds will not bring it back.");
    } else {
        println!("  Retired; the decision stays on record.");
    }
    println!("Run `ghostless build` to update voice-guide.md.");
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
fn cmd_checks(
    project: Option<&Path>,
    action: &str,
    target: Option<&str>,
    text: Option<&str>,
    section: Option<&str>,
    make_global: bool,
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    if action == "list" {
        if target.is_some() || text.is_some() || section.is_some() || make_global {
            return Err(CoreError::project(
                "`ghostless checks` lists decisions. Pass confirm, reject, or add to change one.",
            ));
        }
        let summary = checks_summary(&root)?;
        if as_json {
            println!(
                "{}",
                to_python_json(&summary, JsonStyle::Pretty, false, false)?
            );
        } else {
            println!("{}", format::format_checks(&summary));
        }
        return Ok(0);
    }
    if action == "add" {
        let (Some(slug), Some(txt)) = (target, text) else {
            return Err(CoreError::project(
                "`ghostless checks add <slug> --text` needs the learned pair and the sentence.",
            ));
        };
        if section.is_some() || make_global {
            return Err(CoreError::project(
                "--section and --global apply to confirm. Add the check, then confirm it.",
            ));
        }
        let prepared = write_pair_checks(&root, slug, &[txt.to_string()])?;
        let val = Value::Array(prepared.into_iter().map(Value::Object).collect());
        if as_json {
            println!("{}", to_python_json(&val, JsonStyle::Pretty, false, false)?);
        } else {
            format::print_saved_checks(Some(&val));
        }
        return Ok(0);
    }
    let Some(tok) = target else {
        return Err(CoreError::project(format!(
            "`ghostless checks {action}` needs a check id or the check sentence."
        )));
    };
    if action == "reject" && (section.is_some() || make_global) {
        return Err(CoreError::project(
            "--section and --global only apply to confirm.",
        ));
    }
    if text.is_some() {
        return Err(CoreError::project("--text is only for add."));
    }
    if action == "confirm" && section.is_some() && make_global {
        return Err(CoreError::project(
            "--global cannot be combined with --section.",
        ));
    }
    let result = if action == "confirm" {
        confirm_check(
            &root,
            tok,
            if make_global { None } else { section },
            make_global,
        )?
    } else {
        reject_check(&root, tok)?
    };
    if as_json {
        println!(
            "{}",
            to_python_json(&Value::Object(result), JsonStyle::Pretty, false, false)?
        );
        return Ok(0);
    }
    let status = result.get("status").and_then(Value::as_str).unwrap_or("");
    println!("{}: {status}", display_val(result.get("id")));
    if let Some(sec) = result.get("section").and_then(Value::as_str) {
        println!("  section: {sec}");
    }
    if let Some(txt) = result.get("text").and_then(Value::as_str) {
        println!("  {txt}");
    }
    if status == "confirmed" {
        println!(
            "  Active on the next build. `ghostless eval` grades it apart from the mechanical score."
        );
    } else {
        println!("  Rejected. A later edit will not bring it back.");
    }
    println!("Run `ghostless build` to update voice-guide.md.");
    Ok(0)
}

fn cmd_eval(
    project: Option<&Path>,
    holdout: Option<i64>,
    seed: i64,
    cv: bool,
    as_json: bool,
) -> Result<i32, CoreError> {
    let root = find_project(project)?;
    let report = evaluate(&root, holdout, seed, if cv { Some(true) } else { None })?;
    if as_json {
        println!(
            "{}",
            to_python_json(&report, JsonStyle::Pretty, false, false)?
        );
    } else {
        print!("{}", format_eval(&report));
    }
    Ok(if report.ok { 0 } else { 1 })
}

fn gold_prose_pieces(root: &Path) -> Result<usize, CoreError> {
    let pieces = discover(root, &load_manifest(root)?)?;
    Ok(pieces
        .iter()
        .filter(|p| p.tier == Tier::Gold && p.kind == Kind::Prose)
        .count())
}

fn learned_placements(root: &Path) -> (usize, usize) {
    let mut gold = 0usize;
    let mut edited = 0usize;
    for meta_path in sorted_gold_metas(root) {
        let Ok(raw) = fs::read_to_string(&meta_path) else {
            continue;
        };
        let Ok(Value::Object(meta)) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Ok(prov) = read_provenance(&meta, &meta_path.to_string_lossy()) else {
            continue;
        };
        if placement_for(&prov) == Tier::Gold {
            gold += 1;
        } else {
            edited += 1;
        }
    }
    (gold, edited)
}

fn placement_note(tier: &str) -> &str {
    match tier {
        "gold" => "gold weight, counts toward the bronze threshold",
        "edited" => "paragraph length only, capped, not gold",
        other => other,
    }
}

fn warn_if_stale(stale: &[String]) {
    if stale.is_empty() {
        return;
    }
    let shown: Vec<&str> = stale.iter().take(3).map(String::as_str).collect();
    let extra = if stale.len() > 3 {
        format!(" (+{} more)", stale.len() - 3)
    } else {
        String::new()
    };
    eprintln!(
        "ghostless: voice-stats.json is older than {}{extra}. Run `ghostless build` to refresh.",
        shown.join(", ")
    );
}

fn load_stats(root: &Path) -> Result<Map<String, Value>, CoreError> {
    let path = root.join("voice-stats.json");
    if !path.is_file() {
        eprintln!("No voice-stats.json yet. Building first.");
        let stats = build_voice(root)?;
        return match serde_json::to_value(&stats)? {
            Value::Object(map) => Ok(map),
            _ => Err(CoreError::project(
                "voice-stats.json is unreadable. Run ghostless build.",
            )),
        };
    }
    let raw = fs::read_to_string(&path)?;
    let data: Value = serde_json::from_str(&raw)?;
    match data {
        Value::Object(map) => Ok(map),
        _ => Err(CoreError::project(
            "voice-stats.json is unreadable. Run ghostless build.",
        )),
    }
}

fn display_val(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(Value::Number(n)) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(u) = n.as_u64() {
                u.to_string()
            } else if let Some(f) = n.as_f64() {
                PyNumber::Float(f).to_string()
            } else {
                n.to_string()
            }
        }
        Some(other) => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maybe_check_for_update_is_npm_gated_and_formats_notice() {
        let _lock = TEST_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let orig = env::var_os("GHOSTLESS_LAUNCHER");

        unsafe {
            env::remove_var("GHOSTLESS_LAUNCHER");
        }
        let mut buf = Vec::new();
        maybe_check_for_update_with(
            None,
            |_| panic!("must not check when GHOSTLESS_LAUNCHER != npm"),
            &mut buf,
        );
        assert!(buf.is_empty());

        unsafe {
            env::set_var("GHOSTLESS_LAUNCHER", "cargo");
        }
        maybe_check_for_update_with(
            None,
            |_| panic!("must not check when GHOSTLESS_LAUNCHER == cargo"),
            &mut buf,
        );
        assert!(buf.is_empty());

        unsafe {
            env::set_var("GHOSTLESS_LAUNCHER", "npm");
        }
        let project = Path::new("/tmp/voice");
        let mut seen_project = None;
        maybe_check_for_update_with(
            Some(project),
            |p| {
                seen_project = p.map(Path::to_path_buf);
                "update 9.9.9".to_string()
            },
            &mut buf,
        );
        assert_eq!(seen_project.as_deref(), Some(project));
        assert_eq!(
            String::from_utf8(buf).unwrap(),
            "ghostless: 9.9.9 is available. Run 'ghostless update' to install it.\n"
        );

        for silent in ["current", "skip", "disabled"] {
            let mut silent_buf = Vec::new();
            maybe_check_for_update_with(None, |_| silent.to_string(), &mut silent_buf);
            assert!(silent_buf.is_empty(), "expected no notice for {silent}");
        }

        unsafe {
            match orig {
                Some(v) => env::set_var("GHOSTLESS_LAUNCHER", v),
                None => env::remove_var("GHOSTLESS_LAUNCHER"),
            }
        }
    }

    #[test]
    fn cli_extracts_project_arg_for_update_check() {
        let parsed = Cli::try_parse_from(["ghostless", "build", "--project", "/tmp/my-voice"])
            .expect("parse build --project");
        assert_eq!(
            parsed.command.as_ref().and_then(Command::project_arg),
            Some(Path::new("/tmp/my-voice"))
        );

        let empty_project_cmd = Command::Build {
            project: Some(PathBuf::new()),
            json: false,
        };
        assert_eq!(empty_project_cmd.project_arg(), None);

        let parsed_bridge = Cli::try_parse_from(["ghostless", "bridge"]).expect("parse bridge");
        assert!(matches!(parsed_bridge.command, Some(Command::Bridge)));
        assert_eq!(
            parsed_bridge
                .command
                .as_ref()
                .and_then(Command::project_arg),
            None
        );
    }
}
