fn main() {
    println!("cargo:rerun-if-changed=src/macos_socket.c");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        cc::Build::new()
            .file("src/macos_socket.c")
            .compile("runtree_socket");
    }
}
