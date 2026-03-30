# uro2

A USB HID mouse jiggler for Raspberry Pi Pico (RP2040). Simply plug it in and the mouse cursor will keep moving periodically.  
**DO NOT MISUSE**

## Requirements

- Any RP2040-based board (Raspberry Pi Pico, Adafruit Feather RP2040, etc.)
- USB cable

## Build & Flash

```bash
# First time only
rustup target add thumbv6m-none-eabi
cargo install elf2uf2-rs

# Hold the BOOTSEL button on the Pico, connect via USB, then build and flash
cargo run --release
```

To use probe-rs (picoprobe), switch the `runner` line comment in [.cargo/config.toml](.cargo/config.toml).

## Behavior

After flashing, connect the Pico via USB and it will be recognized as a HID mouse.  
The cursor moves 1 px at a time in the order: right → down → left → up, repeating every few seconds.

## Configuration

Edit the constants at the top of [src/main.rs](src/main.rs).

| Constant | Description | Default |
|----------|-------------|-------|
| `MOVE_INTERVAL_MS` | Movement interval (ms) | `5000` |
| `MOVE_STEP` | Movement amount per step (px) | `1` |
| `MOVE_PATTERN` | Direction pattern | right→down→left→up |
| `DEBUG_LED` | Flash LED on each move | `true` |
| `DEBUG_LED_ON_MS` | LED on duration (ms) | `50` |
| `XTAL_FREQ_HZ` | Crystal oscillator frequency (Hz) | `12_000_000` |

### Using a different board

- **LED pin**: change `pins.gpio25` in `src/main.rs` to the onboard LED pin for your board.
  If your board has no onboard LED, set `DEBUG_LED = false`.
- **Crystal frequency**: change `XTAL_FREQ_HZ` if your board uses a different crystal (most RP2040 boards use 12 MHz).

## License

MIT
