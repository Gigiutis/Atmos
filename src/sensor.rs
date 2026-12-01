use bme280::{Configuration, Oversampling, i2c::BME280};
use embedded_hal::{delay::DelayNs, i2c::I2c};

const ADDRESS: u8 = 0x76;

pub struct Reading {
    pub model: &'static str,
    pub temperature_c: f32,
    pub pressure_hpa: f32,
    pub humidity: Option<f32>,
}

pub struct Sensor<I2C> {
    driver: BME280<I2C>,
    model: &'static str,
}

impl<I2C: I2c> Sensor<I2C> {
    pub fn new(mut bus: I2C, delay: &mut impl DelayNs) -> Result<Self, &'static str> {
        let mut id = [0];
        bus.write_read(ADDRESS, &[0xD0], &mut id)
            .map_err(|_| "Sensor I2C error")?;

        let model = match id[0] {
            0x60 => "BME280",
            0x58 => "BMP280",
            _ => return Err("Unknown sensor"),
        };

        let config = Configuration::default()
            .with_temperature_oversampling(Oversampling::Oversampling1X)
            .with_pressure_oversampling(Oversampling::Oversampling1X)
            .with_humidity_oversampling(Oversampling::Oversampling1X);
        let mut driver = BME280::new(bus, ADDRESS);
        driver
            .init_with_config(delay, config)
            .map_err(|_| "Sensor init error")?;

        Ok(Self { driver, model })
    }

    pub fn read(&mut self, delay: &mut impl DelayNs) -> Result<Reading, &'static str> {
        let reading = self
            .driver
            .measure(delay)
            .map_err(|_| "Sensor read error")?;
        Ok(Reading {
            model: self.model,
            temperature_c: reading.temperature,
            pressure_hpa: reading.pressure / 100.0,
            humidity: (self.model == "BME280").then_some(reading.humidity),
        })
    }
}
