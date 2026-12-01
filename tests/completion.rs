use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

fn candidates(home: &Path, args: &[&str]) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_smee"))
        .env("HOME", home)
        .current_dir(home)
        .env("SMEE_COMPLETE", "bash")
        .env("_CLAP_COMPLETE_INDEX", args.len().to_string())
        .env("_CLAP_IFS", "\x0b")
        .args(["--", "smee"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .split_terminator('\x0b')
        .map(str::to_owned)
        .collect()
}

#[test]
fn set_suggests_live_files_from_the_selected_directory() {
    let temp = Command::new("mktemp").arg("-d").output().unwrap();
    assert!(temp.status.success());
    let home = Path::new(std::str::from_utf8(&temp.stdout).unwrap().trim());
    let kube = home.join(".kube");
    assert!(candidates(home, &["set", ""]).is_empty());
    fs::create_dir(&kube).unwrap();
    assert!(candidates(home, &["set", ""]).is_empty());
    fs::write(kube.join("dev cluster"), "").unwrap();
    symlink("dev cluster", kube.join("config")).unwrap();
    symlink("dev cluster", kube.join("dev-link")).unwrap();
    symlink("config", kube.join("active")).unwrap();
    symlink(kube.join("active"), kube.join("indirect")).unwrap();
    symlink("missing", kube.join("broken")).unwrap();
    fs::create_dir(kube.join("cache")).unwrap();
    fs::write(kube.join("split\x0bname"), "").unwrap();
    assert_eq!(candidates(home, &["set", ""]), ["dev cluster", "dev-link"]);
    assert_eq!(candidates(home, &["set", "dev "]), ["dev cluster"]);

    fs::write(home.join("prod cluster"), "").unwrap();
    assert_eq!(
        candidates(home, &["-v", ".", "set", "pr"]),
        ["prod cluster"]
    );
    assert_eq!(candidates(home, &["'.'", "set", "pr"]), ["prod cluster"]);
    assert_eq!(candidates(home, &[".", "set", "'prod c"]), ["prod cluster"]);
    assert_eq!(
        candidates(home, &["set", "--", ""]),
        ["dev cluster", "dev-link"]
    );
    fs::write(home.join("prod2"), "").unwrap();
    assert_eq!(
        candidates(home, &[".", "set", "pr"]),
        ["prod cluster", "prod2"]
    );
    assert!(candidates(home, &["delete", "dev cluster"]).is_empty());
    assert!(kube.join("dev cluster").exists());
    assert_eq!(
        fs::read_link(kube.join("config")).unwrap(),
        Path::new("dev cluster")
    );
    let matches = candidates(home, &[".kube", "set", "dev "]);
    let selected = Command::new(env!("CARGO_BIN_EXE_smee"))
        .current_dir(home)
        .args([".kube", "set", &matches[0]])
        .status()
        .unwrap();
    assert!(selected.success());
    assert_eq!(
        kube.join("config").canonicalize().unwrap(),
        kube.join("dev cluster").canonicalize().unwrap()
    );
    fs::write(kube.join("-prod"), "").unwrap();
    let names = candidates(home, &["set", ""]);
    assert!(names.iter().any(|name| name == "./-prod"), "{names:?}");
    let matches = candidates(home, &["set", "./-p"]);
    assert_eq!(matches, ["./-prod"]);
    assert!(Command::new(env!("CARGO_BIN_EXE_smee"))
        .env("HOME", home)
        .args(["set", &matches[0]])
        .status()
        .unwrap()
        .success());
    assert_eq!(
        kube.join("config").canonicalize().unwrap(),
        kube.join("-prod").canonicalize().unwrap()
    );
    assert_eq!(candidates(home, &["set", "--", "-p"]), ["-prod"]);
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn prints_the_shell_hook_for_bash_and_zsh() {
    for (shell, registration) in [("bash", "complete "), ("zsh", "compdef ")] {
        let output = Command::new(env!("CARGO_BIN_EXE_smee"))
            .args(["completions", shell])
            .output()
            .unwrap();
        assert!(output.status.success(), "{shell} hook failed");
        assert!(String::from_utf8(output.stdout)
            .unwrap()
            .contains(registration));
    }
}

#[test]
fn bash_keeps_wildcard_names_literal() {
    let output = Command::new("bash")
        .args([
            "-c",
            r#"
            set -e
            work=$(mktemp -d)
            trap 'rm -rf -- "$work"' EXIT
            cd "$work"
            export HOME="$PWD"
            mkdir .kube
            touch '.kube/*' 'unrelated'
            smee() { "$smee_binary" "$@"; }
            eval "$(smee completions bash)"
            COMP_WORDS=(smee set '')
            COMP_CWORD=2 COMP_TYPE=9 _clap_complete_smee smee '' set
            printf '%s\n' "${COMPREPLY[@]}"
        "#,
        ])
        .env("smee_binary", env!("CARGO_BIN_EXE_smee"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output.stderr);
    assert_eq!(output.stdout, b"*\n");
}
