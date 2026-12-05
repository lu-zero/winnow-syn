/// A command.
#[derive(derive_under_test::Args)]
pub struct Cli@ {
    /// Says more.
    #[arg(short, long)]
    verbose: bool,
    #[arg(long, default = "auto")]
    color: String,
    /// Where to write.
    #[arg(short = 'o', long = "output")]
    output: Option<String>,
    files: Vec<String>,
}

#[derive(Clone, Copy, derive_under_test::ValueEnum)]
pub enum Mode@ {
    Fast,
    #[arg(name = "slow-mode")]
    Slow,
}
