use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    version,
    about = "Compress a PNG image offline",
    after_help = "Examples:\n  pngmori input.png\n  pngmori input.png -o output.png\n  pngmori --in-place input.png"
)]
pub(crate) struct Args {
    /// PNG image to compress.
    #[arg(value_name = "INPUT")]
    pub(crate) input: PathBuf,

    /// New output path. Defaults to INPUT.min.png beside the original.
    #[arg(value_name = "OUTPUT", conflicts_with_all = ["output", "in_place"])]
    pub(crate) positional_output: Option<PathBuf>,

    /// Write to a new file at this path.
    #[arg(short, long, value_name = "OUTPUT", conflicts_with = "in_place")]
    pub(crate) output: Option<PathBuf>,

    /// Replace the input file if compression saves at least 10%.
    #[arg(short, long)]
    pub(crate) in_place: bool,
}
