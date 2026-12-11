//! Python `argparse`-compatible usage, help, and error rendering driven from
//! the `clap::Command` tree.
//!
//! Targets the normalised modern CPython `argparse` output pinned in
//! `scripts/golden/capture.py` (80-column layout, unquoted choice lists, and
//! `{choices} ...` kept on one usage line).

use std::any::TypeId;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{self, Write};

use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Arg, ArgAction, ArgGroup, Command};

use ghostless_core::io::py_repr_str;

const HELP_WIDTH: usize = 78; // 80 columns - 2, matching argparse.HelpFormatter
const INDENT_INCREMENT: usize = 2;
const MAX_HELP_POSITION: usize = 24;

/// Render Python `argparse`-style `usage: ...` (always ends with `\n`).
pub fn render_usage(cmd: &Command, prog: &str) -> String {
    let prefix = "usage: ";
    let opt_parts = option_usage_parts(cmd);
    let pos_parts = positional_usage_parts(cmd);

    let mut all_parts = Vec::with_capacity(1 + opt_parts.len() + pos_parts.len());
    all_parts.push(prog.to_string());
    all_parts.extend(opt_parts.iter().cloned());
    all_parts.extend(pos_parts.iter().cloned());

    let single = all_parts.join(" ");
    if prefix.len() + single.len() <= HELP_WIDTH {
        return format!("{prefix}{single}\n");
    }

    let lines = if prefix.len() + prog.len() <= (HELP_WIDTH * 3) / 4 {
        let indent = " ".repeat(prefix.len() + prog.len() + 1);
        if !opt_parts.is_empty() {
            let mut head = Vec::with_capacity(1 + opt_parts.len());
            head.push(prog.to_string());
            head.extend(opt_parts);
            let mut out = wrap_usage_parts(&head, &indent, Some(prefix));
            out.extend(wrap_usage_parts(&pos_parts, &indent, None));
            out
        } else if !pos_parts.is_empty() {
            let mut head = Vec::with_capacity(1 + pos_parts.len());
            head.push(prog.to_string());
            head.extend(pos_parts);
            wrap_usage_parts(&head, &indent, Some(prefix))
        } else {
            vec![prog.to_string()]
        }
    } else {
        let indent = " ".repeat(prefix.len());
        let mut combined = Vec::with_capacity(opt_parts.len() + pos_parts.len());
        combined.extend(opt_parts.iter().cloned());
        combined.extend(pos_parts.iter().cloned());
        let mut out = wrap_usage_parts(&combined, &indent, None);
        if out.len() > 1 {
            out.clear();
            out.extend(wrap_usage_parts(&opt_parts, &indent, None));
            out.extend(wrap_usage_parts(&pos_parts, &indent, None));
        }
        let mut full = Vec::with_capacity(1 + out.len());
        full.push(prog.to_string());
        full.extend(out);
        full
    };

    format!("{prefix}{}\n", lines.join("\n"))
}

fn wrap_usage_parts(parts: &[String], indent: &str, prefix: Option<&str>) -> Vec<String> {
    if parts.is_empty() {
        return Vec::new();
    }
    let indent_len = indent.len();
    let mut lines: Vec<String> = Vec::new();
    let mut line: Vec<&str> = Vec::new();
    let mut line_len = match prefix {
        Some(p) => p.len() as isize - 1,
        None => indent_len as isize - 1,
    };
    for part in parts {
        let plen = part.chars().count() as isize;
        if line_len + 1 + plen > HELP_WIDTH as isize && !line.is_empty() {
            lines.push(format!("{indent}{}", line.join(" ")));
            line.clear();
            line_len = indent_len as isize - 1;
        }
        line.push(part.as_str());
        line_len += plen + 1;
    }
    if !line.is_empty() {
        lines.push(format!("{indent}{}", line.join(" ")));
    }
    if prefix.is_some()
        && let Some(first) = lines.first_mut()
    {
        *first = first[indent_len..].to_string();
    }
    lines
}

