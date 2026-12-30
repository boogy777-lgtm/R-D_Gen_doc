//! Test-only process for isolated fault injection and reproducible document fixtures.
fn main() -> std::process::ExitCode {
    let (code, response) = rdgen_engine::probe(std::env::args_os());
    println!("{response}");
    code.into()
}
