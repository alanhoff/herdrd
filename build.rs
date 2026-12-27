use std::{env, io, path::PathBuf, process::Command};

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=nsh.json");
    println!("cargo:rerun-if-changed=web");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new("nsh")
        .args(["package", "--target", "web", "--out"])
        .arg(&out)
        .status()
        .expect("install Native Shell (https://nsh.dev/docs/installation/) to build herdrd");
    let site = out.join("herdrd");
    assert!(
        status.success() && site.join("index.html").is_file(),
        "failed to package the Native Shell dashboard"
    );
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
