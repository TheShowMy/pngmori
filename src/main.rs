mod cli;
mod compress;
mod output;

use clap::Parser;
use cli::Args;
use compress::{Outcome, compress};
use output::Output;
use std::{error::Error, fs, process::ExitCode};

fn run(args: Args) -> Result<(), Box<dyn Error>> {
    let input = args.input;
    let output = if args.in_place {
        Output::in_place(input.clone()).map_err(|err| format!("{}: {err}", input.display()))?
    } else {
        let path = args
            .output
            .or(args.positional_output)
            .unwrap_or_else(|| input.with_extension("min.png"));
        Output::new_file(path)?
    };
    let data =
        fs::read(&input).map_err(|err| format!("could not read {}: {err}", input.display()))?;
    let outcome =
        compress(&data).map_err(|err| format!("could not compress {}: {err}", input.display()))?;
    let (result, description) = match &outcome {
        Outcome::Compressed(bytes, mode) => (bytes.as_slice(), (*mode).to_owned()),
        Outcome::Unchanged(reason) if args.in_place => {
            println!("Skipped {} ({reason})", input.display());
            return Ok(());
        }
        Outcome::Unchanged(reason) => (data.as_slice(), format!("original ({reason})")),
    };
    output
        .write(result)
        .map_err(|err| format!("could not write {}: {err}", output.path.display()))?;
    println!(
        "{} -> {} bytes ({:.1}% saved, {description})  {}",
        data.len(),
        result.len(),
        100. * (1. - result.len() as f64 / data.len() as f64),
        output.path.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("pngmori: {err}");
            ExitCode::FAILURE
        }
    }
}
