//! Verify release files without loading them as code.
#[path = "../src/quietshift/publisher.rs"]
mod publisher;
fn main() {
    let mut files = std::env::args_os().skip(1).peekable();
    if files.peek().is_none() {
        std::process::exit(2);
    }
    for name in files {
        let path = std::path::Path::new(&name);
        if !publisher::verify(path) {
            eprintln!("WinDeck project signature rejected on {}", path.display());
            std::process::exit(1);
        }
        println!("Verified WinDeck project signature on {}", path.display());
    }
}
