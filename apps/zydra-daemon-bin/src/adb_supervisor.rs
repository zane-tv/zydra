//! Dynamic per-instance `VirtualAdbdServer` supervisor (`127.0.0.1:5555+`).
//!
//! Tracks `zydra_daemon::active_adb_ports(&daemon)` and dynamically binds / tears down a
//! binary ADB transport server (`zydra_adb::run_virtual_adbd`) for every running instance.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{watch, Notify};
use tokio::task::JoinHandle;
use tracing::{debug, warn};
use zydra_abi::InstanceController;
use zydra_adb::{run_virtual_adbd, AdbBridgeState};
use zydra_daemon::{active_adb_ports, ZydraDaemon};
use zydra_types::InstanceId;

struct RunningAdbd {
    port: u16,
    shutdown_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// Continuously reconcile per-instance `VirtualAdbdServer` listeners (`127.0.0.1:5555+`)
/// until `shutdown_rx` signals `true`.
pub async fn run_adbd_supervisor(
    daemon: Arc<ZydraDaemon>,
    adb_state: Arc<AdbBridgeState>,
    notify: Arc<Notify>,
    mut shutdown_rx: watch::Receiver<bool>,
) {
    let mut active: HashMap<InstanceId, RunningAdbd> = HashMap::new();
    let mut interval = tokio::time::interval(Duration::from_millis(150));

    loop {
        reconcile_once(&daemon, &adb_state, &mut active).await;

        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = notify.notified() => {}
            _ = interval.tick() => {}
        }
    }

    // Tear down all active per-instance virtual adbd listeners cleanly.
    for (id, entry) in active.drain() {
        debug!(instance = %id, port = entry.port, "shutting down VirtualAdbdServer");
        let _ = entry.shutdown_tx.send(true);
        let _ = entry.task.await;
    }
}

async fn reconcile_once(
    daemon: &Arc<ZydraDaemon>,
    adb_state: &Arc<AdbBridgeState>,
    active: &mut HashMap<InstanceId, RunningAdbd>,
) {
    let desired = active_adb_ports(daemon);

    // Stop any virtual adbd whose instance stopped or changed ADB port.
    let stale_ids: Vec<InstanceId> = active
        .iter()
        .filter(|(id, running)| desired.get(*id) != Some(&running.port))
        .map(|(id, _)| id.clone())
        .collect();

    for id in stale_ids {
        if let Some(entry) = active.remove(&id) {
            debug!(instance = %id, port = entry.port, "stopping VirtualAdbdServer");
            let _ = entry.shutdown_tx.send(true);
            let _ = entry.task.await;
        }
    }

    // Spawn VirtualAdbdServer for every newly active (instance_id, adb_port).
    for (id, port) in desired {
        if active.contains_key(&id) {
            continue;
        }

        let (tx, rx) = watch::channel(false);
        let controller: Arc<dyn InstanceController> = Arc::clone(daemon) as _;
        let state = Arc::clone(adb_state);
        let inst_id = id.clone();
        let bind_addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));

        let task = tokio::spawn(async move {
            if let Err(err) = run_virtual_adbd(controller, state, inst_id.clone(), bind_addr, rx).await
            {
                warn!(
                    instance = %inst_id,
                    addr = %bind_addr,
                    error = %err,
                    "VirtualAdbdServer stopped with error"
                );
            }
        });

        active.insert(
            id,
            RunningAdbd {
                port,
                shutdown_tx: tx,
                task,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::RealMediaHooks;
    use crate::storage::RealStorageOps;
    use crate::worker::SubprocessWorkerLauncher;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::net::TcpStream;
    use zydra_adb::{AdbPacket, ADB_MAX_PAYLOAD, ADB_PROTOCOL_VERSION, A_CNXN};
    use zydra_daemon::DaemonConfig;
    use zydra_proto::{CreateInstanceParams, StartInstanceParams};
    use zydra_types::LaunchMode;

    #[tokio::test]
    async fn adbd_supervisor_dynamically_binds_and_releases_instance_ports() {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "zydrad-adbd-sup-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let notify = Arc::new(Notify::new());
        let mut cfg = DaemonConfig::with_home(&dir);
        cfg.adb_server_port = None;
        cfg.adb_base_port = 15_555;
        cfg.jdwp_base_port = 18_700;

        let daemon = Arc::new(
            ZydraDaemon::with_hooks(
                cfg,
                Arc::new(SubprocessWorkerLauncher::new(
                    None,
                    true,
                    false,
                    Some(Arc::clone(&notify)),
                )),
                Arc::new(RealStorageOps::new()),
                Arc::new(RealMediaHooks::new_for_testing()),
            )
            .unwrap(),
        );

        let adb_state = Arc::new(AdbBridgeState::new());
        let (tx, rx) = watch::channel(false);
        let sup_task = tokio::spawn(run_adbd_supervisor(
            Arc::clone(&daemon),
            adb_state,
            notify,
            rx,
        ));

        let inst = daemon
            .create_instance(CreateInstanceParams {
                name: "adb-phone".into(),
                identity: None,
                network: None,
                limits: None,
            })
            .await
            .unwrap();

        let started = daemon
            .start_instance(StartInstanceParams {
                instance: inst.id.to_string(),
                launch_mode: LaunchMode::Headless { package: None },
                force: false,
            })
            .await
            .unwrap();
        let port = started.adb_port.unwrap();
        assert_eq!(port, 15_555);

        // Wait briefly for dynamic VirtualAdbdServer to bind 127.0.0.1:15555.
        let mut stream = None;
        for _ in 0..40 {
            if let Ok(s) = TcpStream::connect(("127.0.0.1", port)).await {
                stream = Some(s);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let mut stream = stream.expect("VirtualAdbdServer should be reachable on assigned port");

        let cnxn = AdbPacket::new(
            A_CNXN,
            ADB_PROTOCOL_VERSION,
            ADB_MAX_PAYLOAD,
            b"host::\0".to_vec(),
        );
        cnxn.write_to(&mut stream).await.unwrap();
        let reply = AdbPacket::read_from(&mut stream)
            .await
            .unwrap()
            .expect("CNXN reply");
        assert_eq!(reply.command, A_CNXN);
        let banner = String::from_utf8_lossy(&reply.payload);
        assert!(banner.contains("ro.product.model=Pixel 8"), "banner={banner}");
        drop(stream);

        // Stopping the instance tears down its VirtualAdbdServer listener.
        daemon.stop_instance(inst.id.as_str()).await.unwrap();
        let mut closed = false;
        for _ in 0..40 {
            if TcpStream::connect(("127.0.0.1", port)).await.is_err() {
                closed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(closed, "VirtualAdbdServer port should close after instance stop");

        let _ = tx.send(true);
        sup_task.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
