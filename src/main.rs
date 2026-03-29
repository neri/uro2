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

/// Debug LED: when true, the onboard LED (GPIO25) flashes briefly on each mouse move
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
        12_000_000u32,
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

    let mut last_move_us: u64 = timer.get_counter().ticks();
    let mut pattern_index: usize = 0;

    loop {
        // Must be called every loop iteration to handle USB handshake
        usb_dev.poll(&mut [&mut hid]);

        // Do not send reports until USB enumeration is complete
        if usb_dev.state() != UsbDeviceState::Configured {
            last_move_us = timer.get_counter().ticks();
            continue;
        }

        let now_us: u64 = timer.get_counter().ticks();
        if now_us.wrapping_sub(last_move_us) >= MOVE_INTERVAL_MS * 1_000 {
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

            // Debug LED: flash briefly
            if DEBUG_LED {
                led_pin.set_high().ok();
                // Keep polling USB while waiting so the connection stays alive
                let led_start = timer.get_counter().ticks();
                while timer.get_counter().ticks().wrapping_sub(led_start) < DEBUG_LED_ON_MS * 1_000
                {
                    usb_dev.poll(&mut [&mut hid]);
                }
                led_pin.set_low().ok();
            }

            last_move_us = timer.get_counter().ticks();
        }
    }
}
