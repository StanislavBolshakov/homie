//! The process: the arguments, the configuration file, the cluster, the
//! controller.

use std::process::ExitCode;

use homie::api::crd_json;
use homie::config::load;

/// The worker threads of the runtime.
const WORKER_THREADS: usize = 2;

const USAGE: &str = "usage: homie --config <file>\n       homie crd           print the CRD of the Exposure, as JSON";

fn main() -> ExitCode {
    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    if arguments.as_slice() == ["crd"] {
        return match crd_json() {
            Ok(crd) => {
                println!("{crd}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("homie: the CRD cannot be written: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(path) = load::path(arguments.into_iter()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    // The configuration is read before anything touches the network, and a
    // contradictory one stops the process here.
    let config = match load::load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("homie: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The logs come next: what follows is said through them.
    if let Err(error) = homie::observability::log::init(&config.log) {
        eprintln!("homie: {error}");
        return ExitCode::FAILURE;
    }
    homie::observability::log::announce(&config);
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(WORKER_THREADS)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("homie: the runtime cannot start: {error}");
            return ExitCode::FAILURE;
        }
    };
    runtime.block_on(serve(config))
}

async fn serve(config: homie::config::Config) -> ExitCode {
    let kube = match kube::Config::infer().await {
        Ok(kube) => kube,
        Err(error) => {
            eprintln!("homie: the cluster cannot be found: {error}");
            return ExitCode::FAILURE;
        }
    };
    let client = match kube::Client::try_from(kube) {
        Ok(client) => client,
        Err(error) => {
            eprintln!("homie: the client cannot be built: {error}");
            return ExitCode::FAILURE;
        }
    };
    match homie::controller::run(config, client).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("homie: {error}");
            ExitCode::FAILURE
        }
    }
}
