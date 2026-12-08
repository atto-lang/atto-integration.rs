use atto_integration_core::ChangeCandidate;
use std::{env, fs, process::ExitCode};
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("plan") => {
            let p = args
                .next()
                .ok_or("usage: atto-integration plan <candidates.json>")?;
            let input = fs::read_to_string(p)?;
            let cs: Vec<ChangeCandidate> = serde_json::from_str(&input)?;
            let batches = integration_engine::plan(&cs)?;
            println!("{}",serde_json::to_string_pretty(&batches.iter().map(|b|serde_json::json!({"index":b.index,"candidate_ids":b.candidate_ids,"touched_paths":b.touched_paths})).collect::<Vec<_>>())?);
        }
        Some("validate-candidates") => {
            let p = args
                .next()
                .ok_or("usage: atto-integration validate-candidates <candidates.json>")?;
            let input = fs::read_to_string(p)?;
            let cs: Vec<ChangeCandidate> = serde_json::from_str(&input)?;
            for c in &cs {
                c.validate()?;
            }
            println!("validated {} candidates", cs.len());
        }
        _ => return Err("usage: atto-integration <plan|validate-candidates> <json-file>".into()),
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("atto-integration: {e}");
            ExitCode::FAILURE
        }
    }
}
