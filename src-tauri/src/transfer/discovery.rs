// mDNS / DNS-SD discovery for Audion LAN transfer.
// Gracefully degrades if multicast is unavailable on the current network.

use super::{TransferManager, TransferPeer, MDNS_SERVICE_TYPE};
use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::collections::HashMap;
use tauri::{AppHandle, Emitter};
use tokio_util::sync::CancellationToken;

pub struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsAdvertiser {
    pub fn stop(self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

pub fn start_advertiser(
    device_id: &str,
    device_name: &str,
    platform: &str,
    port: u16,
    lan_ip: Option<&str>,
) -> Option<MdnsAdvertiser> {
    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("[LAN Transfer] mDNS advertiser unavailable: {}", e);
            return None;
        }
    };

    let instance_name = format!("audion-{}", &device_id.chars().take(8).collect::<String>());
    let host_name = format!("{}.local.", instance_name);
    let mut props = HashMap::new();
    props.insert("id".to_string(), device_id.to_string());
    props.insert("name".to_string(), device_name.to_string());
    props.insert("platform".to_string(), platform.to_string());

    let ip_str = lan_ip.unwrap_or("");
    let service_info = match ServiceInfo::new(
        MDNS_SERVICE_TYPE,
        &instance_name,
        &host_name,
        ip_str,
        port,
        Some(props),
    ) {
        Ok(info) => info.enable_addr_auto(),
        Err(e) => {
            tracing::warn!("[LAN Transfer] Failed to build mDNS ServiceInfo: {}", e);
            let _ = daemon.shutdown();
            return None;
        }
    };

    let fullname = service_info.get_fullname().to_string();
    if let Err(e) = daemon.register(service_info) {
        tracing::warn!("[LAN Transfer] mDNS register failed: {}", e);
        let _ = daemon.shutdown();
        return None;
    }

    Some(MdnsAdvertiser { daemon, fullname })
}

pub fn start_browser(manager: TransferManager, app: AppHandle) -> CancellationToken {
    let cancel = CancellationToken::new();
    let token = cancel.clone();

    std::thread::spawn(move || {
        let daemon = match ServiceDaemon::new() {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("[LAN Transfer] mDNS browser unavailable: {}", e);
                return;
            }
        };

        let receiver = match daemon.browse(MDNS_SERVICE_TYPE) {
            Ok(rx) => rx,
            Err(e) => {
                tracing::warn!("[LAN Transfer] mDNS browse failed: {}", e);
                let _ = daemon.shutdown();
                return;
            }
        };

        let self_id = manager
            .inner
            .lock()
            .map(|g| g.device_id.clone())
            .unwrap_or_default();

        while !token.is_cancelled() {
            match receiver.recv_timeout(std::time::Duration::from_millis(500)) {
                Ok(ServiceEvent::ServiceResolved(info)) => {
                    let props = info.get_properties();
                    let peer_id = props
                        .get_property_val_str("id")
                        .unwrap_or_else(|| info.get_fullname())
                        .to_string();

                    if peer_id == self_id {
                        continue;
                    }

                    let peer_name = props
                        .get_property_val_str("name")
                        .unwrap_or_else(|| info.get_fullname())
                        .to_string();
                    let platform = props
                        .get_property_val_str("platform")
                        .unwrap_or("unknown")
                        .to_string();

                    let host = info
                        .get_addresses_v4()
                        .into_iter()
                        .next()
                        .map(|ip| ip.to_string())
                        .or_else(|| {
                            info.get_addresses()
                                .into_iter()
                                .next()
                                .map(|ip| ip.to_string())
                        });

                    let Some(host) = host else {
                        continue;
                    };

                    let now_ms = chrono::Utc::now().timestamp_millis();
                    let mut changed = false;
                    if let Ok(mut guard) = manager.inner.lock() {
                        let is_paired = guard.paired_peers.contains_key(&peer_id);
                        guard.discovered_peers.insert(
                            peer_id.clone(),
                            TransferPeer {
                                device_id: peer_id,
                                device_name: peer_name,
                                platform,
                                host,
                                port: info.get_port(),
                                is_paired,
                                last_seen_ms: now_ms,
                            },
                        );
                        changed = true;
                    }

                    if changed {
                        if let Ok(guard) = manager.inner.lock() {
                            let list: Vec<TransferPeer> =
                                guard.discovered_peers.values().cloned().collect();
                            let _ = app.emit("transfer:peers-updated", list);
                        }
                    }
                }
                Ok(ServiceEvent::ServiceRemoved(_ty, fullname)) => {
                    if let Ok(mut guard) = manager.inner.lock() {
                        guard
                            .discovered_peers
                            .retain(|id, _| !fullname.contains(&id.chars().take(8).collect::<String>()));
                        let list: Vec<TransferPeer> =
                            guard.discovered_peers.values().cloned().collect();
                        let _ = app.emit("transfer:peers-updated", list);
                    }
                }
                Ok(_) => {}
                Err(err) => {
                    if format!("{err:?}").contains("Disconnected") {
                        break;
                    }
                }
            }
        }

        let _ = daemon.stop_browse(MDNS_SERVICE_TYPE);
        let _ = daemon.shutdown();
    });

    cancel
}
