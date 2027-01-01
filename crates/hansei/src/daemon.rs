use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

use hansei_rpc::{Error as RpcError, Server, socket_path};
use hansei_service::{Api, Service};
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;

use crate::Result;
use crate::args::{Accepts, Args};
use crate::connect::{load_config, options};

const IDLE_CHECK: Duration = Duration::from_secs(30);

/// Why the daemon ends.
enum End {
    Signal,
    Server(std::result::Result<(), RpcError>),
}

/// Serves until it is stopped, or after `--idle` without clients and running tasks.
pub fn run(args: &[String]) -> Result {
    let accepts = Accepts {
        switches: &[],
        options: &["idle", "socket"],
    };
    let args = Args::parse(args, &accepts)?;
    let idle = args.time("idle")?;
    let socket = match args.value("socket") {
        "" => socket_path(),
        path => path.into(),
    };

    let service = Service::open(load_config()?, options())?;
    let result = serve(&service, &socket, idle);
    service.close();
    result
}

fn serve(service: &Service, socket: &Path, idle: Option<Duration>) -> Result {
    let (sender, ends) = channel();
    let mut signals = Signals::new([SIGINT, SIGTERM])?;
    let stopped = sender.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            let _ = stopped.send(End::Signal);
        }
    });

    let server = Server::listen(Arc::new(service.clone()), socket)?;
    let serving = server.clone();
    thread::spawn(move || sender.send(End::Server(serving.serve())));
    loop {
        match ends.recv_timeout(IDLE_CHECK) {
            Ok(End::Server(result)) => return Ok(result?),
            Ok(End::Signal) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                let is_idle = idle.is_some_and(|idle| server.idle() > idle);
                if is_idle && service.status()?.running == 0 {
                    break;
                }
            }
        }
    }
    server.close();
    Ok(())
}
