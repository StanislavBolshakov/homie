//! CoreDNS 1.15.0 with `tsig` and `dynupdate`, in a container of this
//! machine: the real server for the tests of its provider.
//!
//! It needs Docker and the image `coredns/coredns:1.15.0`, so the tests that
//! use it are not part of `cargo test`. They run on request:
//!
//! ```sh
//! cargo test --test coredns_update --test coredns_address -- --ignored
//! ```
//!
//! A test starts the server, and it is gone when the test ends, however it
//! ends: the container by `Drop`, and what it left on the disk with it.
//!
//! [`table_server`] is another server, of this process: it answers what it
//! is told and writes nothing, for what the provider must not send.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use base64::Engine;
use hickory_net::proto::op::{Message, OpCode, Query, ResponseCode, UpdateMessage};
use hickory_net::proto::rr::rdata::txt::TXT;
use hickory_net::proto::rr::{Name, RData, Record, RecordType};
use hickory_net::runtime::TokioRuntimeProvider;
use homie::config::CoreDnsConfig;
use homie::model::{Hostname, Owner};
use homie::planner::dns::{Decision, Observed};
use homie::providers::ProviderError;
use homie::providers::coredns::{CoreDns, exchange, message};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A public example of a key: 32 bytes, base64.
pub const SECRET: &str = "i9M+00yrECfVZG2qCjr4mPpaGim/Bq+IWMiNrLjUO4Y=";
/// The name of the key, as the server knows it.
pub const KEY: &str = "homie-key.example.com";
/// The zone the server holds.
pub const ZONE: &str = "example.com";
/// The internal VIP of the tests.
pub const VIP: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
/// Another address, for a replacement.
pub const OTHER: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 11);

/// The container of the server.
pub struct Server {
    name: String,
    address: SocketAddr,
    dir: PathBuf,
}

impl Server {
    /// A server whose key may write `A`, `AAAA` and `TXT`.
    pub fn start(tag: &str) -> Self {
        Self::start_with(tag, "A AAAA TXT")
    }

