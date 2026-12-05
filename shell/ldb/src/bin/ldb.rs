//! `ldb`: the client of the llmdbg debugger. See `docs/cli.md`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ldb_session::client::main(args));
}
