//! Zword, an optional native decompiler run as its own program beside Ghidra.
//!
//! Zword is Apache-2.0 and is not linked or shipped. The person builds the pinned commit, or
//! [`build`] does that into the engine store. Analysis then runs through `zword` with
//! [`craft_anything_platform::process`]. The pin is data: repository URL and commit, not a
//! downloaded binary (the project publishes no release archives).

use craft_anything_evidence::{ErrorCode, ToolError};
use craft_anything_platform::cancel::CancelToken;
use craft_anything_platform::process::Process;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Engine id: settings path, `Requires::Engine`, and the engine-store folder.
pub const ID: &str = "zword";
/// Display name.
pub const NAME: &str = "Zword";
/// Source repository. Fetched only when the person asks to build it.
pub const REPO: &str = "https://github.com/sai2fast/zword";
/// The commit Takumi Anything builds and talks about. Full 40 hex digits.
pub const COMMIT: &str = "13399e63690f8a15fdede1657a841b2aa420dcf6";
/// SPDX id of that commit.
pub const LICENSE: &str = "Apache-2.0";
/// `zword` itself asks for this rustc before it will build.
pub const RUSTC_MAJOR: u32 = 1;
pub const RUSTC_MINOR: u32 = 98;

const SELECTOR_MAX: usize = 512;

/// Folder under the engine store: the built binaries (`bin/zword`) and the analysis store.
pub fn root(engine_store: &Path) -> PathBuf {
    engine_store.join(ID)
}

/// Where `zword --store` keeps imported binaries and pseudocode.
pub fn analysis_store(engine_store: &Path) -> PathBuf {
    root(engine_store).join("store")
}

/// Where a whole-binary export is written, named from the input path so two files don't share it.
pub fn sweep_output(engine_store: &Path, input: &Path) -> PathBuf {
    root(engine_store).join("exports").join(format!("{}.tsv", path_key(input)))
}

/// Source checkout used by [`build`].
pub fn source_dir(engine_store: &Path) -> PathBuf {
    root(engine_store).join("src")
}

/// `true` when `text` is the pinned commit.
pub fn is_pinned_commit(text: &str) -> bool {
    text.trim() == COMMIT && COMMIT.len() == 40 && COMMIT.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A function name or `0x` address Zword's one-call commands accept, and nothing that could be
/// another flag or a second path.
pub fn validate_selector(selector: &str) -> Result<(), ToolError> {
    let ok = !selector.is_empty()
        && selector.len() <= SELECTOR_MAX
        && !selector.starts_with('-')
        && selector.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '$' | '@' | '?' | '+' | '<' | '>' | ',' | '~' | '|' | '-'));
    if ok {
        Ok(())
    } else {
        Err(ToolError::invalid("Zword needs a function name or an 0x address, with no spaces or extra flags.")
            .with_remediation("Pass the name Zword would look up, or an address like 0x140001000."))
    }
}

/// Arguments for `zword decompile <file> <selector> --text --store <store>`.
pub fn decompile_args(store: &Path, input: &Path, selector: &str) -> Result<Vec<OsString>, ToolError> {
    validate_selector(selector)?;
    Ok(vec![
        OsString::from("decompile"),
        input.as_os_str().to_owned(),
        OsString::from(selector),
        OsString::from("--text"),
        OsString::from("--store"),
        store.as_os_str().to_owned(),
    ])
}

/// Arguments for `zword find-function`.
pub fn find_args(store: &Path, input: &Path, name: &str) -> Result<Vec<OsString>, ToolError> {
    validate_selector(name)?;
    Ok(vec![OsString::from("find-function"), input.as_os_str().to_owned(), OsString::from(name), OsString::from("--store"), store.as_os_str().to_owned()])
}

/// Arguments for `zword sweep-export`, which decompiles every function into one file.
pub fn sweep_args(store: &Path, input: &Path, output: &Path, workers: u32) -> Result<Vec<OsString>, ToolError> {
    if !(1..=8).contains(&workers) {
        return Err(ToolError::invalid("Zword's sweep uses 1 to 8 workers."));
    }
    Ok(vec![
        OsString::from("sweep-export"),
        input.as_os_str().to_owned(),
        OsString::from("--output"),
        output.as_os_str().to_owned(),
        OsString::from("--store"),
        store.as_os_str().to_owned(),
        OsString::from("--workers"),
        OsString::from(workers.to_string()),
    ])
}