fn visible_groups(cmd: &Command) -> Vec<&ArgGroup> {
    cmd.get_groups()
        .filter(|g| {
            !(*g).clone().is_multiple()
                && !g.get_id().as_str().eq_ignore_ascii_case(cmd.get_name())
                && g.get_args().count() > 1
        })
        .collect()
}

fn option_usage_parts(cmd: &Command) -> Vec<String> {
    let mut parts = vec!["[-h]".to_string()];
    let groups = visible_groups(cmd);
    let mut emitted_groups: HashSet<String> = HashSet::new();

    for arg in cmd.get_arguments() {
        if is_help_arg(arg) || arg.is_positional() || arg.is_hide_set() {
            continue;
        }
        if let Some(group) = groups
            .iter()
            .find(|g| g.get_args().any(|id| id == arg.get_id()))
        {
            let gid = group.get_id().as_str().to_string();
            if emitted_groups.insert(gid) {
                let mut members = Vec::new();
                for member_id in group.get_args() {
                    if let Some(member) = cmd.get_arguments().find(|a| a.get_id() == member_id) {
                        members.push(format_option_invocation_for_usage(member));
                    }
                }
                let joined = members.join(" | ");
                if group.is_required_set() {
                    parts.push(format!("({joined})"));
                } else {
                    parts.push(format!("[{joined}]"));
                }
            }
            continue;
        }
        let inv = format_option_invocation_for_usage(arg);
        if arg.is_required_set() {
            parts.push(inv);
        } else {
            parts.push(format!("[{inv}]"));
        }
    }
    parts
}

fn positional_usage_parts(cmd: &Command) -> Vec<String> {
    let mut parts = Vec::new();
    for arg in cmd.get_arguments() {
        if !arg.is_positional() || arg.is_hide_set() {
            continue;
        }
        let token = format_positional_metavar(arg);
        if is_positional_required(arg) {
            parts.push(token);
        } else {
            parts.push(format!("[{token}]"));
        }
    }
    let subcmds: Vec<&str> = cmd
        .get_subcommands()
        .filter(|s| !s.is_hide_set())
        .map(Command::get_name)
        .collect();
    if !subcmds.is_empty() {
        parts.push(format!("{{{}}} ...", subcmds.join(",")));
    }
    parts
}

fn is_help_arg(arg: &Arg) -> bool {
    arg.get_id().as_str() == "help" || matches!(arg.get_action(), ArgAction::Help)
}

fn takes_value(arg: &Arg) -> bool {
    !matches!(
        arg.get_action(),
        ArgAction::SetTrue | ArgAction::SetFalse | ArgAction::Count | ArgAction::Help
    )
}

fn is_positional_required(arg: &Arg) -> bool {
    arg.is_required_set() && arg.get_default_values().is_empty()
}

fn option_metavar(arg: &Arg) -> String {
    let choices: Vec<String> = arg
        .get_possible_values()
        .into_iter()
        .filter(|pv| !pv.is_hide_set())
        .map(|pv| pv.get_name().to_string())
        .collect();
    if !choices.is_empty() {
        return format!("{{{}}}", choices.join(","));
    }
    if let Some(names) = arg.get_value_names()
        && let Some(first) = names.first()
    {
        return first.as_str().to_string();
    }
    if let Some(long) = arg.get_long() {
        return long.to_ascii_uppercase().replace('-', "_");
    }
    arg.get_id().as_str().to_ascii_uppercase().replace('-', "_")
}

fn format_option_invocation_for_usage(arg: &Arg) -> String {
    let flag = if let Some(short) = arg.get_short() {
        format!("-{short}")
    } else if let Some(long) = arg.get_long() {
        format!("--{long}")
    } else {
        arg.get_id().as_str().to_string()
    };
    if takes_value(arg) {
        format!("{flag} {}", option_metavar(arg))
    } else {
        flag
    }
}

