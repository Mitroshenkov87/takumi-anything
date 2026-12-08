fn main() {
    // FreeBSD's Rust target reports this ABI. Declaring it keeps `cfg(target_abi = "pauthtest")`
    // a checked condition instead of an unexpected one.
    println!(r#"cargo::rustc-check-cfg=cfg(target_abi, values("pauthtest"))"#);
}
