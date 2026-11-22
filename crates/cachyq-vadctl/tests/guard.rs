//! The guard itself, on any platform.

#[test]
fn a_run_without_the_test_machine_variable_stops_at_once() {
    // Only this test touches the variable.
    std::env::remove_var("CACHYQ_TEST_DRIVER");
    assert!(cachyq_vadctl::require_test_machine().is_err());
    std::env::set_var("CACHYQ_TEST_DRIVER", "0");
    assert!(cachyq_vadctl::require_test_machine().is_err());
    std::env::set_var("CACHYQ_TEST_DRIVER", "1");
    assert!(cachyq_vadctl::require_test_machine().is_ok());
    std::env::remove_var("CACHYQ_TEST_DRIVER");
}
