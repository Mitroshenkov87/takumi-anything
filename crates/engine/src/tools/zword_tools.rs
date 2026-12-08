//! Zword as a second native decompiler beside Ghidra.
//!
//! Ghidra stays the Deep-mode engine behind `native_function_pseudocode`. These tools call the
//! `zword` program for a fast one-function decompile and a whole-binary export. They run only in
//! Deep mode (they read the target). `engines_zword_show` and `engines_zword_build` do not.

use super::native_common::params_json;
use super::static_input::{self, builder};
use crate::tool::{Ctx, Effects, Requires, ToolOutput, ToolSpec, Toolset, empty_schema, parse_params, schema_of};
use craft_anything_engines::zword;
use craft_anything_evidence::{Authority, Confidence, Coverage, ErrorCode, Limitation, ToolError};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::ffi::OsString;
use std::time::Duration;

pub fn specs() -> Vec<ToolSpec> {
    vec![
        ToolSpec {
            id: "engines_zword_show",
            title: "Show the Zword engine",
            summary: "Report whether Zword is installed, the commit Takumi Anything builds, and the command that starts zword-mcp on the same analysis store. Nothing is downloaded.",
            beginner: "Says if the fast decompiler is installed, and which version this app builds.",
            toolset: Toolset::Setup,
            effects: Effects::READ_ONLY,
            requires: Requires::Nothing,
            input_schema: empty_schema,
            run: engines_zword_show,
        },
        ToolSpec {
            id: "engines_zword_build",
            title: "Build the pinned Zword",
            summary: "Download the pinned Zword commit and build zword and zword-mcp into Takumi Anything's engine store. Needs git, cargo and Rust 1.98 or newer, and network access. Does not read a target.",
            beginner: "Builds the fast decompiler from its pinned source into this app's own folder.",
            toolset: Toolset::Setup,
            effects: Effects::ACCESSES_NETWORK.union(Effects::WRITES_FILESYSTEM).union(Effects::LAUNCHES_PROCESS),
            requires: Requires::Nothing,
            input_schema: empty_schema,
            run: engines_zword_build,
        },
        ToolSpec {
            id: "native_zword_decompile",
            title: "Decompile with Zword",
            summary: "Decompile one function of a native program with Zword (`zword decompile --text`). The file is an absolute path or the active target. The selector is a function name or an 0x address. Pseudocode is paged by lines. Ghidra is unchanged.",
            beginner: "Shows what one function does, using the fast decompiler.",
            toolset: Toolset::Native,
            effects: Effects::NATIVE_EVIDENCE,
            requires: Requires::Engine(zword::ID),
            input_schema: schema_of::<DecompileParams>,
            run: native_zword_decompile,
        },
        ToolSpec {
            id: "native_zword_find",
            title: "Find a function with Zword",
            summary: "Ask Zword where a function name is in a native program (`zword find-function`). The file is an absolute path or the active target. Returns Zword's own answer, paged by lines.",
            beginner: "Finds a function by name with the fast decompiler.",
            toolset: Toolset::Native,
            effects: Effects::NATIVE_EVIDENCE,
            requires: Requires::Engine(zword::ID),
            input_schema: schema_of::<FindParams>,
            run: native_zword_find,
        },
        ToolSpec {
            id: "native_zword_sweep",
            title: "Decompile a whole program with Zword",
            summary: "Decompile every function in a native program with Zword (`zword sweep-export`) and write the table into Takumi Anything's engine store. The file is an absolute path or the active target. Workers is 1 to 8. Returns the path and a page of the table, not the whole file.",
            beginner: "Decompiles every function in a program and saves the table.",
            toolset: Toolset::Native,
            effects: Effects::NATIVE_EVIDENCE.union(Effects::WRITES_FILESYSTEM),
            requires: Requires::Engine(zword::ID),
            input_schema: schema_of::<SweepParams>,
            run: native_zword_sweep,
        },
    ]
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DecompileParams {
    /// Function name or 0x address.
    pub selector: String,
    /// Absolute path; the active target when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// First line of the pseudocode page.
    #[serde(default)]
    pub offset: usize,
    /// Lines per page (1–20000, default 2000).
    #[serde(default = "page")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FindParams {
    /// Function name, or a fragment Zword's finder accepts.
    pub name: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "page")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SweepParams {
    #[serde(default)]
    pub path: Option<String>,
    /// Parallel workers inside Zword (1–8, default 1).
    #[serde(default = "one_worker")]
    pub workers: u32,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "page")]
    pub limit: usize,
}

