//! The one provider of the binary, as every builder of TLS sees it.

use crate::crypto;
use crate::readiness::tls::client_config;

#[test]
fn the_provider_is_handed_out_to_threads_at_once() {
    // Nothing is installed globally: a call hands out a provider of its own,
    // and the check, the router client and the API client can build their
    // TLS at the same moment without racing on one.
    let threads: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                let provider = crypto::provider();
                let config = client_config(rustls::RootCertStore::empty());
                (provider, config)
            })
        })
        .collect();
    for thread in threads {
        thread.join().expect("a thread of the test");
    }
}
