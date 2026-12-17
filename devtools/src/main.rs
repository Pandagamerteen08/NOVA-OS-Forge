//! Host CLI for NOVA native format packing, signing and verification.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = nova_devtools::run(&args) {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}