fn page() -> usize {
    2000
}

fn one_worker() -> u32 {
    1
}

fn engines_zword_show(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let _: Empty = parse_params(params)?;
    let store = ctx.session.settings.engine_store_dir();
    let path = ctx.session.settings.engine_path(zword::ID);
    let mcp = path.as_ref().map(|p| zword::mcp_beside(p)).filter(|p| p.is_file());
    Ok(ToolOutput::Value(json!({
        "engine": zword::ID,
        "name": zword::NAME,
        "installed": path.is_some(),
        "path": path,
        "mcp": mcp,
        "repository": zword::REPO,
        "commit": zword::COMMIT,
        "license": zword::LICENSE,
        "rustc": format!("{}.{}", zword::RUSTC_MAJOR, zword::RUSTC_MINOR),
        "analysis_store": zword::analysis_store(&store),
        "mcp_args": path.as_ref().map(|p| zword::mcp_args(&zword::mcp_beside(p), &zword::analysis_store(&store))),
    })))
}

fn engines_zword_build(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let _: Empty = parse_params(params)?;
    ctx.report(None, format!("Building Zword {} from {}", &zword::COMMIT[..12], zword::REPO));
    let store = ctx.session.settings.engine_store_dir();
    let bin = zword::build(&store, &ctx.cancel)?;
    Ok(ToolOutput::Value(json!({
        "path": bin,
        "mcp": zword::mcp_beside(&bin),
        "commit": zword::COMMIT,
        "repository": zword::REPO,
    })))
}

fn native_zword_decompile(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: DecompileParams = parse_params(params)?;
    let (file, subject) = input(ctx, p.path.as_deref())?;
    let store = prepare_store(ctx)?;
    let args = zword::decompile_args(&store, &file, &p.selector)?;
    let text = invoke(ctx, &args, Duration::from_secs(180))?;
    page_text(
        ctx,
        PageSpec {
            op: "native_zword_decompile",
            subject,
            params: params_json(&p),
            args: &args,
            text: &text,
            offset: p.offset,
            limit: p.limit,
            headline: format!("Zword decompiled {}", p.selector),
            extra: None,
        },
    )
}

fn native_zword_find(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: FindParams = parse_params(params)?;
    let (file, subject) = input(ctx, p.path.as_deref())?;
    let store = prepare_store(ctx)?;
    let args = zword::find_args(&store, &file, &p.name)?;
    let text = invoke(ctx, &args, Duration::from_secs(180))?;
    page_text(
        ctx,
        PageSpec {
            op: "native_zword_find",
            subject,
            params: params_json(&p),
            args: &args,
            text: &text,
            offset: p.offset,
            limit: p.limit,
            headline: format!("Zword looked up {}", p.name),
            extra: None,
        },
    )
}

fn native_zword_sweep(ctx: &mut Ctx<'_>, params: Value) -> Result<ToolOutput, ToolError> {
    let p: SweepParams = parse_params(params)?;
    let (file, subject) = input(ctx, p.path.as_deref())?;
    let store = prepare_store(ctx)?;
    let output = zword::sweep_output(&ctx.session.settings.engine_store_dir(), &file);
    if let Some(parent) = output.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ToolError::new(ErrorCode::FileError, format!("Couldn't create {}: {e}", parent.display())))?;
    }
    let args = zword::sweep_args(&store, &file, &output, p.workers)?;
    ctx.report(None, "Zword is decompiling every function");
    let _log = invoke(ctx, &args, Duration::from_secs(20 * 60))?;
    let text = std::fs::read_to_string(&output).unwrap_or_default();
    page_text(
        ctx,
        PageSpec {
            op: "native_zword_sweep",
            subject,
            params: params_json(&p),
            args: &args,
            text: &text,
            offset: p.offset,
            limit: p.limit,
            headline: "Zword decompiled the whole program".to_string(),
            extra: Some(json!({"export_path": output})),
        },
    )
}

