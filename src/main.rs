#![no_std]
#![no_main]

mod display;
mod sensor;
#[cfg(feature = "wifi")]
mod wifi;

use core::cell::RefCell;

use embassy_embedded_hal::shared_bus::blocking::i2c::I2cDevice;
use embassy_executor::Spawner;
use embassy_rp::i2c::{Config, I2c};
use embassy_sync::blocking_mutex::NoopMutex;
use embassy_time::{Delay, Duration, Ticker};
use panic_halt as _;
use ssd1306::{I2CDisplayInterface, Ssd1306, prelude::*};

use sensor::Sensor;

#[embassy_executor::main(
    executor = "embassy_rp::executor::Executor",
    entry = "cortex_m_rt::entry"
)]
async fn main(_spawner: Spawner) {
    let p = embassy_rp::init(Default::default());
    #[cfg(feature = "wifi")]
    _spawner.spawn(
        wifi::run(
            _spawner, p.PIO0, p.DMA_CH0, p.PIN_23, p.PIN_25, p.PIN_24, p.PIN_29,
        )
        .unwrap(),
    );

    let mut config = Config::default();
    config.frequency = 100_000;
    let bus = NoopMutex::new(RefCell::new(I2c::new_blocking(
        p.I2C0, p.PIN_1, p.PIN_0, config,
    )));

    let interface = I2CDisplayInterface::new_custom_address(I2cDevice::new(&bus), 0x3C);
    let mut oled = Ssd1306::new(interface, DisplaySize128x64, DisplayRotation::Rotate0)
        .into_buffered_graphics_mode();
    let mut oled_ready = false;
    let mut delay = Delay;
    let mut sensor = None;
    let mut ticker = Ticker::every(Duration::from_secs(2));

    loop {
        let reading = (|| {
            if sensor.is_none() {
                sensor = Some(Sensor::new(I2cDevice::new(&bus), &mut delay)?);
            }
            sensor.as_mut().unwrap().read(&mut delay)
        })();
        if reading.is_err() {
            sensor = None;
        }

        #[cfg(feature = "wifi")]
        if let Ok(ref sample) = reading {
            wifi::observe(sample);
        }

        if !oled_ready {
            oled_ready = oled.init().is_ok();
        }
        if oled_ready {
            oled.clear_buffer();
            display::draw(&mut oled, &reading);
            oled_ready = oled.flush().is_ok();
        }

        ticker.next().await;
    }
}
