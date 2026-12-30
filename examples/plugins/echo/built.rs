/// A program of the example plug-in's package, built by the test that runs it (`include!`d by the tests of two crates).
fn built(program: &str) -> std::path::PathBuf {
    let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap();
    let built = std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args(["build", "-p", "ft-plugin-echo", "--bin", program, "--target-dir", "target/plugins", "--message-format", "json-render-diagnostics"])
        .current_dir(workspace)
        .stderr(std::process::Stdio::inherit())
        .output()
        .expect("cargo runs");
    assert!(built.status.success(), "the example plug-in builds");
    // Where cargo says it is, which a target chosen in its settings changes.
    let said = String::from_utf8(built.stdout).unwrap();
    let exe = said.lines().filter_map(|l| l.split_once(r#""executable":""#)?.1.split_once('"')).map(|(exe, _)| exe.replace(r"\\", r"\")).next_back();
    exe.expect("cargo names the program").into()
}