    /// A server whose key may write the record types of `allow`, and none
    /// other.
    pub fn start_with(tag: &str, allow: &str) -> Self {
        let dir = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(std::env::temp_dir, PathBuf::from)
            .join(format!("homie-coredns-container-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the directory of the server");
        std::fs::write(
            dir.join("Corefile"),
            format!(
                "{ZONE}:1053 {{\n    bind 0.0.0.0\n    errors\n    tsig {{\n        secret {KEY}. {SECRET}\n        require_opcode UPDATE\n    }}\n    dynupdate {{\n        file /etc/coredns/db.{ZONE}\n        allow {KEY}. * {allow}\n    }}\n}}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("db.{ZONE}")),
            format!(
                "$ORIGIN {ZONE}.\n@    60 IN SOA ns.{ZONE}. hostmaster.{ZONE}. 1 3600 600 86400 60\n@    60 IN NS ns.{ZONE}.\nseed 60 IN A 192.0.2.1\n"
            ),
        )
        .unwrap();
        let name = format!("homie-test-coredns-{tag}-{}", std::process::id());
        let output = Command::new("docker")
            .args([
                "run",
                "-d",
                "--rm",
                "--name",
                &name,
                "-p",
                "127.0.0.1::1053",
                "-v",
                &format!("{}:/etc/coredns:ro", dir.display()),
                "coredns/coredns:1.15.0",
                "-conf",
                "/etc/coredns/Corefile",
            ])
            .output()
            .expect("docker runs");
        assert!(
            output.status.success(),
            "docker run: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let port = Command::new("docker")
            .args(["port", &name, "1053/tcp"])
            .output()
            .expect("docker port");
        let address = String::from_utf8_lossy(&port.stdout).trim().to_owned();
        Self {
            name,
            address: address.parse().expect("the address of the server"),
            dir,
        }
    }

    /// Where the server listens.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// The configuration of a provider that speaks to `server` with the key
    /// of this one.
    fn config(&self, server: &str, timeout: u64) -> CoreDnsConfig {
        serde_saphyr::from_str(&format!(
            "server: '{server}'\nzones: [{ZONE}]\ntsig: {{ keyName: {KEY}, secretFile: '{}' }}\ntimeoutSeconds: {timeout}\n",
            self.dir.join("tsig.key").display()
        ))
        .unwrap()
    }

    /// A provider with the key of the server.
    pub fn provider(&self, timeout: u64) -> CoreDns {
        self.provider_with(timeout, SECRET)
    }

    /// A provider with another secret under the name of the key: what the
    /// server says to a key it does not know.
    pub fn provider_with(&self, timeout: u64, secret: &str) -> CoreDns {
        std::fs::write(self.dir.join("tsig.key"), secret).unwrap();
        CoreDns::new(&self.config(&self.address.to_string(), timeout), 300)
            .expect("the provider starts")
    }

    /// A provider with the key of the server, for a server that is not this
    /// one: a port nobody listens on, or one that never answers.
    pub fn provider_elsewhere(&self, server: SocketAddr, timeout: u64) -> CoreDns {
        std::fs::write(self.dir.join("tsig.key"), SECRET).unwrap();
        CoreDns::new(&self.config(&server.to_string(), timeout), 300).expect("the provider starts")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "-f", &self.name])
            .output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The owner of an Exposure of the tests.
pub fn owner(uid: &str) -> Owner {
    Owner {
        cluster: "home-1".to_owned(),
        namespace: "git".to_owned(),
        name: "git".to_owned(),
        uid: uid.to_owned(),
    }
}

/// A name in the zone of the server.
pub fn hostname(label: &str) -> Hostname {
    Hostname::parse(&format!("{label}.{ZONE}")).unwrap()
}

/// Waits until the server answers a query for its zone.
pub async fn until_up(server: &Server) {
    let runtime = TokioRuntimeProvider::default();
    let started = std::time::Instant::now();
    loop {
        let zone = Hostname::parse(ZONE).unwrap();
        let answer = exchange::ask(
            &runtime,
            server.address,
            Duration::from_secs(1),
            None,
            message::query(&zone, RecordType::SOA),
        )
        .await;
        if answer.is_ok() {
            return;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "CoreDNS did not come up"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// An UPDATE as an administrator would send it: any record the key may
/// write, and no marker.
pub async fn raw_update(server: &Server, records: Vec<Record>) {
    let runtime = TokioRuntimeProvider::default();
    let key = exchange::Key::new(
        KEY,
        base64::engine::general_purpose::STANDARD
            .decode(SECRET)
            .unwrap(),
    );
    let mut message = Message::query();
    message.metadata.op_code = OpCode::Update;
    message.add_zone(Query::query(
        Name::from_ascii(format!("{ZONE}.")).unwrap(),
        RecordType::SOA,
    ));
    for record in records {
        message.add_update(record);
    }
    let answer = exchange::ask(
        &runtime,
        server.address,
        Duration::from_secs(5),
        Some(&key),
        message,
    )
    .await
    .expect("the administrator is answered");
    exchange::applied(&answer).expect("the update is applied");
}

/// A record of the zone, with the TTL of the tests. Its type is the one its
/// data says: `record_type` says the same, or the call is wrong.
pub fn record(name: &str, record_type: RecordType, data: RData) -> Record {
    let record = Record::from_rdata(
        Name::from_ascii(format!("{name}.{ZONE}.")).unwrap(),
        300,
        data,
    );
    assert_eq!(
        record.record_type(),
        record_type,
        "the type of the record is the one of its data"
    );
    record
}

/// A `TXT` record of the zone.
pub fn txt(name: &str, text: &str) -> Record {
    record(
        name,
        RecordType::TXT,
        RData::TXT(TXT::try_new([text.as_bytes()].into_iter()).unwrap()),
    )
}

/// What the provider sees at the name.
pub async fn records_at(provider: &CoreDns, name: &str) -> Observed {
    provider
        .observe(&hostname(name))
        .await
        .expect("the name is read")
}

/// Reconciles one name for an IPv4 address, as the controller does.
pub async fn reconcile(
    provider: &CoreDns,
    name: &str,
    uid: &str,
    desired: Option<Ipv4Addr>,
) -> Result<(Decision, bool), ProviderError> {
    provider
        .reconcile(
            &owner(uid),
            &hostname(name),
            desired
                .map(|address| vec![std::net::IpAddr::V4(address)])
                .as_deref(),
        )
        .await
}

/// The server of the table: where it listens, and what came to it.
pub struct Table {
    /// Where it listens.
    pub address: SocketAddr,
    /// How many UPDATEs it was sent.
    pub updates: Arc<AtomicUsize>,
}

/// Starts a server of this process that answers a query with the records of
/// `table` of that name and type. It writes nothing: an UPDATE is counted
/// and answered without a signature, which the provider refuses to read.
pub async fn table_server(table: Vec<Record>) -> Table {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .await
        .expect("the server listens");
    let address = listener.local_addr().expect("its address");
    let table = Arc::new(table);
    let updates = Arc::new(AtomicUsize::new(0));
    let (records, count) = (Arc::clone(&table), Arc::clone(&updates));
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let (records, count) = (Arc::clone(&records), Arc::clone(&count));
            tokio::spawn(async move {
                let _ = answer(&mut stream, &records, &count).await;
            });
        }
    });
    Table { address, updates }
}

/// One message in, its answer out.
async fn answer(stream: &mut TcpStream, table: &[Record], updates: &AtomicUsize) -> Result<(), ()> {
    let mut length = [0u8; 2];
    stream.read_exact(&mut length).await.map_err(|_| ())?;
    let mut bytes = vec![0u8; u16::from_be_bytes(length).into()];
    stream.read_exact(&mut bytes).await.map_err(|_| ())?;
    let Ok(request) = Message::from_vec(&bytes) else {
        return Ok(());
    };
    let update = request.metadata.op_code == OpCode::Update;
    let mut response = Message::response(request.metadata.id, request.metadata.op_code);
    response.metadata.response_code = ResponseCode::NoError;
    for query in &request.queries {
        response.add_query(query.clone());
        if !update {
            response.add_answers(
                table
                    .iter()
                    .filter(|record| {
                        record.name == *query.name() && record.record_type() == query.query_type()
                    })
                    .cloned(),
            );
        }
    }
    if update {
        updates.fetch_add(1, Ordering::SeqCst);
    }
    let out = response.to_vec().map_err(|_| ())?;
    stream
        .write_all(&(out.len() as u16).to_be_bytes())
        .await
        .map_err(|_| ())?;
    stream.write_all(&out).await.map_err(|_| ())?;
    stream.shutdown().await.map_err(|_| ())
}
