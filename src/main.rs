#![no_std]
#![no_main]

use cortex_m_rt::entry;
use panic_halt as _;

use embedded_hal::digital::OutputPin;
use rp2040_hal::{clocks::init_clocks_and_plls, gpio::Pins, pac, usb::UsbBus, watchdog::Watchdog};

use usb_device::{class_prelude::UsbBusAllocator, device::StringDescriptors, prelude::*};
use usbd_hid::{
    descriptor::{MouseReport, SerializedDescriptor},
    hid_class::HIDClass,
};

// Second-stage bootloader for RP2040
#[unsafe(link_section = ".boot2")]
#[used]
pub static BOOT2: [u8; 256] = rp2040_boot2::BOOT_LOADER_GENERIC_03H;

// ============================================================
// Configuration — edit these constants to adjust behavior
// ============================================================

/// Movement interval in milliseconds
const MOVE_INTERVAL_MS: u64 = 5_000;

/// Movement delta per step (HID delta value, -127 to 127)
const MOVE_STEP: i8 = 1;

/// Crystal oscillator frequency in Hz (12 MHz on Raspberry Pi Pico and most RP2040 boards)
const XTAL_FREQ_HZ: u32 = 12_000_000;

/// Debug LED: when true, the onboard LED flashes briefly on each mouse move.
/// Set to false to disable LED usage entirely (safe for boards without an onboard LED).
const DEBUG_LED: bool = true;

/// LED on duration in milliseconds
const DEBUG_LED_ON_MS: u64 = 50;

/// Movement pattern: (dx, dy) pairs cycled in order
const MOVE_PATTERN: &[(i8, i8)] = &[
    (MOVE_STEP, 0),  // right
    (0, MOVE_STEP),  // down
    (-MOVE_STEP, 0), // left
    (0, -MOVE_STEP), // up
];

// ============================================================

#[entry]
fn main() -> ! {
    let mut pac = pac::Peripherals::take().unwrap();
    let mut watchdog = Watchdog::new(pac.WATCHDOG);

    let clocks = init_clocks_and_plls(
        XTAL_FREQ_HZ,
        pac.XOSC,
        pac.CLOCKS,
        pac.PLL_SYS,
        pac.PLL_USB,
        &mut pac.RESETS,
        &mut watchdog,
    )
    .ok()
    .unwrap();

    let timer = rp2040_hal::Timer::new(pac.TIMER, &mut pac.RESETS, &clocks);

    // Initialize GPIO for debug LED
    let sio = rp2040_hal::Sio::new(pac.SIO);
    let pins = Pins::new(
        pac.IO_BANK0,
        pac.PADS_BANK0,
        sio.gpio_bank0,
        &mut pac.RESETS,
    );
    // Board-specific LED pin: GPIO25 on Raspberry Pi Pico.
    // Change to the appropriate pin for your board (e.g., gpio13 on Adafruit Feather RP2040).
    // If your board has no onboard LED, set DEBUG_LED = false in the config section above.
    let mut led_pin = pins.gpio25.into_push_pull_output();

    let usb_bus = UsbBusAllocator::new(UsbBus::new(
        pac.USBCTRL_REGS,
        pac.USBCTRL_DPRAM,
        clocks.usb_clock,
        true,
        &mut pac.RESETS,
    ));

    // HID polling interval 10ms (mouse uses IN endpoint only)
    let mut hid = HIDClass::new_ep_in(&usb_bus, MouseReport::desc(), 10);

    let mut usb_dev = UsbDeviceBuilder::new(&usb_bus, UsbVidPid(0x1209, 0x0001))
        .strings(&[StringDescriptors::default()
            .manufacturer("uro2")
            .product("uro2 mouse jiggler")
            .serial_number("0001")])
        .unwrap()
        .build();

    let mut pattern_index: usize = 0;

    // State machine states
    enum State {
        /// Waiting for USB enumeration to complete
        WaitingForUsb,
        /// USB configured; send a report immediately then transition to Idle
        SendReport,
        /// Waiting for the next move interval
        Idle { last_move_us: u64 },
        /// Flashing the debug LED after a report was sent
        LedOn {
            led_start_us: u64,
            next_last_move_us: u64,
        },
    }

    let mut state = State::WaitingForUsb;

    loop {
        // Must be called every loop iteration to handle USB handshake
        usb_dev.poll(&mut [&mut hid]);

        state = match state {
            State::WaitingForUsb => {
                if usb_dev.state() == UsbDeviceState::Configured {
                    // Immediately send the first report upon connection
                    State::SendReport
                } else {
                    State::WaitingForUsb
                }
            }

            State::SendReport => {
                // Revert to waiting if the host disconnects mid-send
                if usb_dev.state() != UsbDeviceState::Configured {
                    State::WaitingForUsb
                } else {
                    let (dx, dy) = MOVE_PATTERN[pattern_index];
                    pattern_index = (pattern_index + 1) % MOVE_PATTERN.len();

                    let report = MouseReport {
                        buttons: 0,
                        x: dx,
                        y: dy,
                        wheel: 0,
                        pan: 0,
                    };
                    // Ignore errors when host is not ready
                    let _ = hid.push_input(&report);

                    let now_us = timer.get_counter().ticks();
                    if DEBUG_LED {
                        led_pin.set_high().ok();
                        State::LedOn {
                            led_start_us: now_us,
                            next_last_move_us: now_us,
                        }
                    } else {
                        State::Idle {
                            last_move_us: now_us,
                        }
                    }
                }
            }

            State::Idle { last_move_us } => {
                if usb_dev.state() != UsbDeviceState::Configured {
                    State::WaitingForUsb
                } else {
                    let now_us = timer.get_counter().ticks();
                    if now_us.wrapping_sub(last_move_us) >= MOVE_INTERVAL_MS * 1_000 {
                        State::SendReport
                    } else {
                        State::Idle { last_move_us }
                    }
                }
            }

            State::LedOn {
                led_start_us,
                next_last_move_us,
            } => {
                let now_us = timer.get_counter().ticks();
                if now_us.wrapping_sub(led_start_us) >= DEBUG_LED_ON_MS * 1_000 {
                    led_pin.set_low().ok();
                    State::Idle {
                        last_move_us: next_last_move_us,
                    }
                } else {
                    State::LedOn {
                        led_start_us,
                        next_last_move_us,
                    }
                }
            }
        };
    }
}
