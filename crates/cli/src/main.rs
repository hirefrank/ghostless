fn main() {
    let code = ghostless_cmd::run(std::env::args_os());
    std::process::exit(code);
}
