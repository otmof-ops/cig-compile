// SPDX-FileCopyrightText: 2026 Jay Taylor (https://github.com/otmof-ops/cig-compile)
// SPDX-License-Identifier: FSL-1.1-ALv2
//! `volumes <script> <profile>`: how often each loop of a script turns
//! in a run, as the rule of `cig-cherry --auto` reads it from a kept
//! profile. The measuring kit's instrument for holding those volumes
//! to exact counts (`docs/research/data/plan-costs`).
//!
//! The script is lowered as `cig run` lowers it, and the profile is
//! the bytes a compiler is handed. One row a function's own code and
//! one a loop, tab-separated: the function's index, the loop's first
//! pc and the pc after its last (`-` twice for the function's own
//! code), the turns a run (`-` where no sample fell), the same as the
//! greatest single `steps` gives them, the `steps` instructions of
//! the loop's own, each as `pc:steps`, and the pcs of those every
//! turn runs.

use std::process::ExitCode;

use cig_codegen::Profile;
use cigscript::cig_bytecode as bc;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [script, profile] = args.as_slice() else {
        eprintln!("usage: volumes <script> <profile>");
        return ExitCode::from(2);
    };
    match rows(script, profile) {
        Ok(rows) => {
            print!("{rows}");
            ExitCode::SUCCESS
        }
        Err(what) => {
            eprintln!("volumes: {what}");
            ExitCode::from(3)
        }
    }
}

fn rows(script: &str, profile: &str) -> Result<String, String> {
    let text = std::fs::read_to_string(script).map_err(|e| format!("{script}: {e}"))?;
    let bytes = std::fs::read(profile).map_err(|e| format!("{profile}: {e}"))?;
    let profile = Profile::from_bytes(&bytes).map_err(|e| format!("{profile}: {e}"))?;
    let program = cigscript::syntax::parse(&text).map_err(|d| d.message)?;
    if let Some(d) = cigscript::check::check(&program, &[]).errors.first() {
        return Err(d.message.clone());
    }
    let level = cigscript::lower::DEFAULT_LEVEL;
    let lowered = cigscript::lower::lowered_with_cir(&program, "", level).map_err(|s| s.what)?;
    if bc::module_hash(&lowered.bytes) != Some(profile.module) {
        return Err("the profile is of another module".to_string());
    }
    let module = bc::parse_module(&lowered.bytes).map_err(|e| e.to_string())?;
    let mut out = String::new();
    for row in cig_codegen::volumes(&module, &profile) {
        let (start, end) = match row.span {
            Some((start, end)) => (start.to_string(), end.to_string()),
            None => ("-".to_string(), "-".to_string()),
        };
        let said = |t: Option<u64>| t.map_or_else(|| "-".to_string(), |t| t.to_string());
        let (turns, greatest) = (said(row.turns), said(row.greatest));
        let every: Vec<String> = row.every.iter().map(u32::to_string).collect();
        let steps: Vec<String> = row
            .steps
            .iter()
            .map(|(pc, n)| format!("{pc}:{n}"))
            .collect();
        out.push_str(&format!(
            "{}\t{start}\t{end}\t{turns}\t{greatest}\t{}\t{}\n",
            row.func,
            steps.join(","),
            every.join(",")
        ));
    }
    Ok(out)
}
