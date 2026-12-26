//! End-to-end CLI golden tests: full stdout for fixed inputs, preserved verbatim.
//!
//! Goldens live in `tests/golden/`. Regenerate after an intentional output change:
//!   UPDATE_GOLDEN=1 cargo test --test e2e_cli
//! then review the golden diff like any other code change.

use std::path::PathBuf;
use std::process::Command;

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

fn run_cli(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_ibrief"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run ibrief");
    assert!(
        out.status.success(),
        "ibrief {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("stdout is utf8")
}

fn check_golden(name: &str, args: &[&str]) {
    let actual = run_cli(args);
    let path = golden_path(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("missing golden {}: {e}", path.display()));
    assert_eq!(
        actual, expected,
        "stdout drifted from golden {name}; if intentional, regenerate with UPDATE_GOLDEN=1"
    );
}

fn check_error_golden(name: &str, args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_ibrief"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run ibrief");
    assert!(
        !out.status.success(),
        "ibrief {args:?} unexpectedly succeeded"
    );
    let exit_code = out
        .status
        .code()
        .expect("ibrief terminated without an exit code");
    let stderr = String::from_utf8(out.stderr).expect("stderr is utf8");
    let actual = format!("exit code: {exit_code}\nstderr:\n{stderr}");
    let path = golden_path(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("missing golden {}: {e}", path.display()));
    assert_eq!(
        actual, expected,
        "exit code/stderr drifted from golden {name}; if intentional, regenerate with UPDATE_GOLDEN=1"
    );
}

#[test]
fn golden_run_seed1() {
    check_golden("run-seed1.txt", &["run", "--seed", "1"]);
}

#[test]
fn golden_run_campaign_events() {
    check_golden(
        "run-campaign-events.txt",
        &["run", "--faults", "examples/campaign.faults", "--events"],
    );
}

#[test]
fn golden_run_no_faults() {
    check_golden("run-no-faults.txt", &["run", "--seed", "1", "--no-faults"]);
}

#[test]
fn golden_gen_seed7() {
    check_golden("gen-seed7.txt", &["gen", "--seed", "7", "--intensity", "2"]);
}

#[test]
fn golden_error_unknown_option() {
    check_error_golden("error-unknown-option.txt", &["run", "--unknown-option"]);
}

#[test]
fn golden_error_bad_seed() {
    check_error_golden("error-bad-seed.txt", &["run", "--seed", "not-a-number"]);
}

#[test]
fn golden_error_missing_faults_file() {
    check_error_golden(
        "error-missing-faults-file.txt",
        &["run", "--faults", "tests/golden/missing-faults-file.faults"],
    );
}

#[test]
fn out_option_preserves_stdout_exactly() {
    let dir = std::env::temp_dir().join(format!("ibrief-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("capture.txt");
    let stdout = run_cli(&["run", "--seed", "1", "--out", file.to_str().unwrap()]);
    let captured = std::fs::read_to_string(&file).unwrap();
    assert_eq!(captured, stdout, "--out file must equal stdout byte for byte");
    let golden = std::fs::read_to_string(golden_path("run-seed1.txt")).unwrap();
    assert_eq!(captured, golden);
    let _ = std::fs::remove_dir_all(&dir);
}
