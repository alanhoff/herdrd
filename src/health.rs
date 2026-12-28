use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, EndpointId, RelayUrl, Watcher,
    endpoint::{Connection, WeakConnectionHandle},
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Default)]
struct Control {
    origin: Option<RelayUrl>,
    last: Option<Instant>,
    failure: Option<String>,
}

#[derive(Default)]
pub struct Health {
    control: Mutex<Control>,
    links: Mutex<BTreeMap<(EndpointId, bool, usize), WeakConnectionHandle>>,
    pub registry_errors: Mutex<Vec<String>>,
    pub template_error: Mutex<Option<String>>,
}

#[derive(Serialize)]
pub struct Path {
    pub selected: &'static str,
    pub address: String,
    pub rtt_ms: f64,
}

pub fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

pub fn path(conn: &Connection) -> Option<Path> {
    conn.paths().iter().find(|p| p.is_selected()).map(|p| Path {
        selected: if p.is_ip() { "direct" } else { "relay" },
        address: p.remote_addr().to_string(),
        rtt_ms: milliseconds(p.rtt()),
    })
}

impl Health {
    pub fn heartbeat(&self, origin: &RelayUrl) {
        *self.control.lock().unwrap() = Control {
            origin: Some(origin.clone()),
            last: Some(Instant::now()),
            failure: None,
        };
    }

    pub fn lost(&self, error: &str) {
        self.control.lock().unwrap().failure = Some(error.to_owned());
    }

    pub fn control(&self) -> Value {
        let c = self.control.lock().unwrap();
        json!({
            "connected": c.last.is_some() && c.failure.is_none(),
            "origin": c.origin, "error": c.failure,
            "last_heartbeat_secs": c.last.map(|t| t.elapsed().as_secs_f64())
        })
    }

    pub fn track(&self, conn: &Connection, outbound: bool) {
        let mut links = self.links.lock().unwrap();
        links.retain(|_, weak| weak.upgrade().is_some());
        links.insert(
            (conn.remote_id(), outbound, conn.stable_id()),
            conn.weak_handle(),
        );
    }

    pub fn link(&self, id: EndpointId, outbound: bool) -> Option<Path> {
        self.links
            .lock()
            .unwrap()
            .range((id, outbound, 0)..=(id, outbound, usize::MAX))
            .filter_map(|(_, weak)| weak.upgrade())
            .filter(|conn| conn.close_reason().is_none())
            .find_map(|conn| path(&conn))
    }
}

pub fn network(endpoint: &Endpoint) -> Value {
    let homes = endpoint.home_relay_status().get();
    let relays: Vec<_> = homes
        .iter()
        .map(|h| {
            json!({
                "url": h.url(), "connected": h.is_connected(),
                "denied": h.auth_denied_reason().is_some(),
                "incompatible": h.is_protocol_incompatible(),
            })
        })
        .collect();
    let report = endpoint.net_report().get();
    json!({
        "relays": relays,
        "relay_connected": homes.iter().any(|h| h.is_connected()),
        "qad": report.map(|r| json!({
            "ipv4": r.global_v4, "ipv6": r.global_v6,
            "udp_v4": r.udp_v4, "udp_v6": r.udp_v6,
            "mapping_varies": r.mapping_varies_by_dest(),
        })),
    })
}