/// Arguments for `zword-mcp` on loopback stdio, using the same analysis store.
pub fn mcp_args(zword_mcp: &Path, store: &Path) -> Vec<OsString> {
    vec![zword_mcp.as_os_str().to_owned(), OsString::from("--store"), store.as_os_str().to_owned()]
}

/// The sibling `zword-mcp` next to a `zword` binary, when that layout is how Cargo installs them.
pub fn mcp_beside(zword: &Path) -> PathBuf {
    let name = if cfg!(windows) { "zword-mcp.exe" } else { "zword-mcp" };
    zword.parent().map(|d| d.join(name)).unwrap_or_else(|| PathBuf::from(name))
}

/// One external program step, already split into argv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub program: &'static str,
    pub args: Vec<OsString>,
}

/// The git steps that put [`COMMIT`] into `dest`, then the cargo install into `engine_store/zword`.
pub fn build_steps(engine_store: &Path) -> Vec<Step> {
    let dest = source_dir(engine_store);
    let dest_s = dest.as_os_str().to_owned();
    vec![
        Step { program: "git", args: vec![OsString::from("init"), dest_s.clone()] },
        Step { program: "git", args: vec![OsString::from("-C"), dest_s.clone(), OsString::from("remote"), OsString::from("remove"), OsString::from("origin")] },
        Step {
            program: "git",
            args: vec![OsString::from("-C"), dest_s.clone(), OsString::from("remote"), OsString::from("add"), OsString::from("origin"), OsString::from(REPO)],
        },
        Step {
            program: "git",
            args: vec![
                OsString::from("-C"),
                dest_s.clone(),
                OsString::from("fetch"),
                OsString::from("--depth"),
                OsString::from("1"),
                OsString::from("origin"),
                OsString::from(COMMIT),
            ],
        },
        Step { program: "git", args: vec![OsString::from("-C"), dest_s, OsString::from("checkout"), OsString::from("--detach"), OsString::from("FETCH_HEAD")] },
        Step {
            program: "cargo",
            args: vec![
                OsString::from("install"),
                OsString::from("--locked"),
                OsString::from("--path"),
                source_dir(engine_store).as_os_str().to_owned(),
                OsString::from("--root"),
                root(engine_store).as_os_str().to_owned(),
                OsString::from("--bin"),
                OsString::from("zword"),
                OsString::from("--bin"),
                OsString::from("zword-mcp"),
            ],
        },
    ]
}

