fn main() {
    println!(
        "hello from Rust | platform={} | arch={}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
}
