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

/// The groups of key exchange the provider offers, by name, in their order.
#[test]
fn the_key_exchange_begins_with_the_post_quantum_group() {
    let names: Vec<String> = crypto::provider()
        .kx_groups
        .iter()
        .map(|group| format!("{:?}", group.name()))
        .collect();
    assert_eq!(
        names,
        ["X25519MLKEM768", "secp384r1", "X25519", "secp256r1"].map(String::from)
    );
}
