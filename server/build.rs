//! Sets `PLINKO_BUILD`, which the client and the server compare when the client connects, to
//! `git describe`, or to `PLINKO_BUILD` from the environment for a build outside git.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=PLINKO_BUILD");
    let build = match std::env::var("PLINKO_BUILD") {
        Ok(build) => build,
        Err(_) => {
            watch_git();
            let describe = ["describe", "--tags", "--always", "--dirty"];
            let version = concat!("v", env!("CARGO_PKG_VERSION"));
            git(&describe).unwrap_or_else(|| version.to_string())
        }
    };
    // goes in the socket's query unescaped
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
    let build: String = build
        .chars()
        .map(|c| if plain(c) { c } else { '_' })
        .collect();
    println!("cargo:rustc-env=PLINKO_BUILD={build}");
}

/// Reruns on a commit, a checkout, a new tag, or a change staged
fn watch_git() {
    let dir = git(&["rev-parse", "--git-dir"]);
    let common = git(&["rev-parse", "--git-common-dir"]);
    let own = ["HEAD", "index"].map(|f| dir.as_ref().map(|d| format!("{d}/{f}")));
    let shared = ["refs/heads", "refs/tags", "packed-refs"]
        .map(|f| common.as_ref().map(|d| format!("{d}/{f}")));
    // cargo reruns every build for a path that is not there
    let watched = own.into_iter().chain(shared).flatten();
    for path in watched.filter(|p| std::path::Path::new(p).exists()) {
        println!("cargo:rerun-if-changed={path}");
    }
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| text.trim().to_string())
}
