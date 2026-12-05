//! Prints what the generated parsers do.  Every case must print the same.

use winnow_args::{Args, Occurrence, Subcommand, ValueEnum};

#[derive(derive_under_test::ValueEnum, Debug, Clone, Copy)]
#[arg(rename_all = "kebab-case")]
enum Color {
    Auto,
    AlwaysOn,
}

#[derive(derive_under_test::Occurrence, Debug)]
enum Item {
    #[arg(short = 'o', long = "output")]
    Output(String),
    #[arg(unknown)]
    Unknown(String),
    #[arg(positional)]
    Input(String),
}

#[derive(derive_under_test::Args, Debug)]
#[arg(long_only)]
struct Linker {
    #[arg(sequence, unknown)]
    options: Vec<Item>,
}

#[derive(derive_under_test::Args, Debug)]
struct Run {
    #[arg(positional)]
    task: Option<String>,
    #[arg(long)]
    force: bool,
}

#[derive(derive_under_test::Subcommand, Debug)]
enum Command {
    Run(Run),
    Check,
}

#[derive(derive_under_test::Args, Debug)]
struct Cli {
    /// Says more.
    #[arg(short, long)]
    verbose: bool,
    #[arg(long)]
    jobs: u32,
    #[arg(long)]
    color: Option<Color>,
    #[arg(long, delimiter = ',')]
    tags: Vec<String>,
    #[arg(subcommand)]
    command: Option<Command>,
}

fn main() {
    for args in [
        &["-v", "--jobs", "4", "--color", "always-on", "--tags", "a,b", "run", "x", "--force"][..],
        &["--jobs", "1", "check"],
        &["--jobs", "many"],
        &["--jobs", "1", "--color", "pink"],
        &["--colour"],
        &[],
    ] {
        println!("{:?}", Cli::parse_from(args.iter().copied()).map_err(|e| e.to_string()));
    }
    let linker = ["-o", "out.so", "--plugin-opt", "pass", "in.o"];
    println!("{:?}", Linker::parse_from(linker).map_err(|e| e.to_string()));
}
