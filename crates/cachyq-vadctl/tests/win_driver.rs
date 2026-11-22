//! WIN-03's control-interface part against the installed driver. Runs only
//! on the test machine: `CACHYQ_TEST_DRIVER=1 cargo test -p cachyq-vadctl
//! -- --ignored --test-threads=1`. The control handle opens once, so these
//! never run side by side.
#![cfg(windows)]

use cachyq_vadctl::checks::{self, Report};

fn guard() {
    cachyq_vadctl::require_test_machine().expect("the test-machine guard");
}

#[test]
#[ignore = "needs the installed driver"]
fn win_03_the_control_interface_refuses_what_it_must() {
    guard();
    let mut report = Report::new();
    checks::control_interface(&mut report);
    assert_eq!(report.failed, 0, "{} control-interface checks failed", report.failed);
    assert!(report.passed > 40);
}

#[test]
#[ignore = "needs the installed driver"]
fn win_03_the_endpoint_limit_holds() {
    guard();
    let mut report = Report::new();
    checks::endpoint_limit(&mut report);
    assert_eq!(report.failed, 0);
}