fn format_option_invocation_for_help(arg: &Arg) -> String {
    let mut flags = Vec::new();
    if let Some(short) = arg.get_short() {
        flags.push(format!("-{short}"));
    }
    if let Some(long) = arg.get_long() {
        flags.push(format!("--{long}"));
    }
    for alias in arg.get_visible_aliases().unwrap_or_default() {
        flags.push(format!("--{alias}"));
    }
    if takes_value(arg) {
        let meta = option_metavar(arg);
        format!("{} {meta}", flags.join(", "))
    } else {
        flags.join(", ")
    }
}

fn format_positional_metavar(arg: &Arg) -> String {
    let choices: Vec<String> = arg
        .get_possible_values()
        .into_iter()
        .filter(|pv| !pv.is_hide_set())
        .map(|pv| pv.get_name().to_string())
        .collect();
    if !choices.is_empty() {
        return format!("{{{}}}", choices.join(","));
    }
    arg.get_id().as_str().to_string()
}

struct HelpItem {
    indent: usize,
    header: String,
    help: Option<String>,
}

/// Render Python `argparse`-style full `--help` output for root or any subcommand.
pub fn render_help(cmd: &Command, prog: &str) -> String {
    let is_root = !prog.contains(' ');
    let mut out = String::new();
    out.push_str(&render_usage(cmd, prog));

    // Only the root parser has a `description=` in Python `lib/ghostless/cli.py`;
    // subparsers only pass `help=` (which appears in the parent's subcommand table).
    if is_root && let Some(about) = cmd.get_about() {
        out.push('\n');
        out.push_str(&about.to_string());
        out.push('\n');
    }

    let mut pos_items: Vec<HelpItem> = Vec::new();
    for arg in cmd.get_arguments() {
        if !arg.is_positional() || arg.is_hide_set() {
            continue;
        }
        pos_items.push(HelpItem {
            indent: INDENT_INCREMENT,
            header: format_positional_metavar(arg),
            help: arg.get_help().map(ToString::to_string),
        });
    }

    let subcmds: Vec<&Command> = cmd.get_subcommands().filter(|s| !s.is_hide_set()).collect();
    if !subcmds.is_empty() {
        let names: Vec<&str> = subcmds.iter().map(|s| s.get_name()).collect();
        pos_items.push(HelpItem {
            indent: INDENT_INCREMENT,
            header: format!("{{{}}}", names.join(",")),
            help: None,
        });
        for sub in &subcmds {
            pos_items.push(HelpItem {
                indent: INDENT_INCREMENT * 2,
                header: sub.get_name().to_string(),
                help: sub.get_about().map(ToString::to_string),
            });
        }
    }

    let mut opt_items: Vec<HelpItem> = vec![HelpItem {
        indent: INDENT_INCREMENT,
        header: "-h, --help".to_string(),
        help: Some("show this help message and exit".to_string()),
    }];
    for arg in cmd.get_arguments() {
        if is_help_arg(arg) || arg.is_positional() || arg.is_hide_set() {
            continue;
        }
        opt_items.push(HelpItem {
            indent: INDENT_INCREMENT,
            header: format_option_invocation_for_help(arg),
            help: arg.get_help().map(ToString::to_string),
        });
    }

    let action_max_length = pos_items
        .iter()
        .chain(opt_items.iter())
        .map(|item| item.header.chars().count() + item.indent)
        .max()
        .unwrap_or(0);
    let help_position = (action_max_length + 2).min(MAX_HELP_POSITION);
    let help_width = HELP_WIDTH.saturating_sub(help_position).max(11);

    if !pos_items.is_empty() {
        out.push_str("\npositional arguments:\n");
        for item in &pos_items {
            format_help_item(&mut out, item, help_position, help_width);
        }
    }

    if !opt_items.is_empty() {
        out.push_str("\noptions:\n");
        for item in &opt_items {
            format_help_item(&mut out, item, help_position, help_width);
        }
    }

    if is_root && let Some(after) = cmd.get_after_help() {
        let epilog = after.to_string();
        let trimmed_leading = epilog.trim_start_matches('\n');
        out.push('\n');
        out.push_str(trimmed_leading);
        if !trimmed_leading.ends_with('\n') {
            out.push('\n');
        }
    }

    out
}

