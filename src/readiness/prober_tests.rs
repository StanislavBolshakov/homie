//! What the start of the process says about `readiness.insecureTLS`, and
//! how often: the announce of the configuration carries the warning once,
//! and the build of the prober says nothing.

use std::io::Write;
use std::sync::{Arc, Mutex, MutexGuard};

use tracing_subscriber::fmt::MakeWriter;

use super::Prober;
use crate::config::Config;
use crate::observability::log;
use crate::renderer::traefik::UNROUTED;

/// A configuration of a start with the check that verifies nothing.
const CONFIG: &str = "
clusterId: home-1
internalVip: 192.0.2.10
routes: { entryPoints: { internal: private, external: public } }
readiness: { resolver: '192.0.2.53:53', insecureTLS: true }
";

/// The text a subscriber of one closure wrote. Cloned into the subscriber.
#[derive(Clone)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Line<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        Line(self.0.lock().expect("the buffer of the test is free"))
    }
}

/// One write into [`Captured`]: the lock is held while the event writes.
struct Line<'a>(MutexGuard<'a, Vec<u8>>);

impl Write for Line<'_> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buffer);
        Ok(buffer.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What `event` says through a subscriber of its own. The subscriber is the
/// default of the thread for the duration of the closure: no global one is
/// installed, so this stands next to the test that installs one.
fn capture(event: impl FnOnce()) -> String {
    let captured = Captured(Arc::new(Mutex::new(Vec::new())));
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(captured.clone())
        .without_time()
        .finish();
    tracing::subscriber::with_default(subscriber, event);
    let written = captured.0.lock().expect("the buffer of the test is free");
    String::from_utf8_lossy(&written).into_owned()
}

#[test]
fn the_insecure_tls_warning_is_said_once_at_the_start() {
    let config: Config = serde_saphyr::from_str(CONFIG).expect("the configuration parses");
    let readiness = config.readiness.as_ref().expect("the check is configured");
    // The start announces the configuration: the warning is said there, once.
    let said = capture(|| log::announce(&config));
    assert_eq!(
        said.matches("readiness.insecureTLS is on").count(),
        1,
        "{said}"
    );
    // Building the prober adds nothing to what the start said.
    let said = capture(|| {
        Prober::new(readiness, UNROUTED).expect("the prober is built");
    });
    assert_eq!(
        said.matches("readiness.insecureTLS is on").count(),
        0,
        "{said}"
    );
}
