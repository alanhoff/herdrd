use std::{env, io, path::PathBuf, process::Command};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=nsh.json");
    println!("cargo:rerun-if-changed=web");
    println!("cargo:rerun-if-changed=ext/herdr-browser/src");
    println!("cargo:rerun-if-changed=ext/herdr-browser/Cargo.toml");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new("nsh")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("TARGET_CC")
        .args(["package", "--target", "web", "--out"])
        .arg(&out)
        .status()
        .expect("install Native Shell (https://nsh.dev/docs/installation/) to build herdrd");
    let site = out.join("herdrd");
    assert!(
        status.success() && site.join("index.html").is_file(),
        "failed to package the Native Shell dashboard"
    );
    let index = site.join("index.html");
    let html = std::fs::read_to_string(&index)?;
    std::fs::write(index, html.replace(", maximum-scale=1", ""))?;
    static_files::resource::generate_resources_mapping(
        site,
        Some(|path| {
            !matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("gz" | "br")
            )
        }),
        out.join("dashboard.rs"),
    )
}
