use core::net::Ipv4Addr;

use embassy_executor::Spawner;
use embassy_net::{Runner, StackResources};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Timer};
use esp_hal::{
    interrupt::software::SoftwareInterruptControl,
    peripherals::{SW_INTERRUPT, TIMG0, WIFI},
    rng::Rng,
    timer::timg::TimerGroup,
};
use esp_println::println;
use esp_radio::wifi::{
    self, Config, ControllerConfig, Interface, WifiController, scan::ScanConfig, sta::StationConfig,
};

const SSID: &str = env!("SSID");
const PASSWORD: &str = env!("PASSWORD");

macro_rules! mk_static {
    ($t:ty,$val:expr) => {{
        static STATIC_CELL: static_cell::StaticCell<$t> = static_cell::StaticCell::new();
        #[deny(unused_attributes)]
        let x = STATIC_CELL.uninit().write($val);
        x
    }};
}

pub type Stack = embassy_net::Stack<'static>;
type NetRunner = Runner<'static, Interface<'static>>;

pub struct WifiResources {
    pub stack: Stack,
    pub controller: WifiController<'static>,
    pub runner: NetRunner,
}

pub fn init(
    timg0: TIMG0<'static>,
    sw_interrupt: SW_INTERRUPT<'static>,
    wifi: WIFI<'static>,
) -> WifiResources {
    esp_alloc::heap_allocator!(size: 72 * 1024);

    let timg0 = TimerGroup::new(timg0);
    let sw_int = SoftwareInterruptControl::new(sw_interrupt);

    esp_rtos::start(timg0.timer0, sw_int.software_interrupt0);

    let station_config = StationConfig::default()
        .with_ssid(SSID)
        .with_password(PASSWORD.into());

    let (controller, interfaces) = wifi::new(
        wifi,
        ControllerConfig::default().with_initial_config(Config::Station(station_config)),
    )
    .unwrap();

    let net_config = embassy_net::Config::dhcpv4(Default::default());

    let rng = Rng::new();
    let seed = (rng.random() as u64) << 32 | rng.random() as u64;

    let (stack, runner) = embassy_net::new(
        interfaces.station,
        net_config,
        mk_static!(StackResources<3>, StackResources::<3>::new()),
        seed,
    );

    WifiResources {
        stack,
        controller,
        runner,
    }
}

pub fn spawn_tasks(spawner: &Spawner, res: WifiResources) {
    spawner.spawn(connection_task(res.controller).unwrap());
    spawner.spawn(net_task(res.runner).unwrap());
}

const SCAN_MAX_RESULTS: usize = 10;
const SCAN_RETRY_MS: u64 = 5000;
const RECONNECT_DELAY_MS: u64 = 1000;

static FORCE_RENEW: Signal<CriticalSectionRawMutex, ()> = Signal::new();

pub fn request_renew() {
    println!("wifi: renew requested");
    FORCE_RENEW.signal(());
}

#[embassy_executor::task]
async fn connection_task(mut controller: WifiController<'static>) {
    println!("wifi: start connection task");

    loop {
        println!("wifi: scanning...");
        let scan_config = ScanConfig::default().with_max(SCAN_MAX_RESULTS);

        match controller.scan_async(&scan_config).await {
            Ok(results) => {
                println!("wifi: found {} APs", results.len());
                for ap in &results {
                    println!(
                        "  {:?} ch:{} rssi:{} auth:{:?}",
                        ap.ssid.as_str(),
                        ap.channel,
                        ap.signal_strength,
                        ap.auth_method,
                    );
                }
                let target_found = results.iter().any(|ap| ap.ssid.as_str() == SSID);
                if !target_found {
                    println!("wifi: SSID '{}' not found in scan results", SSID);
                    Timer::after(Duration::from_millis(SCAN_RETRY_MS)).await;
                    continue;
                }
            }
            Err(e) => {
                println!("wifi: scan failed: {e:?}");
                Timer::after(Duration::from_millis(SCAN_RETRY_MS)).await;
                continue;
            }
        }

        println!("wifi: connecting to {}", SSID);

        match controller.connect_async().await {
            Ok(info) => println!("wifi: connected to {:?}", info.ssid.as_str()),
            Err(e) => {
                println!("wifi: failed: {e:?}");
                Timer::after(Duration::from_millis(SCAN_RETRY_MS)).await;
                continue;
            }
        }

        FORCE_RENEW.reset();

        match embassy_futures::select::select(
            controller.wait_for_disconnect_async(),
            FORCE_RENEW.wait(),
        )
        .await
        {
            embassy_futures::select::Either::First(result) => match result {
                Ok(info) => println!("wifi: disconnected: {:?}", info.reason),
                Err(e) => println!("wifi: disconnect error: {e:?}"),
            },
            embassy_futures::select::Either::Second(_) => {
                println!("wifi: forced renew, disconnecting...");
                match controller.disconnect_async().await {
                    Ok(info) => println!("wifi: disconnected: {:?}", info.reason),
                    Err(e) => println!("wifi: forced disconnect error: {e:?}"),
                }
            }
        }

        Timer::after(Duration::from_millis(RECONNECT_DELAY_MS)).await;
    }
}

#[embassy_executor::task]
async fn net_task(mut runner: NetRunner) {
    runner.run().await
}

pub async fn wait_for_ip(stack: Stack) -> Ipv4Addr {
    loop {
        if stack.is_link_up() {
            break;
        }
        Timer::after(Duration::from_millis(500)).await;
    }

    println!("wifi: waiting for IP...");

    loop {
        if let Some(config) = stack.config_v4() {
            println!("wifi: got IP: {}", config.address);
            return config.address.address();
        }

        Timer::after(Duration::from_millis(500)).await;
    }
}
