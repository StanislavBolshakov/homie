use crate::config::{Format, Level, LogConfig};
use tracing::level_filters::LevelFilter;

#[test]
fn the_defaults_are_info_and_text() {
    assert_eq!(
        LogConfig::default(),
        LogConfig {
            level: Level::Info,
            format: Format::Text
        }
    );
    assert_eq!(
        serde_saphyr::from_str::<LogConfig>("{}").unwrap(),
        LogConfig::default()
    );
    let config: LogConfig = serde_saphyr::from_str("{ level: warn, format: json }").unwrap();
    assert_eq!(config.level, Level::Warn);
    assert_eq!(config.format, Format::Json);
}

#[test]
fn every_level_maps_to_the_filter_of_tracing() {
    assert_eq!(Level::Error.filter(), LevelFilter::ERROR);
    assert_eq!(Level::Warn.filter(), LevelFilter::WARN);
    assert_eq!(Level::Info.filter(), LevelFilter::INFO);
    assert_eq!(Level::Debug.filter(), LevelFilter::DEBUG);
    assert_eq!(Level::Trace.filter(), LevelFilter::TRACE);
}

#[test]
fn a_level_that_does_not_exist_is_refused() {
    assert!(serde_saphyr::from_str::<LogConfig>("level: verbose").is_err());
    assert!(serde_saphyr::from_str::<LogConfig>("format: syslog").is_err());
}
