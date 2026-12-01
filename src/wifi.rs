use core::fmt::Write;

use cyw43_pio::{PioSpi, RM2_CLOCK_DIVIDER};
use embassy_executor::Spawner;
use embassy_net::{Ipv4Address, Runner, Stack, StackResources, tcp::TcpSocket};
use embassy_rp::{
    Peri, bind_interrupts,
    clocks::RoscRng,
    dma,
    gpio::{Level, Output},
    peripherals::{DMA_CH0, PIN_23, PIN_24, PIN_25, PIN_29, PIO0},
    pio::{InterruptHandler, Pio},
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use heapless::String;
use static_cell::StaticCell;

use crate::sensor::Reading;

const PORT: u16 = 8765;
const SETTINGS_INTERVAL: Duration = Duration::from_secs(10);
const STARTUP_DELAY: Duration = Duration::from_secs(3);
const REPORT_INTERVAL: Duration = Duration::from_secs(600);

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>;
});

static SAMPLE: Signal<CriticalSectionRawMutex, (f32, f32, Option<f32>)> = Signal::new();

pub fn observe(reading: &Reading) {
    SAMPLE.signal((
        reading.temperature_c,
        reading.pressure_hpa,
        reading.humidity,
    ));
}

#[embassy_executor::task]
async fn radio_task(
    runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>>,
) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn net_task(mut runner: Runner<'static, cyw43::NetDriver<'static>>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
pub async fn run(
    spawner: Spawner,
    pio0: Peri<'static, PIO0>,
    dma0: Peri<'static, DMA_CH0>,
    power_pin: Peri<'static, PIN_23>,
    cs_pin: Peri<'static, PIN_25>,
    data_pin: Peri<'static, PIN_24>,
    clock_pin: Peri<'static, PIN_29>,
) {
    let started_at = Instant::now();
    let (Some(ssid), Some(password), Some(host), Some(token)) = (
        option_env!("ATMOS_WIFI_SSID"),
        option_env!("ATMOS_WIFI_PASSWORD"),
        option_env!("ATMOS_RELAY_IP"),
        option_env!("ATMOS_RELAY_TOKEN"),
    ) else {
        return;
    };
    let Ok(ip) = host.parse::<Ipv4Address>() else {
        return;
    };
    if !(16..=64).contains(&token.len()) || !token.bytes().all(|c| c.is_ascii_alphanumeric()) {
        return;
    }

    let mut pio = Pio::new(pio0, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        RM2_CLOCK_DIVIDER,
        pio.irq0,
        Output::new(cs_pin, Level::High),
        data_pin,
        clock_pin,
        dma::Channel::new(dma0, Irqs),
    );

    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let (device, mut control, runner) = cyw43::new(
        STATE.init(cyw43::State::new()),
        Output::new(power_pin, Level::Low),
        spi,
        cyw43::aligned_bytes!("../firmware/43439A0.bin"),
        cyw43::aligned_bytes!("../firmware/nvram_rp2040.bin"),
    )
    .await;
    spawner.spawn(radio_task(runner).unwrap());
    control
        .init(cyw43::aligned_bytes!("../firmware/43439A0_clm.bin"))
        .await;

    static RESOURCES: StaticCell<StackResources<3>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(
        device,
        embassy_net::Config::dhcpv4(Default::default()),
        RESOURCES.init(StackResources::new()),
        RoscRng.next_u64(),
    );
    spawner.spawn(net_task(runner).unwrap());

    let mut limits = [25.0, 33.0, 30.0, 65.0];
    let mut next_settings = started_at;
    let mut sent = (0, 0);
    let mut next_report = started_at + REPORT_INTERVAL;
    let mut startup_pending = true;
    loop {
        if !stack.is_link_up() {
            if control
                .join(ssid, cyw43::JoinOptions::new(password.as_bytes()))
                .await
                .is_err()
            {
                Timer::after_secs(5).await;
                continue;
            }
            // Give the network task time to see the link before another join.
            Timer::after_millis(250).await;
        }
        if with_timeout(Duration::from_secs(15), stack.wait_config_up())
            .await
            .is_err()
        {
            continue;
        }
        if Instant::now() >= next_settings {
            if let Ok(Ok(updated)) =
                with_timeout(Duration::from_secs(2), fetch_limits(stack, ip, token)).await
            {
                limits = updated;
            }
            next_settings = Instant::now() + SETTINGS_INTERVAL;
        }
        if startup_pending {
            Timer::at(started_at + STARTUP_DELAY).await;
        }
        let (temperature, pressure, humidity) = SAMPLE.wait().await;
        let zone = (
            range(temperature, limits[0], limits[1]),
            humidity.map_or(0, |value| range(value, limits[2], limits[3])),
        );
        if zone == (0, 0) {
            sent = zone;
        }

        let now = Instant::now();
        let report_due = now >= next_report;
        if !startup_pending && !report_due && zone == sent {
            continue;
        }

        let heading = if startup_pending {
            "Welcome to Atmos\nStart report"
        } else if report_due {
            "10-min report"
        } else {
            "Range alert"
        };
        let message = notification(heading, zone, temperature, pressure, humidity);
        if matches!(
            with_timeout(Duration::from_secs(5), post(stack, ip, token, &message)).await,
            Ok(Ok(()))
        ) {
            startup_pending = false;
            sent = zone;
            if report_due {
                // Keep the ten-minute cadence and skip slots missed while offline.
                let late = (now - next_report).as_ticks() % REPORT_INTERVAL.as_ticks();
                next_report = now + (REPORT_INTERVAL - Duration::from_ticks(late));
            }
        } else {
            Timer::after_secs(10).await;
        }
    }
}

fn notification(
    heading: &str,
    zone: (i8, i8),
    temperature: f32,
    pressure: f32,
    humidity: Option<f32>,
) -> String<128> {
    let mut message = String::new();
    let _ = write!(
        message,
        "{heading}\n{temperature:.1} C | {pressure:.1} hPa | "
    );
    if let Some(value) = humidity {
        let _ = write!(message, "{value:.1}% RH");
    } else {
        let _ = message.push_str("RH unavailable");
    }

    let temperature_tip = match zone.0 {
        -1 => "\nCold: turn on the heater.",
        1 => "\nHot: turn on the AC.",
        _ => "",
    };
    let humidity_tip = match zone.1 {
        -1 => "\nDry: use a humidifier.",
        1 => "\nHumid: use a dehumidifier.",
        _ => "",
    };
    let _ = message.push_str(temperature_tip);
    let _ = message.push_str(humidity_tip);
    if zone == (0, 0) {
        let _ = message.push_str("\nIn range. No action needed.");
    }
    message
}

fn range(value: f32, min: f32, max: f32) -> i8 {
    if value < min {
        -1
    } else if value > max {
        1
    } else {
        0
    }
}

async fn post(stack: Stack<'_>, ip: Ipv4Address, token: &str, message: &str) -> Result<(), ()> {
    let mut rx = [0; 256];
    let mut tx = [0; 512];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.connect((ip, PORT)).await.map_err(|_| ())?;
    let mut request = String::<512>::new();
    write!(
        request,
        "POST /alert HTTP/1.1\r\nHost: {ip}:{PORT}\r\nX-Atmos-Key: {token}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{message}",
        message.len(),
    ).map_err(|_| ())?;
    write_request(&mut socket, request.as_bytes()).await?;
    let mut status = [0; 12];
    let mut seen = 0;
    while seen < status.len() {
        let count = socket.read(&mut status[seen..]).await.map_err(|_| ())?;
        if count == 0 {
            return Err(());
        }
        seen += count;
    }
    if &status[9..12] == b"204" {
        Ok(())
    } else {
        Err(())
    }
}

async fn write_request(socket: &mut TcpSocket<'_>, mut bytes: &[u8]) -> Result<(), ()> {
    while !bytes.is_empty() {
        let count = socket.write(bytes).await.map_err(|_| ())?;
        if count == 0 {
            return Err(());
        }
        bytes = &bytes[count..];
    }
    Ok(())
}

async fn fetch_limits(stack: Stack<'_>, ip: Ipv4Address, token: &str) -> Result<[f32; 4], ()> {
    let mut rx = [0; 256];
    let mut tx = [0; 256];
    let mut socket = TcpSocket::new(stack, &mut rx, &mut tx);
    socket.connect((ip, PORT)).await.map_err(|_| ())?;
    let mut request = String::<192>::new();
    write!(
        request,
        "GET /settings HTTP/1.1\r\nHost: {ip}:{PORT}\r\nX-Atmos-Key: {token}\r\nConnection: close\r\n\r\n",
    ).map_err(|_| ())?;
    write_request(&mut socket, request.as_bytes()).await?;

    let mut response = [0; 512];
    let mut received = 0;
    while received < response.len() {
        let count = socket
            .read(&mut response[received..])
            .await
            .map_err(|_| ())?;
        if count == 0 {
            break;
        }
        received += count;
        let data = &response[..received];
        if received >= 12 && &data[9..12] != b"200" {
            return Err(());
        }
        if let Some(end) = data.windows(4).position(|part| part == b"\r\n\r\n") {
            if let Some(body) = data.get(end + 4..end + 12) {
                return decode_limits(body);
            }
        }
    }
    Err(())
}

fn decode_limits(body: &[u8]) -> Result<[f32; 4], ()> {
    let mut limits = [0.0; 4];
    for (limit, pair) in limits.iter_mut().zip(body.chunks_exact(2)) {
        *limit = f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 10.0;
    }
    let [low_t, high_t, low_rh, high_rh] = limits;
    if -40.0 <= low_t
        && low_t < high_t
        && high_t <= 85.0
        && 0.0 <= low_rh
        && low_rh < high_rh
        && high_rh <= 100.0
    {
        Ok(limits)
    } else {
        Err(())
    }
}
