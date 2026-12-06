use atto_integration::{plan_batches, Manifest};
use clap::{Parser, Subcommand};
use std::{fs, path::PathBuf, process::ExitCode};

#[derive(Debug, Parser)]
#[command(name = "atto-integration", version, about = "AttoLang trunk-based integration queue planner")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Validate a candidate manifest without changing remote refs.
    Validate { manifest: PathBuf },
    /// Print a deterministic dependency-respecting integration plan.
    Plan {
        manifest: PathBuf,
        #[arg(long, default_value_t = 5)]
        batch_size: usize,
    },
}

fn read_manifest(path: &PathBuf) -> Result<Manifest, String> {
    let contents = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&contents)
        .map_err(|error| format!("invalid JSON manifest {}: {error}", path.display()))
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    match cli.command {
        Command::Validate { manifest } => {
            let manifest = read_manifest(&manifest)?;
            manifest.validate().map_err(|error| error.to_string())?;
            println!("VALID: {} candidate(s) in batch {}", manifest.candidates.len(), manifest.batch_id);
        }
        Command::Plan { manifest, batch_size } => {
            let manifest = read_manifest(&manifest)?;
            let plan = plan_batches(&manifest, batch_size).map_err(|error| error.to_string())?;
            println!("Integration plan: {}", plan.batch_id);
            for (index, batch) in plan.batches.iter().enumerate() {
                println!("Batch {}:", index + 1);
                for id in batch {
                    println!("  - {id}");
                }
            }
            println!("Note: planning does not qualify or promote a candidate.");
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