fn format_help_item(out: &mut String, item: &HelpItem, help_position: usize, help_width: usize) {
    let action_width = help_position.saturating_sub(item.indent + 2);
    let header_len = item.header.chars().count();
    let indent_str = " ".repeat(item.indent);

    match item
        .help
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => {
            out.push_str(&indent_str);
            out.push_str(&item.header);
            out.push('\n');
        }
        Some(help_text) => {
            let lines = wrap_help_text(help_text, help_width);
            if header_len <= action_width {
                let pad = " ".repeat(action_width - header_len + 2);
                out.push_str(&indent_str);
                out.push_str(&item.header);
                out.push_str(&pad);
                out.push_str(&lines[0]);
                out.push('\n');
            } else {
                out.push_str(&indent_str);
                out.push_str(&item.header);
                out.push('\n');
                out.push_str(&" ".repeat(help_position));
                out.push_str(&lines[0]);
                out.push('\n');
            }
            let cont_indent = " ".repeat(help_position);
            for line in &lines[1..] {
                out.push_str(&cont_indent);
                out.push_str(line);
                out.push('\n');
            }
        }
    }
}

/// Wrap help text matching Python `argparse.HelpFormatter._split_lines`
/// (`re.sub(r'\s+', ' ', text).strip()` followed by `textwrap.wrap(text, width)`
/// with `break_on_hyphens=True`).
fn wrap_help_text(text: &str, width: usize) -> Vec<String> {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return vec![String::new()];
    }
    let chunks = split_textwrap_chunks(&normalized);
    wrap_chunks(&chunks, width)
}

fn is_letter(c: char) -> bool {
    (c.is_alphanumeric() || c == '_') && !c.is_numeric()
}

fn is_word_or_punct_before_emdash(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '!' | '"' | '\'' | '&' | '.' | ',' | '?')
}

/// Split single-space-normalized text into chunks equivalent to Python's
/// `textwrap.TextWrapper._split` with `break_on_hyphens=True`.
fn split_textwrap_chunks(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut first = true;
    for word in text.split(' ') {
        if !first {
            chunks.push(" ".to_string());
        }
        first = false;
        split_word_hyphens(word, &mut chunks);
    }
    chunks
}

fn split_word_hyphens(word: &str, out: &mut Vec<String>) {
    let chars: Vec<char> = word.chars().collect();
    let n = chars.len();
    let mut start = 0usize;
    let mut i = 0usize;

    while i < n {
        if chars[i] == '-' {
            // Count consecutive hyphens starting at i.
            let mut j = i;
            while j < n && chars[j] == '-' {
                j += 1;
            }
            let run_len = j - i;
            if run_len >= 2 {
                // Em-dash between words: (?<=[\w!"'&.,?]) -{2,} (?=\w)
                if i > start
                    && is_word_or_punct_before_emdash(chars[i - 1])
                    && j < n
                    && (chars[j].is_alphanumeric() || chars[j] == '_')
                {
                    out.push(chars[start..i].iter().collect());
                    out.push(chars[i..j].iter().collect());
                    start = j;
                }
                i = j;
                continue;
            }
            // Single hyphen:
            //   -(?: (?<=[^\d\W]{2}-) | (?<=[^\d\W]-[^\d\W]-))
            //   (?= [^\d\W] -? [^\d\W])
            let left_ok = (i >= 2 && is_letter(chars[i - 1]) && is_letter(chars[i - 2]))
                || (i >= 3
                    && is_letter(chars[i - 1])
                    && chars[i - 2] == '-'
                    && is_letter(chars[i - 3]));
            let right_ok = (i + 2 < n && is_letter(chars[i + 1]) && is_letter(chars[i + 2]))
                || (i + 3 < n
                    && is_letter(chars[i + 1])
                    && chars[i + 2] == '-'
                    && is_letter(chars[i + 3]));
            if left_ok && right_ok {
                out.push(chars[start..=i].iter().collect());
                start = i + 1;
            }
            i += 1;
        } else {
            i += 1;
        }
    }

    if start < n {
        out.push(chars[start..n].iter().collect());
    }
}

