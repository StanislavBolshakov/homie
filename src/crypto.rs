//! The one crypto provider of the binary: `ring`. `rustls` deprecates
//! the constructor of this provider. The deprecation is allowed here
//! and nowhere else.

use std::sync::Arc;

use rustls::crypto::CryptoProvider;

/// The provider every TLS configuration of HOMIE is built with.
#[allow(deprecated)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}
