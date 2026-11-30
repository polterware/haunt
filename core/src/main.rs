//! The `polterware` binary: the CLI, `serve`, and `mcp`.

fn main() {
    std::process::exit(haunt_core::runtimes::cli::main());
}
