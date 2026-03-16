use assert_cmd::Command;
use predicates::prelude::*; // Used for asserting on output

#[test]
fn help_works() {
    let mut cmd = Command::cargo_bin("watchdog").unwrap();
    cmd.arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage:"));
}
