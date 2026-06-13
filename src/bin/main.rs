#![no_std]
#![no_main]

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
    delay::Delay,
    time::{Duration as HalDuration, Instant},
    uart::{Config, Uart},
};
use esp_println::{print, println};
use heapless::Vec;
use rmodbus::{ModbusProto, client::ModbusRequest};

esp_bootloader_esp_idf::esp_app_desc!();

const BAUDRATE: u32 = 9600;
const SLAVE_ID: u8 = 0x01;
const REG_ADDR: u16 = 0x0001;
const REG_COUNT: u16 = 0x0002;
const RESPONSE_TIMEOUT_MS: u64 = 1000;
const SENSOR_POLL_MS: u32 = 2000;

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let tls = mini_c3::tls::init(
        peripherals.RNG,
        peripherals.ADC1,
        peripherals.SHA,
        peripherals.RSA,
    );

    let wifi_res = mini_c3::wifi::init(
        peripherals.TIMG0,
        peripherals.SW_INTERRUPT,
        peripherals.WIFI,
    );
    let stack = wifi_res.stack;
    mini_c3::wifi::spawn_tasks(&spawner, wifi_res);

    mini_c3::wifi::wait_for_ip(stack).await;

    let mut mqtt = mini_c3::mqtt::MqttClient::new(stack, tls);
    mqtt.connect().await;

    let delay = Delay::new();

    let tx = peripherals.GPIO6;
    let rx = peripherals.GPIO7;
    let mut uart = Uart::new(peripherals.UART1, Config::default().with_baudrate(BAUDRATE))
        .unwrap()
        .with_tx(tx)
        .with_rx(rx);

    println!("========================");
    println!("XY-MD02 MODBUS + WIFI + MQTT");
    println!("========================");

    let mut request = ModbusRequest::new(SLAVE_ID, ModbusProto::Rtu);

    loop {
        let mut tx_buf: Vec<u8, 32> = Vec::new();

        request
            .generate_get_inputs(REG_ADDR, REG_COUNT, &mut tx_buf)
            .unwrap();

        print!("TX: ");
        for b in tx_buf.iter() {
            print!("{:02X} ", b);
        }
        println!("");

        uart.write(tx_buf.as_slice()).unwrap();
        uart.flush().unwrap();

        println!("WAIT RESPONSE...");

        let mut rx_buf = [0u8; 64];
        let mut idx = 0;
        let deadline = Instant::now() + HalDuration::from_millis(RESPONSE_TIMEOUT_MS);

        while Instant::now() < deadline {
            if !uart.read_ready() {
                delay.delay_millis(1);
                continue;
            }

            let mut tmp = [0u8; 1];
            match uart.read(&mut tmp) {
                Ok(n) if n > 0 => {
                    rx_buf[idx] = tmp[0];
                    print!("{:02X} ", tmp[0]);
                    idx += 1;
                    if idx >= 9 {
                        break;
                    }
                }
                _ => {}
            }
        }
        println!("");

        if idx >= 9 {
            let temp_raw = ((rx_buf[3] as u16) << 8) | rx_buf[4] as u16;
            let hum_raw = ((rx_buf[5] as u16) << 8) | rx_buf[6] as u16;
            let temp = temp_raw as f32 / 10.0;
            let hum = hum_raw as f32 / 10.0;

            println!("----------------");
            println!("Temperature: {} C", temp);
            println!("Humidity   : {} %", hum);
            println!("----------------");

            let mut payload: Vec<u8, 64> = Vec::new();
            write_sensor_payload(&mut payload, temp, hum);
            mqtt.ensure_connected().await;
            mqtt.publish(&payload).await;
        } else {
            println!("TIMEOUT");
        }

        let deadline = embassy_time::Instant::now()
            + embassy_time::Duration::from_millis(SENSOR_POLL_MS as u64);
        while embassy_time::Instant::now() < deadline {
            let _ = mqtt.drive().await;
            embassy_time::Timer::after(embassy_time::Duration::from_millis(100)).await;
        }
    }
}

fn write_sensor_payload(buf: &mut Vec<u8, 64>, temp: f32, hum: f32) {
    buf.extend_from_slice(b"{\"temp\":").unwrap();
    write_f32(buf, temp);
    buf.extend_from_slice(b",\"hum\":").unwrap();
    write_f32(buf, hum);
    buf.extend_from_slice(b"}").unwrap();
}

fn write_f32(buf: &mut Vec<u8, 64>, v: f32) {
    let int_part = v as u32;
    let frac_part = ((v - int_part as f32) * 10.0).abs() as u32;

    let mut digits = [0u8; 10];
    let mut start = 10usize;
    let mut n = int_part;
    if n == 0 {
        digits[9] = b'0';
        start = 9;
    } else {
        while n > 0 {
            start -= 1;
            digits[start] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }
    buf.extend_from_slice(&digits[start..]).unwrap();
    buf.extend_from_slice(b".").unwrap();
    buf.extend_from_slice(&[b'0' + (frac_part % 10) as u8])
        .unwrap();
}
