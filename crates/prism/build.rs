use std::{path::Path, process::Command};

fn checkout_commit() -> Option<String> {
    // Resolve paths through Git. A linked worktree has a .git file and its
    // own HEAD log. The log also changes when the checked-out branch advances.
    let output = Command::new("git")
        .args([
            "rev-parse",
            "--git-path",
            "HEAD",
            "--git-path",
            "logs/HEAD",
            "--short=7",
            "HEAD",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }

    let result = String::from_utf8(output.stdout).ok()?;
    let mut lines = result.lines();
    let commit = lines.next_back()?.trim();
    for path in lines {
        if Path::new(path).is_file() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    Some(commit.to_owned())
}

fn main() {
    let version =
        std::env::var("PRISM_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
    println!("cargo:rustc-env=PRISM_VERSION={version}");
    println!("cargo:rerun-if-env-changed=PRISM_VERSION");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PRISM_COMMIT_HASH");
    println!("cargo:rerun-if-env-changed=GITHUB_SHA");
    println!("cargo:rerun-if-changed=src");

    let commit = std::env::var("PRISM_COMMIT_HASH")
        .or_else(|_| std::env::var("GITHUB_SHA"))
        .ok()
        .or_else(checkout_commit)
        .unwrap_or_else(|| "unknown".to_string());
    let short_commit: String = commit.chars().take(7).collect();

    let build_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    println!("cargo:rustc-env=PRISM_COMMIT_HASH={short_commit}");
    println!("cargo:rustc-env=PRISM_BUILD_TIME={build_time}");
}
