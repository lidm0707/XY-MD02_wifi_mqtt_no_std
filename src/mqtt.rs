use core::net::{Ipv4Addr, SocketAddrV4};

use embassy_net::tcp::TcpSocket;
use embassy_time::Duration;
use esp_println::println;
use minimq::{Buffers, ConfigBuilder, ConnectEvent, Publication, QoS, Session};

use crate::wifi::Stack;

const MQTT_HOST: &str = env!("MQTT_HOST");
const MQTT_PORT: u16 = {
    let bytes = env!("MQTT_PORT").as_bytes();
    let mut port: u16 = 0;
    let mut i = 0;
    while i < bytes.len() {
        port = port * 10 + (bytes[i] - b'0') as u16;
        i += 1;
    }
    port
};
const MQTT_CLIENT_ID: &str = env!("MQTT_CLIENT_ID");
const MQTT_TOPIC: &str = env!("MQTT_TOPIC");

const MQTT_RX_BUF_SIZE: usize = 256;
const MQTT_TX_BUF_SIZE: usize = 256;
const MQTT_TOTAL_BUF_SIZE: usize = MQTT_RX_BUF_SIZE + MQTT_TX_BUF_SIZE;
const TCP_RX_BUF_SIZE: usize = 1024;
const TCP_TX_BUF_SIZE: usize = 1024;
const KEEPALIVE_SECS: u16 = 60;
const RECONNECT_DELAY_SECS: u64 = 5;
const POLL_DELAY_MS: u64 = 100;
const PUBLISH_MAX_RETRIES: usize = 3;
const TCP_TIMEOUT_SECS: u64 = 30;
const HEAP_LOG_INTERVAL_SECS: u64 = 60;

const fn parse_ipv4(s: &str) -> Ipv4Addr {
    let bytes = s.as_bytes();
    let mut octets = [0u8; 4];
    let mut octet_idx = 0usize;
    let mut current: u8 = 0;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'.' {
            octets[octet_idx] = current;
            octet_idx += 1;
            current = 0;
        } else {
            current = current * 10 + (bytes[i] - b'0');
        }
        i += 1;
    }
    octets[octet_idx] = current;
    Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3])
}

const BROKER_ADDR: Ipv4Addr = parse_ipv4(MQTT_HOST);

macro_rules! mk_static {
    ($t:ty,$val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write($val);
        x
    }};
}

pub struct MqttClient {
    session: Session<'static, TcpSocket<'static>>,
    stack: Stack,
    tcp_rx: *mut [u8; TCP_RX_BUF_SIZE],
    tcp_tx: *mut [u8; TCP_TX_BUF_SIZE],
    reconnect_count: usize,
    last_heap_log: embassy_time::Instant,
}

impl MqttClient {
    pub fn new(stack: Stack) -> Self {
        let mqtt_buf = mk_static!([u8; MQTT_TOTAL_BUF_SIZE], [0u8; MQTT_TOTAL_BUF_SIZE]);
        let buffers = Buffers::split(mqtt_buf, MQTT_RX_BUF_SIZE).expect("mqtt buffer split");

        let tcp_rx = mk_static!([u8; TCP_RX_BUF_SIZE], [0u8; TCP_RX_BUF_SIZE]);
        let tcp_tx = mk_static!([u8; TCP_TX_BUF_SIZE], [0u8; TCP_TX_BUF_SIZE]);

        let config = ConfigBuilder::new(buffers)
            .client_id(MQTT_CLIENT_ID)
            .expect("client id too long")
            .keepalive_interval(KEEPALIVE_SECS);

        let session = Session::new(config);

        Self {
            session,
            stack,
            tcp_rx: tcp_rx as *mut _,
            tcp_tx: tcp_tx as *mut _,
            reconnect_count: 0,
            last_heap_log: embassy_time::Instant::now(),
        }
    }

    pub fn is_connected(&self) -> bool {
        self.session.is_connected()
    }

    pub async fn connect(&mut self) -> ConnectEvent {
        self.reconnect_count += 1;
        println!(
            "mqtt: reconnect #{} to {}:{}",
            self.reconnect_count, BROKER_ADDR, MQTT_PORT
        );
        self.log_heap_if_due();
        loop {
            let remote = SocketAddrV4::new(BROKER_ADDR, MQTT_PORT);

            // SAFETY: minimq 0.11 drops the TcpSocket on disconnect (handle_disconnect →
            // self.connection = None), releasing the &'static mut buffer borrows before
            // we recreate one. The assert below verifies this invariant at runtime.
            assert!(!self.session.is_connected(), "socket not dropped by minimq");
            let tcp_rx: &'static mut [u8; TCP_RX_BUF_SIZE] = unsafe { &mut *self.tcp_rx };
            let tcp_tx: &'static mut [u8; TCP_TX_BUF_SIZE] = unsafe { &mut *self.tcp_tx };
            let mut socket = TcpSocket::new(self.stack, tcp_rx, tcp_tx);
            socket.set_timeout(Some(Duration::from_secs(TCP_TIMEOUT_SECS)));

            match socket.connect(remote).await {
                Ok(()) => match self.session.connect(socket).await {
                    Ok(event) => {
                        println!("mqtt: session {:?}", event);
                        return event;
                    }
                    Err(e) => {
                        println!("mqtt: session connect failed: {:?}", e);
                    }
                },
                Err(e) => {
                    println!("mqtt: tcp connect failed: {:?}", e);
                }
            }

            embassy_time::Timer::after(Duration::from_secs(RECONNECT_DELAY_SECS)).await;
        }
    }

    pub async fn ensure_connected(&mut self) {
        if self.session.is_connected() {
            return;
        }
        println!("mqtt: disconnected, reconnecting...");
        self.connect().await;
    }

    pub async fn publish(&mut self, payload: &[u8]) {
        for attempt in 0..PUBLISH_MAX_RETRIES {
            let publication = Publication::new(MQTT_TOPIC, payload).qos(QoS::AtMostOnce);
            match self.session.publish(publication).await {
                Ok(_) => match self.session.drive().await {
                    Ok(_) => {
                        println!("mqtt: published ({}/{})", attempt + 1, PUBLISH_MAX_RETRIES);
                        return;
                    }
                    Err(e) => {
                        println!(
                            "mqtt: drive failed ({}/{}): {:?}",
                            attempt + 1,
                            PUBLISH_MAX_RETRIES,
                            e
                        );
                    }
                },
                Err(e) => {
                    println!(
                        "mqtt: publish queue failed ({}/{}): {:?}",
                        attempt + 1,
                        PUBLISH_MAX_RETRIES,
                        e
                    );
                }
            }
            self.ensure_connected().await;
        }

        println!(
            "mqtt: publish gave up after {} attempts",
            PUBLISH_MAX_RETRIES
        );
    }

    pub async fn poll(&mut self) {
        embassy_futures::select::select(
            self.session.poll(),
            embassy_time::Timer::after(Duration::from_millis(POLL_DELAY_MS)),
        )
        .await;
    }

    pub async fn drive(&mut self) {
        let _ = self.session.drive().await;
        self.log_heap_if_due();
    }

    fn log_heap_if_due(&mut self) {
        if self.last_heap_log.elapsed() >= Duration::from_secs(HEAP_LOG_INTERVAL_SECS) {
            println!("mqtt: heap free {} bytes", esp_alloc::HEAP.free());
            self.last_heap_log = embassy_time::Instant::now();
        }
    }

    pub async fn wait_connected(&mut self) {
        loop {
            if self.session.is_connected() {
                return;
            }
            embassy_time::Timer::after(Duration::from_millis(POLL_DELAY_MS)).await;
        }
    }
}
