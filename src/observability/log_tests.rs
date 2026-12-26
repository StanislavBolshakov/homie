use crate::config::{Level, LogConfig};
use crate::observability::log;

fn config(level: Level) -> LogConfig {
    LogConfig {
        level,
        format: crate::config::Format::Text,
    }
}

#[test]
fn the_logs_are_installed_once() {
    // The only test that installs the subscriber: it is one per process.
    assert!(log::init(&config(Level::Warn)).is_ok());
    tracing::warn!("a warning of the tests");
    tracing::info!("not shown at the level of warning");
    let again = log::init(&config(Level::Warn)).expect_err("a subscriber is there");
    assert!(again.to_string().contains("cannot start"), "{again}");
}
