fn main() -> std::process::ExitCode {
    rdgen::cli(std::env::args_os().skip(1).collect())
}
