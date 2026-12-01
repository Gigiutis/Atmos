use core::fmt::Write;

use embedded_graphics::{
    mono_font::{MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::BinaryColor,
    prelude::*,
    text::Text,
};
use heapless::String;

use crate::sensor::Reading;

pub fn draw(target: &mut impl DrawTarget<Color = BinaryColor>, reading: &Result<Reading, &str>) {
    let mut title = String::<21>::new();
    let mut temperature = String::<21>::new();
    let mut pressure = String::<21>::new();
    let mut humidity = String::<21>::new();

    match reading {
        Ok(reading) => {
            let _ = write!(title, "Atmos {}", reading.model);
            let _ = write!(temperature, "Temp: {:.1} C", reading.temperature_c);
            let _ = write!(pressure, "Pres: {:.1} hPa", reading.pressure_hpa);
            if let Some(value) = reading.humidity {
                let _ = write!(humidity, "RH: {value:.1}%");
            }
        }
        Err(message) => {
            let _ = title.push_str("Atmos");
            let _ = temperature.push_str(message);
            let _ = pressure.push_str("Retrying...");
        }
    }

    let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    for (y, line) in [
        (11, title),
        (26, temperature),
        (41, pressure),
        (56, humidity),
    ] {
        let _ = Text::new(line.as_str(), Point::new(0, y), style).draw(target);
    }
}