/// Mirror Python `textwrap.TextWrapper._wrap_chunks` (with `drop_whitespace=True`,
/// `break_long_words=True`).
fn wrap_chunks(chunks: &[String], width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut rev: Vec<String> = chunks.iter().rev().cloned().collect();

    while !rev.is_empty() {
        let mut cur_line: Vec<String> = Vec::new();
        let mut cur_len = 0usize;

        // Drop leading whitespace on lines after the first.
        if !lines.is_empty() && rev.last().is_some_and(|s| s.trim().is_empty()) {
            rev.pop();
        }

        while let Some(next) = rev.last() {
            let l = next.chars().count();
            if cur_len + l <= width {
                cur_line.push(rev.pop().unwrap());
                cur_len += l;
            } else {
                break;
            }
        }

        // Handle chunk longer than line width.
        if let Some(next) = rev.last()
            && next.chars().count() > width
            && cur_line.is_empty()
        {
            let big = rev.pop().unwrap();
            let space_left = width.saturating_sub(cur_len).max(1);
            let split_at = big
                .char_indices()
                .nth(space_left)
                .map_or(big.len(), |(idx, _)| idx);
            cur_line.push(big[..split_at].to_string());
            if split_at < big.len() {
                rev.push(big[split_at..].to_string());
            }
        }

        // Drop trailing whitespace on the line.
        if cur_line.last().is_some_and(|s| s.trim().is_empty()) {
            cur_line.pop();
        }

        if !cur_line.is_empty() {
            lines.push(cur_line.concat());
        }
    }

    lines
}

/// Determine whether the failing invocation targeted a subcommand or root.
fn detect_target_command<'a>(root: &'a Command, raw_args: &[OsString]) -> (&'a Command, String) {
    for raw in raw_args.iter().skip(1) {
        let s = raw.to_string_lossy();
        if s == "-h" || s == "--help" {
            return (root, root.get_name().to_string());
        }
        if s == "-V" || s == "--version" {
            continue;
        }
        if s == "--" {
            break;
        }
        if s.starts_with('-') {
            return (root, root.get_name().to_string());
        }
        if let Some(sub) = root
            .get_subcommands()
            .find(|c| !c.is_hide_set() && c.get_name() == s.as_ref())
        {
            return (sub, format!("{} {}", root.get_name(), sub.get_name()));
        }
        return (root, root.get_name().to_string());
    }
    (root, root.get_name().to_string())
}

/// Convert a clap error context argument string like `"--before <BEFORE>"`,
/// `"<DRAFT>"`, or `"[ACTION]"` into its Python `argparse` display name
/// (`"--before"`, `"draft"`, `"action"`).
fn clap_arg_to_argparse_name(cmd: &Command, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('-') {
        return trimmed
            .split_whitespace()
            .next()
            .unwrap_or(trimmed)
            .to_string();
    }
    let stripped = trimmed
        .trim_start_matches(['<', '['])
        .trim_end_matches(['>', ']']);
    let lower = stripped.to_ascii_lowercase();
    for arg in cmd.get_arguments() {
        if arg.is_positional()
            && (arg.get_id().as_str().eq_ignore_ascii_case(stripped)
                || arg
                    .get_value_names()
                    .and_then(|v| v.first())
                    .is_some_and(|vn| vn.as_str().eq_ignore_ascii_case(stripped)))
        {
            return arg.get_id().as_str().to_string();
        }
    }
    lower
}

