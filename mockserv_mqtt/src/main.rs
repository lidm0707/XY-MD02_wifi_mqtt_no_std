use std::collections::HashMap;
use std::net::SocketAddr;
use std::thread;

use rumqttd::{Broker, Config, ConnectionSettings, Notification, RouterConfig, ServerSettings};

const LISTEN_ADDR: &str = "0.0.0.0:1883";
const SERVER_NAME: &str = "mock";
const LINK_NAME: &str = "mock-recv";
const SUBSCRIBE_TOPIC: &str = "#";
const MAX_PAYLOAD: usize = 1024;
const MAX_CONNECTIONS: usize = 100;
const MAX_SEGMENT_SIZE: usize = 1024 * 1024;
const MAX_SEGMENT_COUNT: usize = 10;

fn main() {
    let server_settings = ServerSettings {
        name: SERVER_NAME.to_string(),
        listen: LISTEN_ADDR.parse::<SocketAddr>().expect("parse addr"),
        tls: None,
        next_connection_delay_ms: 1,
        connections: ConnectionSettings {
            connection_timeout_ms: 60000,
            max_payload_size: MAX_PAYLOAD,
            max_inflight_count: 100,
            auth: None,
            external_auth: None,
            dynamic_filters: false,
        },
    };

    let mut v5_servers = HashMap::new();
    v5_servers.insert(SERVER_NAME.to_string(), server_settings);

    let config = Config {
        router: RouterConfig {
            max_connections: MAX_CONNECTIONS,
            max_outgoing_packet_count: 200,
            max_segment_size: MAX_SEGMENT_SIZE,
            max_segment_count: MAX_SEGMENT_COUNT,
            custom_segment: None,
            initialized_filters: None,
            shared_subscriptions_strategy: Default::default(),
        },
        v5: Some(v5_servers),
        ..Default::default()
    };

    let mut broker = Broker::new(config);
    let (mut link_tx, mut link_rx) = broker.link(LINK_NAME).expect("link create");

    thread::spawn(move || {
        broker.start().expect("broker start");
    });

    link_tx.subscribe(SUBSCRIBE_TOPIC).expect("subscribe");

    let local_ip = local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    println!("mock mqtt broker listening on {LISTEN_ADDR}");
    println!("host IP: {local_ip} (set MQTT_HOST in .cargo/config.toml)");
    println!("subscribed to '{SUBSCRIBE_TOPIC}' — waiting for messages...\n");

    loop {
        let notification = match link_rx.recv() {
            Ok(Some(n)) => n,
            Ok(None) => continue,
            Err(e) => {
                eprintln!("recv error: {e}");
                continue;
            }
        };

        match notification {
            Notification::Forward(forward) => {
                let topic = String::from_utf8_lossy(&forward.publish.topic);
                let payload = String::from_utf8_lossy(&forward.publish.payload);
                println!("[{topic}] {payload}");
            }
            Notification::Disconnect(disconnect, props) => {
                let reason = disconnect.reason_code as u8;
                let detail = props
                    .as_ref()
                    .and_then(|p| p.reason_string.as_deref())
                    .unwrap_or("");
                println!("client disconnected: code={reason} {detail}");
            }
            Notification::DeviceAck(_) => {}
            other => println!("notification: {other:?}"),
        }
    }
}
