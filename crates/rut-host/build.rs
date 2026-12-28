fn main() {
    println!(
        "cargo:rustc-env=RUT_HOST_TARGET={}",
        std::env::var("TARGET").unwrap()
    );
    println!("cargo:rerun-if-changed=build.rs");
}
