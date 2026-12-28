use std::{
    env, io,
    path::{Path, PathBuf},
    process::Command,
};

fn dashboard(out: &Path) -> io::Result<PathBuf> {
    println!("cargo:rerun-if-env-changed=HERDRD_DASHBOARD_DIR");
    if let Some(dir) = env::var_os("HERDRD_DASHBOARD_DIR") {
        let site = PathBuf::from(dir);
        println!("cargo:rerun-if-changed={}", site.display());
        return Ok(site);
    }
    println!("cargo:rerun-if-changed=nsh.json");
    println!("cargo:rerun-if-changed=web");
    println!("cargo:rerun-if-changed=ext/herdr-browser/src");
    println!("cargo:rerun-if-changed=ext/herdr-browser/Cargo.toml");
    let status = Command::new("nsh")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_BUILD_TARGET")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("TARGET_CC")
        .args(["package", "--target", "web", "--out"])
        .arg(out)
        .status()
        .expect("install Native Shell (https://nsh.dev/docs/installation/) to build herdrd");
    assert!(
        status.success(),
        "failed to package the Native Shell dashboard"
    );
    Ok(out.join("herdrd"))
}

fn main() -> io::Result<()> {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let site = dashboard(&out)?;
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