/// `major.minor` from `rustc --version`, when the line has one.
pub fn rustc_version(line: &str) -> Option<(u32, u32)> {
    let rest = line.trim().strip_prefix("rustc ")?;
    let version = rest.split_whitespace().next()?;
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// Whether this rustc can build the pinned Zword.
pub fn rustc_is_new_enough(version: (u32, u32)) -> bool {
    version >= (RUSTC_MAJOR, RUSTC_MINOR)
}

/// Run `program args` and return stdout. A missing program or a non-zero exit is an error.
pub fn run(program: &Path, args: &[OsString], timeout: Duration, cancel: &CancelToken) -> Result<String, ToolError> {
    let cancel = cancel.clone();
    let out = Process::new(program)
        .args(args.iter().map(OsString::as_os_str))
        .timeout(timeout)
        .stdout_cap(16 << 20)
        .stderr_cap(1 << 20)
        .cancel_when(move || cancel.is_cancelled())
        .label(NAME)
        .run()?;
    if !out.success {
        return Err(craft_anything_platform::process::nonzero_error(NAME, &out));
    }
    Ok(out.stdout_text())
}

/// Build the pinned commit into the engine store. Needs git, cargo and Rust 1.98 or newer.
/// Downloads the source and Zword's crates. Does not read a target.
pub fn build(engine_store: &Path, cancel: &CancelToken) -> Result<PathBuf, ToolError> {
    let rustc = run(&PathBuf::from("rustc"), &[OsString::from("--version")], Duration::from_secs(30), cancel)?;
    let version = rustc_version(&rustc).ok_or_else(|| {
        ToolError::new(ErrorCode::EngineMissing, format!("Couldn't read a rustc version from {rustc:?}."))
            .with_remediation("Install Rust 1.98 or newer, then build Zword again.")
    })?;
    if !rustc_is_new_enough(version) {
        return Err(ToolError::new(
            ErrorCode::EngineMissing,
            format!("Zword's pinned commit needs Rust {}.{}; this rustc is {}.{}.", RUSTC_MAJOR, RUSTC_MINOR, version.0, version.1),
        )
        .with_remediation("Install Rust 1.98 or newer, then run engines_zword_build again."));
    }
    std::fs::create_dir_all(root(engine_store)).map_err(|e| ToolError::new(ErrorCode::FileError, format!("Couldn't create the Zword folder: {e}")))?;
    for step in build_steps(engine_store) {
        // `remote remove` fails the first time there is no origin. That step is optional.
        if step.args.get(2).and_then(|a| a.to_str()) == Some("remote") && step.args.get(3).and_then(|a| a.to_str()) == Some("remove") {
            let _ = run_os(step.program, &step.args, Duration::from_secs(30), cancel);
            continue;
        }
        let limit = if step.program == "cargo" { Duration::from_secs(45 * 60) } else { Duration::from_secs(10 * 60) };
        run_os(step.program, &step.args, limit, cancel)?;
    }
    let head = run_os(
        "git",
        &[OsString::from("-C"), source_dir(engine_store).as_os_str().to_owned(), OsString::from("rev-parse"), OsString::from("HEAD")],
        Duration::from_secs(30),
        cancel,
    )?;
    if !is_pinned_commit(&head) {
        return Err(ToolError::new(ErrorCode::NotSupported, format!("The Zword checkout is {head:?}, not the pinned commit {COMMIT}."))
            .with_remediation("Run engines_zword_build again. Nothing from this checkout is used until the commit matches."));
    }
    let bin = root(engine_store).join("bin").join(if cfg!(windows) { "zword.exe" } else { "zword" });
    if !bin.is_file() {
        return Err(ToolError::new(ErrorCode::EngineMissing, format!("The build finished but {} is not there.", bin.display()))
            .with_remediation("Look at the cargo install output, then run engines_zword_build again."));
    }
    Ok(bin)
}

fn run_os(program: &str, args: &[OsString], timeout: Duration, cancel: &CancelToken) -> Result<String, ToolError> {
    run(Path::new(program), args, timeout, cancel)
}

fn path_key(path: &Path) -> String {
    hex::encode(Sha256::digest(path.to_string_lossy().as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pin_is_one_commit_and_the_public_repository() {
        assert!(is_pinned_commit(COMMIT));
        assert!(REPO.starts_with("https://github.com/sai2fast/zword"));
        assert_eq!(LICENSE, "Apache-2.0");
        let steps = build_steps(Path::new("/store"));
        let fetch = steps.iter().find(|s| s.args.iter().any(|a| a == "fetch")).unwrap();
        assert!(fetch.args.iter().any(|a| a == COMMIT));
        assert!(fetch.args.iter().any(|a| a == REPO) || steps.iter().any(|s| s.args.iter().any(|a| a == REPO)));
        let install = steps.iter().find(|s| s.program == "cargo").unwrap();
        assert!(install.args.iter().any(|a| a == "--locked"));
        assert!(install.args.iter().any(|a| a == "zword-mcp"));
    }

    #[test]
    fn decompile_and_sweep_name_the_store_and_refuse_a_flag() {
        let store = Path::new("/store");
        let input = Path::new("/work/app.exe");
        let args = decompile_args(&analysis_store(store), input, "parse_header").unwrap();
        assert_eq!(args[0], "decompile");
        assert!(args.iter().any(|a| a == "--text"));
        assert!(args.windows(2).any(|w| w[0] == "--store" && w[1] == analysis_store(store).as_os_str()));
        assert!(validate_selector("-text").is_err());
        assert!(validate_selector("has space").is_err());
        let sweep = sweep_args(&analysis_store(store), input, &sweep_output(store, input), 1).unwrap();
        assert_eq!(sweep[0], "sweep-export");
        assert!(sweep_output(store, input).starts_with(root(store)));
        assert!(sweep_args(&analysis_store(store), input, &sweep_output(store, input), 0).is_err());
    }

    #[test]
    fn rustc_1_97_is_not_enough_and_1_98_is() {
        assert_eq!(rustc_version("rustc 1.97.1 (8bab26f4f 2026-07-14)"), Some((1, 97)));
        assert!(!rustc_is_new_enough((1, 97)));
        assert!(rustc_is_new_enough((1, 98)));
        assert!(rustc_version("cargo 1.98.0").is_none());
    }
}