fn input(ctx: &Ctx<'_>, path: Option<&str>) -> Result<(std::path::PathBuf, craft_anything_evidence::Subject), ToolError> {
    let i = static_input::load(ctx, path, static_input::DEFAULT_MAX_BYTES)?;
    Ok((i.path, i.subject))
}

fn prepare_store(ctx: &Ctx<'_>) -> Result<std::path::PathBuf, ToolError> {
    let store = zword::analysis_store(&ctx.session.settings.engine_store_dir());
    std::fs::create_dir_all(&store).map_err(|e| ToolError::new(ErrorCode::FileError, format!("Couldn't create {}: {e}", store.display())))?;
    Ok(store)
}

fn invoke(ctx: &mut Ctx<'_>, args: &[OsString], timeout: Duration) -> Result<String, ToolError> {
    let exe = ctx.session.settings.engine_path(zword::ID).ok_or_else(|| {
        let (reason, remediation) = ctx.session.settings.engine_not_found(zword::ID);
        ToolError::new(ErrorCode::EngineMissing, reason).with_remediation(remediation)
    })?;
    ctx.report(None, format!("Running Zword {}", args.first().and_then(|a| a.to_str()).unwrap_or("")));
    zword::run(&exe, args, timeout, &ctx.cancel)
}

struct PageSpec<'a> {
    op: &'a str,
    subject: craft_anything_evidence::Subject,
    params: Value,
    args: &'a [OsString],
    text: &'a str,
    offset: usize,
    limit: usize,
    headline: String,
    extra: Option<Value>,
}

fn page_text(ctx: &Ctx<'_>, spec: PageSpec<'_>) -> Result<ToolOutput, ToolError> {
    let PageSpec { op, subject, params, args, text, offset, limit, headline, extra } = spec;
    let limit = limit.clamp(1, 20_000);
    let total = text.lines().count();
    let page: Vec<&str> = text.lines().skip(offset).take(limit).collect();
    let shown = page.join("\n");
    let mut result = json!({
        "engine": zword::ID,
        "commit": zword::COMMIT,
        "arguments": args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>(),
        "total_lines": total,
        "offset": offset,
        "limit": limit,
        "output": shown,
    });
    if let (Some(extra), Some(obj)) = (extra, result.as_object_mut()) {
        for (k, v) in extra.as_object().into_iter().flatten() {
            obj.insert(k.clone(), v.clone());
        }
    }
    let b = builder(ctx, op, subject, params)
        .result(result)
        .summary(format!("{headline}: {total} lines."))
        .confidence(Confidence::Observed)
        .authority(Authority::OutsideService)
        .limitations(vec![Limitation::new(
            "external_decompiler",
            "This is Zword's own text for the pinned commit. It is not Ghidra's output, and a later Zword commit is not used until the pin changes.",
        )])
        .coverage(Coverage::page(page.len() as u64, total as u64, offset as u64));
    Ok(ToolOutput::evidence(b.build()?))
}

/// Sweep writes beside the analysis store; the path stays under the engine store.
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn sweep_export_stays_in_the_engine_store() {
        let store = Path::new("/data/engines");
        let input = Path::new("/work/app.exe");
        let output = zword::sweep_output(store, input);
        assert!(output.starts_with(zword::root(store)));
        assert!(output.extension().is_some_and(|e| e == "tsv"));
        let _ = DecompileParams { selector: "main".into(), path: None, offset: 0, limit: page() };
    }
}
