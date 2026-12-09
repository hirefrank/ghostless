//! `ghostless` command-line interface backed by `ghostless-core`.

pub mod bridge;

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};

use ghostless_core::CoreError;
use ghostless_core::paths::{
    data_home, find_project_with_source, set_default_project, suite_root, version,
};

#[derive(Debug, Parser)]
#[command(
    name = "ghostless",
    about = "Measure a local writing corpus and judge drafts against that voice.",
    disable_version_flag = true
)]
struct Cli {
    /// Print the version and exit
    #[arg(short = 'V', long = "version")]
    version: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create a voice project directory and manifest
    Init {
        directory: Option<PathBuf>,
        #[arg(long)]
        here: bool,
        #[arg(long)]
        force: bool,
        #[arg(long = "no-git")]
        no_git: bool,
    },
    /// Upgrade a v0.1 voice directory to the voice-data repository layout
    Migrate {
        #[arg(long)]
        project: Option<PathBuf>,
        #[arg(long = "no-git")]
        no_git: bool,
    },
    /// Compute weighted stats and write voice-guide.md
    Build {
        #[arg(long)]
        project: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Score a draft against the voice guide
    Judge {
        draft: PathBuf,
        #[arg(long)]
        section: Option<String>,
        #[arg(long)]
        project: Option<PathBuf>,
        #[arg(long)]
        json: bool,
    },
    /// Store a before/after edit and its provenance
    Learn {
        #[arg(long)]
        before: PathBuf,
        #[arg(long)]
        after: PathBuf,
        #[arg(long)]
        section: Option<String>,
        #[arg(long, default_value = "ai-first")]
        origin: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        tool: Option<String>,
        #[arg(long)]
        promote: bool,
        #[arg(long)]
        date: Option<String>,
        #[arg(long = "check")]
        checks: Vec<String>,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Deliberately count a learned final as gold (or return it to edited)
    Promote {
        slug: String,
        #[arg(long)]
        demote: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Capture an immutable draft and a working copy for a later finish
    Start {
        draft: PathBuf,
        #[arg(long)]
        section: Option<String>,
        #[arg(long, default_value = "ai-first")]
        origin: String,
        #[arg(long = "source")]
        sources: Vec<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Start an edit session and open it in the desktop editor
    Edit {
        draft: PathBuf,
        #[arg(long)]
        section: Option<String>,
        #[arg(long, default_value = "ai-first")]
        origin: String,
        #[arg(long = "source")]
        sources: Vec<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Finalize an edit session and learn its changes once
    Finish {
        #[arg(name = "FINAL")]
        final_path: Option<PathBuf>,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long = "check")]
        checks: Vec<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// List edit sessions
    Sessions {
        #[arg(long)]
        open: Option<String>,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Save working text and notes from JSON on stdin
    Snapshot {
        #[arg(long)]
        session: String,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Append a confirmed editorial rule to STYLE.md or AUDIENCE.md
    Save {
        #[arg(long, conflicts_with = "audience")]
        style: Option<String>,
        #[arg(long, conflicts_with = "style")]
        audience: Option<String>,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Write one paste-ready voice guide
    Export {
        #[arg(long)]
        excerpts: bool,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Review, confirm, reject, or retire voice rules mined from your edits
    Rules {
        #[arg(default_value = "list")]
        action: String,
        rule_id: Option<String>,
        #[arg(long)]
        section: Option<String>,
        #[arg(long = "global")]
        make_global: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Review, confirm, or reject yes/no checks saved from an edit
    Checks {
        #[arg(default_value = "list")]
        action: String,
        target: Option<String>,
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        section: Option<String>,
        #[arg(long = "global")]
        make_global: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Hold out part of the corpus and test whether judge scores track your edits
    Eval {
        #[arg(long)]
        holdout: Option<i64>,
        #[arg(long)]
        cv: bool,
        #[arg(long, default_value_t = 0)]
        seed: i64,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Run a local NDJSON stdio worker for desktop editor integration
    Bridge,
    /// Print the voice project directory
    Locate,
    /// Remember a voice project as the default (writes defaultProject to ~/.ghostless/config.json)
    Use { directory: PathBuf },
    /// Print suite, data, and project paths
    Which {
        #[arg(long)]
        project: Option<PathBuf>,
    },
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
    let parsed = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            let code = err.exit_code();
            let _ = err.print();
            return code;
        }
    };

    if parsed.version {
        println!("ghostless {}", version());
        return 0;
    }

    let Some(command) = parsed.command else {
        let mut cmd = Cli::command();
        let _ = cmd.print_help();
        println!();
        return 0;
    };

    match dispatch(command) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("ghostless: {err}");
            2
        }
    }
}

fn dispatch(command: Command) -> Result<i32, CoreError> {
    match command {
        Command::Bridge => Ok(bridge::serve_stdio()),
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
        other => Err(CoreError::project(format!(
            "Command {:?} is not yet ported to Rust.",
            other
        ))),
    }
}
