fn main() -> std::process::ExitCode {
    std::process::ExitCode::from(mcms_cli::run(std::env::args().skip(1).collect()) as u8)
}
