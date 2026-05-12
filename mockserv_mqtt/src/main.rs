use std::time::Duration;

use rumqttc::{AsyncClient, Event, Incoming, MqttOptions, QoS};

const BROKER_ADDR: &str = "127.0.0.1";
const BROKER_PORT: u16 = 1883;
const CLIENT_ID: &str = "mockserv_sub";
const SUBSCRIBE_TOPIC: &str = "#";
const KEEPALIVE_SECS: u64 = 60;

#[tokio::main]
async fn main() {
    let local_ip = local_ip_address::local_ip()
        .map(|ip| ip.to_string())
        .unwrap_or_else(|_| "unknown".to_string());

    println!("mock mqtt subscriber");
    println!("broker: {BROKER_ADDR}:{BROKER_PORT}");
    println!("host IP: {local_ip} (set MQTT_HOST in .cargo/config.toml)");

    let mut mqttoptions = MqttOptions::new(CLIENT_ID, BROKER_ADDR, BROKER_PORT);
    mqttoptions.set_keep_alive(Duration::from_secs(KEEPALIVE_SECS));

    let (client, mut eventloop) = AsyncClient::new(mqttoptions, 10);

    client
        .subscribe(SUBSCRIBE_TOPIC, QoS::AtMostOnce)
        .await
        .expect("subscribe");

    println!("subscribed to '{SUBSCRIBE_TOPIC}' — waiting for messages...\n");

    loop {
        match eventloop.poll().await {
            Ok(Event::Incoming(Incoming::Publish(publish))) => {
                println!(
                    "[{}] {}",
                    publish.topic,
                    String::from_utf8_lossy(&publish.payload)
                );
            }
            Ok(_) => {}
            Err(e) => {
                eprintln!("connection error: {e}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}
