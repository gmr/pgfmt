use std::fs;
use std::process::Command;

#[test]
fn missing_file_does_not_stop_the_run() {
    let dir = std::env::temp_dir().join(format!("pgfmt-cli-test-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let last = dir.join("last.sql");
    fs::write(&last, "select 1").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pgfmt"))
        .arg("-i")
        .arg(dir.join("missing.sql"))
        .arg(&last)
        .output()
        .unwrap();

    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("missing.sql"));
    assert_ne!(
        fs::read_to_string(&last).unwrap(),
        "select 1",
        "last.sql was not formatted"
    );
    fs::remove_dir_all(&dir).unwrap();
}
