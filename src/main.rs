fn main() -> std::process::ExitCode {
    mcms_cli::run_os(std::env::args_os().skip(1).collect())
}
