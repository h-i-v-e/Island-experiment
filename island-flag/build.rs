fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // A host may link the packaged dylib as well as open it by filename.
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libmotu_flag.dylib");
    }
}
