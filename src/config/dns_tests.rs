use crate::config::{DnsConfig, DnsError};

#[test]
fn the_default_is_five_minutes() {
    assert_eq!(
        serde_saphyr::from_str::<DnsConfig>("{}").unwrap(),
        DnsConfig { ttl_seconds: 300 }
    );
    assert_eq!(
        serde_saphyr::from_str::<DnsConfig>("ttlSeconds: 60")
            .unwrap()
            .ttl_seconds,
        60
    );
}

#[test]
fn a_record_that_never_expires_is_refused() {
    assert!(matches!(
        DnsConfig { ttl_seconds: 0 }.validate(),
        Err(DnsError::ZeroTtl)
    ));
    DnsConfig { ttl_seconds: 1 }.validate().expect("valid");
    assert!(DnsConfig::default().validate().is_ok());
}