fn find_matching_required_group(cmd: &Command, missing: &[String]) -> Option<Vec<String>> {
    let groups = visible_groups(cmd);
    for group in groups {
        if !group.is_required_set() {
            continue;
        }
        let member_flags: Vec<String> = group
            .get_args()
            .filter_map(|id| cmd.get_arguments().find(|a| a.get_id() == id))
            .map(|a| {
                if let Some(long) = a.get_long() {
                    format!("--{long}")
                } else if let Some(short) = a.get_short() {
                    format!("-{short}")
                } else {
                    a.get_id().as_str().to_string()
                }
            })
            .collect();
        if missing
            .iter()
            .any(|m| m.contains('|') && member_flags.iter().all(|f| m.contains(f.as_str())))
        {
            return Some(member_flags);
        }
    }
    None
}

fn arg_expects_int(cmd: &Command, arg_name: &str) -> bool {
    let clean = arg_name.trim_start_matches('-');
    cmd.get_arguments().any(|a| {
        let matches_name = a.get_long() == Some(clean)
            || a.get_id().as_str() == clean
            || a.get_short().is_some_and(|c| format!("-{c}") == arg_name);
        matches_name && a.get_value_parser().type_id() == TypeId::of::<i64>()
    })
}

/// Handle a `clap::Error`, printing `argparse`-compatible output to stdout
/// (for help, returning `0`) or stderr (for usage errors, returning `2`).
pub fn handle_clap_error(root: &Command, err: &clap::Error, raw_args: &[OsString]) -> i32 {
    let (target, prog) = detect_target_command(root, raw_args);

    if err.kind() == ErrorKind::DisplayHelp {
        let text = render_help(target, &prog);
        let _ = io::stdout().write_all(text.as_bytes());
        return 0;
    }

    let message = format_clap_error(root, target, &prog, err, raw_args);
    let _ = io::stderr().write_all(message.as_bytes());
    2
}

