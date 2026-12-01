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
picotool uf2 convert --family rp2350-arm-s target/thumbv8m.main-none-eabihf/release/atmos -t elf atmos.uf2
```

Hold **BOOTSEL** while connecting the Pico by USB, then copy `atmos.uf2` to the **RP2350** drive. The Pico restarts and the OLED should report the sensor model and measurements.

## Phone notifications

The optional `wifi` feature alerts when temperature leaves 18–28 °C or humidity leaves 30–65% RH. Change those limits in `src/wifi.rs`. Atmos sends one alert per change in the out-of-range conditions and rearms once readings return to range. Your Windows PC runs the relay and must be on the same local network as the Pico. The relay forwards messages to ntfy over HTTPS.

1. Install the ntfy app on your phone and subscribe to an ntfy.sh topic. Prefer an access-controlled topic if your account supports it. Public ntfy.sh topics can be read by anyone who knows the name, so use a long random topic name and keep it private if you use a public topic.
2. Run `ipconfig` on Windows and find the IPv4 address for your Wi-Fi adapter.
3. Set the configuration in PowerShell. Replace the example values and leave the relay running. If Windows prompts about firewall access, use the private network option so the Pico can reach the relay.

```powershell
$env:ATMOS_RELAY_IP = '192.168.1.20'
$env:ATMOS_RELAY_TOKEN = [guid]::NewGuid().ToString('N')
$env:ATMOS_NTFY_TOPIC = 'your-ntfy-topic'
# For a protected topic, also set ATMOS_NTFY_TOKEN to your ntfy access token.
$env:ATMOS_WIFI_SSID = 'your-2.4GHz-network'
$env:ATMOS_WIFI_PASSWORD = 'your-Wi-Fi-password'
cargo build --release --locked --features wifi
picotool uf2 convert --family rp2350-arm-s target/thumbv8m.main-none-eabihf/release/atmos -t elf atmos.uf2
py relay.py --bind $env:ATMOS_RELAY_IP
```

Flash the new UF2 using BOOTSEL. Keep the UF2 private because it contains your Wi-Fi credentials and the relay key. The relay key travels over the local network, so run the relay on a trusted network and keep port 8765 local. A standard build without `--features wifi` keeps the OLED monitoring independent of the relay.

The CYW43439 radio files in `firmware/` come from [Embassy's CYW43 firmware directory](https://github.com/embassy-rs/embassy/tree/5776522d99fc5f4e5f54f5befcd6d3d606bb9e09/cyw43-firmware) and are distributed under the included binary license.
