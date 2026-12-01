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
use embassy_time::{Duration, Timer, with_timeout};
use heapless::String;
use static_cell::StaticCell;

use crate::sensor::Reading;

const PORT: u16 = 8765;

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>;
});

static SAMPLE: Signal<CriticalSectionRawMutex, (f32, Option<f32>)> = Signal::new();

pub fn observe(reading: &Reading) {
    SAMPLE.signal((reading.temperature_c, reading.humidity));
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

    let mut sent = (0, 0);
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
        let (temperature, humidity) = SAMPLE.wait().await;
        let zone = (
            range(temperature, 18.0, 28.0),
            humidity.map_or(0, |value| range(value, 30.0, 65.0)),
        );
        if zone == (0, 0) {
            sent = zone;
        } else if zone != sent {
            let mut message = String::<128>::new();
            let _ = write!(message, "Atmos: {temperature:.1} C");
            if let Some(value) = humidity {
                let _ = write!(message, ", {value:.1}% RH");
            }
            let _ = message.push_str(" (outside configured range)");
            if matches!(
                with_timeout(Duration::from_secs(5), post(stack, ip, token, &message)).await,
                Ok(Ok(()))
            ) {
                sent = zone;
            } else {
                Timer::after_secs(10).await;
            }
        }
    }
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
    let mut remaining = request.as_bytes();
    while !remaining.is_empty() {
        let count = socket.write(remaining).await.map_err(|_| ())?;
        if count == 0 {
            return Err(());
        }
        remaining = &remaining[count..];
    }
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
