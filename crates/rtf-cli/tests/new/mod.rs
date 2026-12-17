use assert_cmd::cargo::cargo_bin_cmd;
use assert_fs::{TempDir, prelude::*};
use predicates::{path::is_file, str::contains};
use simple_test_case::test_case;

const TEST_PLAN_NAME: &str = "rtf-new-test-plan";

#[test]
fn creates_a_directory_with_the_test_plan_files() {
    let tmp = TempDir::new().unwrap();

    cargo_bin_cmd!("rtf")
        .current_dir(tmp.path())
        .args(["new", TEST_PLAN_NAME])
        .assert()
        .success();

    for file in [
        "test-plan.yaml",
        "environment.yaml",
        "scenario.yaml",
        "data/compose.yaml",
    ] {
        tmp.child(TEST_PLAN_NAME).child(file).assert(is_file());
    }
}

#[test_case(&[]; "docker compose")]
#[test_case(&["--k8s"]; "k8s")]
#[test]
fn generated_test_plan_passes_template_check(flags: &[&str]) {
    let tmp = TempDir::new().unwrap();

    cargo_bin_cmd!("rtf")
        .current_dir(tmp.path())
        .args(["new", TEST_PLAN_NAME])
        .args(flags)
        .assert()
        .success();

    cargo_bin_cmd!("rtf")
        .current_dir(tmp.path())
        .args([
            "template",
            &format!("{TEST_PLAN_NAME}/test-plan.yaml"),
            "--check",
        ])
        .assert()
        .success();
}

#[test]
fn fails_without_modifying_a_non_empty_directory() {
    let tmp = TempDir::new().unwrap();
    tmp.child(format!("{TEST_PLAN_NAME}/existing.txt"))
        .write_str("keep me!")
        .unwrap();

    cargo_bin_cmd!("rtf")
        .current_dir(tmp.path())
        .args(["new", TEST_PLAN_NAME])
        .assert()
        .failure()
        .stderr(contains("already exists and is not empty"));

    tmp.child(format!("{TEST_PLAN_NAME}/existing.txt"))
        .assert("keep me!");
}

#[test]
fn a_name_with_a_path_creates_the_nested_directory() {
    let tmp = TempDir::new().unwrap();

    cargo_bin_cmd!("rtf")
        .current_dir(tmp.path())
        .args(["new", &format!("nested/{TEST_PLAN_NAME}")])
        .assert()
        .success();

    tmp.child(format!("nested/{TEST_PLAN_NAME}/test-plan.yaml"))
        .assert(is_file());
}

#[test]
fn outdir_sets_the_directory_independently_of_the_name() {
    let tmp = TempDir::new().unwrap();

    cargo_bin_cmd!("rtf")
        .current_dir(tmp.path())
        .args(["new", TEST_PLAN_NAME, "--outdir", "nested/plan"])
        .assert()
        .success();

    tmp.child("nested/plan/test-plan.yaml")
        .assert(contains(format!("name: {TEST_PLAN_NAME}")));
}