fn format_clap_error(
    root: &Command,
    target: &Command,
    prog: &str,
    err: &clap::Error,
    raw_args: &[OsString],
) -> String {
    let root_prog = root.get_name();
    match err.kind() {
        ErrorKind::InvalidSubcommand => {
            let bad = match err.get(ContextKind::InvalidSubcommand) {
                Some(ContextValue::String(s)) => s.as_str(),
                _ => "",
            };
            let choices: Vec<&str> = root
                .get_subcommands()
                .filter(|s| !s.is_hide_set())
                .map(Command::get_name)
                .collect();
            format!(
                "{}{root_prog}: error: argument command: invalid choice: {} (choose from {})\n",
                render_usage(root, root_prog),
                py_repr_str(bad),
                choices.join(", ")
            )
        }
        ErrorKind::MissingRequiredArgument => {
            let missing: Vec<String> = match err.get(ContextKind::InvalidArg) {
                Some(ContextValue::Strings(list)) => list.clone(),
                Some(ContextValue::String(s)) => vec![s.clone()],
                _ => Vec::new(),
            };
            let usage = render_usage(target, prog);
            if let Some(group_flags) = find_matching_required_group(target, &missing) {
                return format!(
                    "{usage}{prog}: error: one of the arguments {} is required\n",
                    group_flags.join(" ")
                );
            }
            let names: Vec<String> = missing
                .iter()
                .map(|m| clap_arg_to_argparse_name(target, m))
                .collect();
            format!(
                "{usage}{prog}: error: the following arguments are required: {}\n",
                names.join(", ")
            )
        }
        ErrorKind::ArgumentConflict => {
            let usage = render_usage(target, prog);
            let arg = match err.get(ContextKind::InvalidArg) {
                Some(ContextValue::String(s)) => clap_arg_to_argparse_name(target, s),
                _ => String::new(),
            };
            let prior = match err.get(ContextKind::PriorArg) {
                Some(ContextValue::String(s)) => clap_arg_to_argparse_name(target, s),
                Some(ContextValue::Strings(list)) => list
                    .first()
                    .map(|s| clap_arg_to_argparse_name(target, s))
                    .unwrap_or_default(),
                _ => String::new(),
            };
            if !arg.is_empty() && !prior.is_empty() {
                let pos = |flag: &str| {
                    raw_args.iter().position(|a| {
                        let s = a.to_string_lossy();
                        s == flag || s.starts_with(&format!("{flag}="))
                    })
                };
                let (later, earlier) = match (pos(&arg), pos(&prior)) {
                    (Some(i), Some(j)) if i < j => (prior, arg),
                    _ => (arg, prior),
                };
                format!(
                    "{usage}{prog}: error: argument {later}: not allowed with argument {earlier}\n"
                )
            } else {
                fallback_error(target, prog, err)
            }
        }
        ErrorKind::InvalidValue | ErrorKind::TooFewValues => {
            let usage = render_usage(target, prog);
            let arg = match err.get(ContextKind::InvalidArg) {
                Some(ContextValue::String(s)) => clap_arg_to_argparse_name(target, s),
                _ => String::new(),
            };
            let bad_val = match err.get(ContextKind::InvalidValue) {
                Some(ContextValue::String(s)) => Some(s.as_str()),
                _ => None,
            };
            let valid_vals: Option<&[String]> = match err.get(ContextKind::ValidValue) {
                Some(ContextValue::Strings(list)) if !list.is_empty() => Some(list.as_slice()),
                _ => None,
            };
            if let (Some(val), Some(choices)) = (bad_val, valid_vals) {
                return format!(
                    "{usage}{prog}: error: argument {arg}: invalid choice: {} (choose from {})\n",
                    py_repr_str(val),
                    choices.join(", ")
                );
            }
            if !arg.is_empty() && bad_val.unwrap_or("").is_empty() {
                return format!("{usage}{prog}: error: argument {arg}: expected one argument\n");
            }
            fallback_error(target, prog, err)
        }
        ErrorKind::ValueValidation => {
            let usage = render_usage(target, prog);
            let arg = match err.get(ContextKind::InvalidArg) {
                Some(ContextValue::String(s)) => clap_arg_to_argparse_name(target, s),
                _ => String::new(),
            };
            let bad_val = match err.get(ContextKind::InvalidValue) {
                Some(ContextValue::String(s)) => Some(s.as_str()),
                _ => None,
            };
            if !arg.is_empty()
                && let Some(val) = bad_val
                && arg_expects_int(target, &arg)
            {
                return format!(
                    "{usage}{prog}: error: argument {arg}: invalid int value: {}\n",
                    py_repr_str(val)
                );
            }
            fallback_error(target, prog, err)
        }
        ErrorKind::UnknownArgument => {
            // In Python argparse with subparsers, unrecognized arguments bubble
            // up to the root parser and display root usage.
            let bad = match err.get(ContextKind::InvalidArg) {
                Some(ContextValue::String(s)) => s.as_str(),
                _ => "",
            };
            if !bad.is_empty() {
                format!(
                    "{}{root_prog}: error: unrecognized arguments: {bad}\n",
                    render_usage(root, root_prog)
                )
            } else {
                fallback_error(root, root_prog, err)
            }
        }
        _ => fallback_error(target, prog, err),
    }
}

fn fallback_error(cmd: &Command, prog: &str, err: &clap::Error) -> String {
    let raw = err.render().to_string();
    let first = raw
        .lines()
        .next()
        .unwrap_or("invalid arguments")
        .strip_prefix("error: ")
        .unwrap_or_else(|| raw.lines().next().unwrap_or("invalid arguments"));
    format!("{}{prog}: error: {first}\n", render_usage(cmd, prog))
}
