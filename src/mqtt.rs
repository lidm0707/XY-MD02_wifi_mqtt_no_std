use alloc::boxed::Box;
use core::ffi::CStr;
use core::net::{Ipv4Addr, SocketAddrV4};

use embassy_net::tcp::TcpSocket;
use embassy_time::Duration;
use esp_println::println;
use mbedtls_rs::{
    Certificate, ClientSessionConfig, Session as TlsSession, SessionConfig, Tls, X509,
};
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
    ($t:ty, $val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write($val);
        x
    }};
}

// PEM-encoded CA certificate from the broker.
// If your .cer is DER (binary), replace with:
//   const CA_DER: &[u8] = include_bytes!("../certs/ca.cer");
//   ... X509::DER(CA_DER)
const CA_PEM: &CStr = {
    let pem = concat!(include_str!("../certs/ca.cert.pem"), "\0");
    match CStr::from_bytes_with_nul(pem.as_bytes()) {
        Ok(c) => c,
        Err(_) => panic!("ca.cer contains interior nul"),
    }
};

const SERVER_NAME: &CStr = {
    let name = concat!(env!("MQTT_HOSTNAME"), "\0");
    match CStr::from_bytes_with_nul(name.as_bytes()) {
        Ok(c) => c,
        Err(_) => panic!("MQTT_HOSTNAME contains interior nul"),
    }
};

fn tls_client_config() -> ClientSessionConfig<'static> {
    ClientSessionConfig {
        ca_chain: Some(Certificate::new(X509::PEM(CA_PEM)).unwrap()),
        server_name: Some(SERVER_NAME),
        ..ClientSessionConfig::new()
    }
}

type TlsStream = TlsSession<'static, TcpSocket<'static>>;

pub struct MqttClient {
    session: Session<'static, TlsStream>,
    stack: Stack,
    tls: &'static Tls<'static>,
}

impl MqttClient {
    pub fn new(stack: Stack, tls: &'static Tls<'static>) -> Self {
        let mqtt_buf = mk_static!([u8; MQTT_TOTAL_BUF_SIZE], [0u8; MQTT_TOTAL_BUF_SIZE]);
        let buffers = Buffers::split(mqtt_buf, MQTT_RX_BUF_SIZE).expect("mqtt buffer split");

        let config = ConfigBuilder::new(buffers)
            .client_id(MQTT_CLIENT_ID)
            .expect("client id too long")
            .keepalive_interval(KEEPALIVE_SECS);

        let session = Session::new(config);

        Self {
            session,
            stack,
            tls,
        }
    }

    fn alloc_tcp_buf<const N: usize>() -> &'static mut [u8; N] {
        Box::leak(Box::new([0u8; N]))
    }

    pub fn is_connected(&self) -> bool {
        self.session.is_connected()
    }

    pub async fn connect(&mut self) -> ConnectEvent {
        loop {
            let remote = SocketAddrV4::new(BROKER_ADDR, MQTT_PORT);
            let tcp_rx = Self::alloc_tcp_buf::<TCP_RX_BUF_SIZE>();
            let tcp_tx = Self::alloc_tcp_buf::<TCP_TX_BUF_SIZE>();
            let mut socket = TcpSocket::new(self.stack, tcp_rx, tcp_tx);
            socket.set_timeout(None);

            println!("mqtt: connecting to {}:{}", BROKER_ADDR, MQTT_PORT);

            match socket.connect(remote).await {
                Ok(()) => {
                    println!("mqtt: tcp connected, starting TLS handshake");
                    let tls_stream = match TlsStream::new(
                        self.tls.reference(),
                        socket,
                        &SessionConfig::Client(tls_client_config()),
                    ) {
                        Ok(s) => s,
                        Err(e) => {
                            println!("mqtt: tls session setup failed: {:?}", e);
                            embassy_time::Timer::after(Duration::from_secs(RECONNECT_DELAY_SECS))
                                .await;
                            continue;
                        }
                    };

                    match self.session.connect(tls_stream).await {
                        Ok(event) => {
                            println!("mqtt: session {:?}", event);
                            return event;
                        }
                        Err(e) => {
                            println!("mqtt: session connect failed: {:?}", e);
                        }
                    }
                }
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
        let publication = Publication::new(MQTT_TOPIC, payload).qos(QoS::AtMostOnce);

        match self.session.publish(publication).await {
            Ok(Some(_)) => println!("mqtt: published to {}", MQTT_TOPIC),
            Ok(None) => println!("mqtt: published (qos0)"),
            Err(e) => println!("mqtt: publish failed: {:?}", e),
        }

        let _ = self.session.drive().await;
    }

    pub async fn drive(&mut self) {
        let _ = self.session.drive().await;
    }

    pub async fn poll(&mut self) {
        let _ = self.session.poll().await;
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
