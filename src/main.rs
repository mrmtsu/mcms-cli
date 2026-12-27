fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(mcms_cli::run_os(std::env::args_os().skip(1).collect()) as u8)
}
