//! The one crypto provider of the binary: `aws-lc-rs`. Its groups of key
//! exchange begin with the post-quantum one.

use std::sync::Arc;

use rustls::crypto::CryptoProvider;

/// The provider every TLS configuration of HOMIE is built with.
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}
