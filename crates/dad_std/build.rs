//! شرط واحد اسمه `web` بدل تكرار «الميزة أو الهدف» في كل مكان.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(web)");
    let wasm = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "wasm32");
    if wasm || std::env::var_os("CARGO_FEATURE_WEB").is_some() {
        println!("cargo::rustc-cfg=web");
    }
}
