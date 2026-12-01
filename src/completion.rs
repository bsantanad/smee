use crate::{cli_s, commands_e};
use clap::{CommandFactory, Parser, ValueEnum};
use clap_complete::engine::{ArgValueCompleter, CompletionCandidate};
use clap_complete::env::{Bash, EnvCompleter, Zsh};
use std::{
    env,
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
};

pub const SHELL_VAR: &str = "SMEE_COMPLETE";

#[derive(Clone, ValueEnum)]
pub enum Shell {
    Bash,
    Zsh,
}

impl Shell {
    fn adapter(&self) -> &dyn EnvCompleter {
        match self {
            Self::Bash => &Bash,
            Self::Zsh => &Zsh,
        }
    }

    pub fn register(&self) -> io::Result<()> {
        let mut script = Vec::new();
        self.adapter()
            .write_registration(SHELL_VAR, "smee", "smee", "smee", &mut script)?;
        let script = String::from_utf8(script).expect("clap_complete generates UTF-8");
        // Ask Readline to quote filenames, including on macOS Bash 3.2.
        let script = match self {
            Self::Bash => script
                // Split on the hook's separator without expanding filename globs.
                .replace("COMPREPLY=( $(", "local replies\n    replies=$(")
                .replace(
                    ") )\n",
                    r#") && IFS="$IFS" read -r -d '' -a COMPREPLY < <(printf '%s\0' "$replies")
"#,
                )
                .replace("complete -o nospace", "complete -o filenames -o nospace"),
            Self::Zsh => script,
        };
        io::Write::write_all(&mut io::stdout().lock(), script.as_bytes())
    }
}

pub fn complete(shell: &OsStr) -> io::Result<()> {
    let shell = Shell::from_str(shell.to_str().unwrap_or(""), false)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    // Generated hooks send: smee -- <command line, including the binary>.
    let mut words: Vec<_> = env::args_os().skip(2).collect();
    let index = env::var("_CLAP_COMPLETE_INDEX")
        .ok()
        .and_then(|s| s.parse().ok());
    let Some(index) = index.filter(|&i| i > 0 && i <= words.len()) else {
        return Ok(());
    };
    if index == words.len() {
        words.push("".into());
    }
    for word in &mut words[..=index] {
        if let Some(decoded) = word.to_str().and_then(unquote) {
            *word = decoded.into();
        }
    }
    let mut cmd = cli_s::command();
    // Parse only through the cursor. A placeholder also handles an empty prefix.
    let line = words[..index]
        .iter()
        .cloned()
        .chain(Some("filename".into()));
    if let Ok(cli_s {
        command: commands_e::set(_),
        dotkube_path,
        ..
    }) = cli_s::try_parse_from(line)
    {
        let dir = PathBuf::from(shellexpand::tilde(&dotkube_path).as_ref());
        let after_separator = words[index - 1] == "--";
        cmd = cmd.mut_subcommand("set", |set| {
            set.mut_arg("kubeconfig_file", |arg| {
                arg.add(ArgValueCompleter::new(move |prefix: &OsStr| {
                    candidates(&dir, prefix, after_separator)
                }))
            })
        });
        if words[index].is_empty() && !after_separator {
            // With an empty filename, Tab should offer only kubeconfigs.
            words.insert(index, "--".into());
            env::set_var("_CLAP_COMPLETE_INDEX", (index + 1).to_string());
        }
    }
    cmd.build();
    shell.adapter().write_complete(
        &mut cmd,
        words,
        env::current_dir().ok().as_deref(),
        &mut io::stdout(),
    )
}

// The hooks pass shell spelling, including quotes around a directory.
// Accept an unfinished quote too, since the user is still typing.
fn unquote(word: &str) -> Option<String> {
    if !word.contains(['\'', '"', '\\']) {
        return None;
    }
    for end in ["", "'", "\""] {
        if let Some(mut parts) = shlex::split(&format!("{word}{end}")) {
            if parts.len() == 1 {
                return parts.pop();
            }
            break;
        }
    }
    None
}

// Follow the final component one link at a time so aliases through config
// are excluded even when config currently resolves to a regular file.
fn selectable_file(entry: &fs::DirEntry, kube_dir: &Path) -> bool {
    let mut path = entry.path();
    if !path.is_file() {
        return false;
    }
    let mut seen = std::collections::HashSet::new();
    while let Ok(target) = fs::read_link(&path) {
        if !seen.insert(path.clone()) {
            return false;
        }
        path.pop();
        path.push(target);
        if path.file_name() == Some(OsStr::new("config"))
            && path.parent().and_then(|p| p.canonicalize().ok()).as_deref() == Some(kube_dir)
        {
            return false;
        }
    }
    true
}

fn candidates(dir: &Path, prefix: &OsStr, after_separator: bool) -> Vec<CompletionCandidate> {
    let Ok(dir) = dir.canonicalize() else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    // Each hook uses a separator to read the list of names from stdout.
    let separator = env::var("_CLAP_IFS").unwrap_or_else(|_| "\n".into());
    let mut result = Vec::new();
    for entry in entries.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == "config" || name.contains(&separator) {
            continue;
        }
        let name = if !after_separator && name.starts_with('-') {
            format!("./{name}")
        } else {
            name
        };
        if name.as_bytes().starts_with(prefix.as_encoded_bytes()) && selectable_file(&entry, &dir) {
            result.push(CompletionCandidate::new(name));
        }
    }
    result.sort();
    result
}
