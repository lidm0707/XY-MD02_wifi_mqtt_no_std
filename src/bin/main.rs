#![no_std]
#![no_main]

use embassy_executor::Spawner;
use esp_backtrace as _;
use esp_hal::{
    clock::CpuClock,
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
const SENSOR_POLL_MS: u64 = 2000;
const DRAIN_ITERATIONS: usize = 5;
const DRAIN_GAP_MS: u64 = 2;
const UART_READ_CHUNK: usize = 16;
const MAX_RETRIES: usize = 3;

// RS485 echo timing: after flush() the last TX byte's echo arrives ~1.15ms
// later at 9600 baud. Wait long enough for all echo bytes to land in the RX
// FIFO before draining, so echo bytes never bleed into the response.
const ECHO_WAIT_MS: u64 = 4;

// Inter-frame gap detection inside the response reader. At 9600 baud the
// inter-byte gap within a single frame is < 1ms. A silence >= this value
// after receiving bytes means the frame is complete (or corrupt/truncated).
const INTER_BYTE_GAP_MS: u64 = 5;

#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    let wifi_res = mini_c3::wifi::init(
        peripherals.TIMG0,
        peripherals.SW_INTERRUPT,
        peripherals.WIFI,
    );
    let stack = wifi_res.stack;
    mini_c3::wifi::spawn_tasks(&spawner, wifi_res);

    mini_c3::wifi::wait_for_ip(stack).await;

    let mut mqtt = mini_c3::mqtt::MqttClient::new(stack);
    mqtt.connect().await;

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
        if let Some((temp, hum)) = read_sensor(&mut uart, &mut mqtt, &mut request).await {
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

        let deadline =
            embassy_time::Instant::now() + embassy_time::Duration::from_millis(SENSOR_POLL_MS);
        while embassy_time::Instant::now() < deadline {
            let remaining = deadline - embassy_time::Instant::now();
            embassy_time::Timer::after(remaining.min(embassy_time::Duration::from_secs(30))).await;
            let _ = mqtt.drive().await;
        }
    }
}

async fn drain_rx(uart: &mut Uart<'_, esp_hal::Blocking>) {
    let mut buf = [0u8; UART_READ_CHUNK];
    for _ in 0..DRAIN_ITERATIONS {
        loop {
            let n = uart.read_buffered(&mut buf).unwrap_or(0);
            if n == 0 {
                break;
            }
        }
        embassy_time::Timer::after(embassy_time::Duration::from_millis(DRAIN_GAP_MS)).await;
    }
}

async fn quick_drain(uart: &mut Uart<'_, esp_hal::Blocking>) {
    let mut buf = [0u8; UART_READ_CHUNK];
    loop {
        let n = uart.read_buffered(&mut buf).unwrap_or(0);
        if n == 0 {
            break;
        }
    }
}

async fn read_sensor(
    uart: &mut Uart<'_, esp_hal::Blocking>,
    mqtt: &mut mini_c3::mqtt::MqttClient,
    request: &mut ModbusRequest,
) -> Option<(f32, f32)> {
    for attempt in 0..MAX_RETRIES {
        drain_rx(uart).await;

        let mut tx_buf: Vec<u8, 32> = Vec::new();
        request
            .generate_get_inputs(REG_ADDR, REG_COUNT, &mut tx_buf)
            .unwrap();

        print!("TX: ");
        for b in tx_buf.iter() {
            print!("{:02X} ", b);
        }
        println!();

        uart.write(tx_buf.as_slice()).unwrap();
        uart.flush().unwrap();

        // Wait for RS485 TX echo to fully arrive in the RX FIFO before draining.
        // flush() returns when the TX shift register is empty, but the echo of
        // the last byte arrives ~1.15ms later at 9600 baud. Without this wait,
        // the drain exits early (FIFO momentarily empty between bytes) and echo
        // residue corrupts the response frame.
        embassy_time::Timer::after(embassy_time::Duration::from_millis(ECHO_WAIT_MS)).await;
        quick_drain(uart).await;

        println!("WAIT RESPONSE...");

        let deadline =
            embassy_time::Instant::now() + embassy_time::Duration::from_millis(RESPONSE_TIMEOUT_MS);
        let mut rx_buf = [0u8; 32];
        let mut idx = 0;
        let mut last_rx = embassy_time::Instant::now();

        while embassy_time::Instant::now() < deadline {
            let _ = mqtt.drive().await;

            let n = uart.read_buffered(&mut rx_buf[idx..]).unwrap_or(0);
            if n == 0 {
                // Inter-frame gap: if we received bytes and then silence for
                // >= INTER_BYTE_GAP_MS, the frame is complete or truncated.
                if idx > 0
                    && last_rx.elapsed() >= embassy_time::Duration::from_millis(INTER_BYTE_GAP_MS)
                {
                    break;
                }
                embassy_time::Timer::after(embassy_time::Duration::from_millis(1)).await;
                continue;
            }

            last_rx = embassy_time::Instant::now();

            for &b in &rx_buf[idx..idx + n] {
                print!("{:02X} ", b);
            }
            idx += n;

            // Reject frames where the first byte doesn't match our slave ID.
            // This catches echo residue or frame misalignment early instead of
            // trusting a garbage byte_count from rx_buf[2].
            if idx >= 1 && rx_buf[0] != SLAVE_ID {
                print!("\n");
                println!("wrong slave id: {:02X}", rx_buf[0]);
                break;
            }

            if idx >= 3 {
                let byte_count = rx_buf[2] as usize;
                let expected = 3 + byte_count + 2;
                if idx >= expected {
                    print!("\n");
                    let frame = &rx_buf[..expected];

                    let mut regs: Vec<u16, 16> = Vec::new();
                    match request.parse_u16(frame, &mut regs) {
                        Ok(()) => {
                            let temp = regs[0] as f32 / 10.0;
                            let hum = regs[1] as f32 / 10.0;
                            return Some((temp, hum));
                        }
                        Err(e) => {
                            println!("CRC/parse error: {:?}", e);
                            break;
                        }
                    }
                }
            }
        }

        print!("\n");
        println!("retry ({}/{})", attempt + 1, MAX_RETRIES);
    }

    None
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
