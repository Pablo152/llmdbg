//! `ldbd`: the llmdbg session daemon, started by `ldb`. See `docs/cli.md`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(ldb_session::daemon::main(args));
}
