# Atmos

Atmos is a Rust environmental monitor for the Raspberry Pi Pico 2 W. An SSD1306 OLED shows temperature, atmospheric pressure, and relative humidity every two seconds. The firmware displays humidity when chip ID `0x60` identifies a BME280. A BMP280 (`0x58`) displays temperature and pressure. Failed sensor reads are retried at the next refresh.

## Wiring

Both modules share I²C0 at 100 kHz.

| Pico 2 W pin | Connect to both modules |
| --- | --- |
| GP0 (physical pin 1) | SDA |
| GP1 (physical pin 2) | SCL |
| GND (physical pin 3) | GND |
| 3V3(OUT) (physical pin 36) | VCC |

The SSD1306 is at `0x3C` and the GY-BME/PM280 is at `0x76`. The display is configured for 128×64 pixels.

## Build and flash on Windows

Back up any files on the Pico that you want to keep before replacing MicroPython with this firmware. Install [Rust](https://rustup.rs/) and [picotool](https://github.com/raspberrypi/picotool/releases), with both on your PATH.

In PowerShell, from the Atmos repository root, run:

```powershell
rustup target add thumbv8m.main-none-eabihf
cargo build --release
picotool uf2 convert --family rp2350-arm-s target/thumbv8m.main-none-eabihf/release/atmos atmos.uf2
```

Hold **BOOTSEL** while connecting the Pico by USB, then copy `atmos.uf2` to the **RP2350** drive. The Pico restarts and the OLED should report the sensor model and measurements.
