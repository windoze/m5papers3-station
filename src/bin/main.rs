#![no_std]
#![no_main]
#![deny(
    clippy::mem_forget,
    reason = "mem::forget is generally not safe to do with esp_hal types, especially those \
    holding buffers for the duration of a data transfer."
)]
#![deny(clippy::large_stack_frames)]

use embassy_executor::Spawner;
use embassy_time::Instant;
use embassy_time::{Duration, Timer};
use esp_backtrace as _;
use esp_hal::clock::CpuClock;
use esp_hal::delay::Delay;
use esp_hal::gpio::{Input, InputConfig, Level, Output, OutputConfig, Pin, Pull};
use esp_hal::i2c::master::{Config as I2cConfig, I2c, SoftwareTimeout};
use esp_hal::rtc_cntl::Rtc;
use esp_hal::time::Rate;
use esp_hal::timer::timg::TimerGroup;
use lilygo_epd47::{Display, DrawMode, M5PaperS3Pins, PinConfig};
use log::info;

extern crate alloc;

use m5papers3_station::calendar;
use m5papers3_station::gt911::{
    GT911_I2C_ADDR_5D, GT911_I2C_ADDR_14, GT911Builder, NoPin, Orientation,
};
use m5papers3_station::power::power_off_papers3;

// This creates a default app-descriptor required by the esp-idf bootloader.
// For more information see: <https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/system/app_image_format.html#application-description>
esp_bootloader_esp_idf::esp_app_desc!();

#[allow(
    clippy::large_stack_frames,
    reason = "it's not unusual to allocate larger buffers etc. in main"
)]
#[esp_rtos::main]
async fn main(spawner: Spawner) -> ! {
    // generator version: 1.2.0

    esp_println::logger::init_logger_from_env();

    let config = esp_hal::Config::default().with_cpu_clock(CpuClock::max());
    let peripherals = esp_hal::init(config);

    esp_alloc::heap_allocator!(#[esp_hal::ram(reclaimed)] size: 73744);
    {
        let (start, size) = esp_hal::psram::psram_raw_parts(&peripherals.PSRAM);
        if size == 0 {
            panic!(
                "PSRAM not detected/mapped (size=0). M5PaperS3 uses Octal (OPI) PSRAM; \
ensure `ESP_HAL_CONFIG_PSRAM_MODE=octal` (set in `.cargo/config.toml`)."
            );
        }
        unsafe {
            esp_alloc::HEAP.add_region(esp_alloc::HeapRegion::new(
                start,
                size,
                esp_alloc::MemoryCapability::External.into(),
            ));
        }
        info!("PSRAM heap enabled: {} bytes", size);
    }

    let mut rtc = Rtc::new(peripherals.LPWR);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0);

    // Keep the device powered (PaperS3 POWER_HOLD is GPIO44; active low).
    // Matches M5GFX behaviour:
    // - https://github.com/m5stack/M5GFX/blob/53a7184601f3667b030ba141c58b87ce2acfaa2a/src/M5GFX.cpp
    let mut power_hold = Output::new(peripherals.GPIO44, Level::Low, OutputConfig::default());

    info!("Embassy initialized; starting Calendar app");

    // Set up display (M5PaperS3 wiring based on M5GFX Bus_EPD pin config).
    let mut display = Display::new(
        PinConfig::M5PaperS3(M5PaperS3Pins {
            data0: peripherals.GPIO6.degrade(),
            data1: peripherals.GPIO14.degrade(),
            data2: peripherals.GPIO7.degrade(),
            data3: peripherals.GPIO12.degrade(),
            data4: peripherals.GPIO9.degrade(),
            data5: peripherals.GPIO11.degrade(),
            data6: peripherals.GPIO8.degrade(),
            data7: peripherals.GPIO10.degrade(),
            sph: peripherals.GPIO13.degrade(),
            cl: peripherals.GPIO16.degrade(),
            ckv: peripherals.GPIO18.degrade(),
            spv: peripherals.GPIO17.degrade(),
            le: peripherals.GPIO15.degrade(),
            oe: peripherals.GPIO45.degrade(),
            pwr: peripherals.GPIO46.degrade(),
        }),
        peripherals.DMA_CH0,
        peripherals.LCD_CAM,
        peripherals.RMT,
    )
    .expect("Failed to initialize EPD47 display");

    let delay = Delay::new();

    // Initial month: match the current date of this codebase run.
    let mut year: i32 = 2026;
    let mut month: u8 = 2;
    let mut highlight_day: Option<u8> = Some(6);
    let mut updates_since_full_clear: u8 = 0;

    // Do a full clear every N "fast" redraws to reduce ghosting.
    // You can also trigger a manual full refresh with the top-center double-tap.
    const AUTO_FULL_REFRESH_EVERY: u8 = 6;

    // Cold boot: do a stronger clear to remove any factory-demo residue.
    render(&mut display, &delay, year, month, highlight_day, 2);
    info!("initial render finished; init touch");
    info!(
        "gestures: tap left/right to change month; top-center double-tap full refresh; bottom-right double-tap power off"
    );

    // Configure the touch INT line as an input early. This avoids the pin
    // floating in a potentially problematic state, and matches M5Unified's
    // usage of GPIO48 as the touch wakeup pin.
    let _touch_int = Input::new(
        peripherals.GPIO48,
        InputConfig::default().with_pull(Pull::Up),
    );

    // Touch (GT911) on I2C1: SDA=GPIO41, SCL=GPIO42 (from M5GFX autodetect).
    info!("init I2C1 for GT911 (SDA=GPIO41, SCL=GPIO42)");
    let i2c_cfg = I2cConfig::default()
        .with_frequency(Rate::from_khz(400))
        .with_software_timeout(SoftwareTimeout::Transaction(
            esp_hal::time::Duration::from_millis(25),
        ));
    let mut i2c = I2c::new(peripherals.I2C1, i2c_cfg)
        .expect("Failed to init I2C1")
        .with_sda(peripherals.GPIO41.degrade())
        .with_scl(peripherals.GPIO42.degrade());

    info!("probing GT911 on I2C1");
    let touch_addr = detect_gt911_addr(&mut i2c);

    // TODO: Spawn tasks if needed
    let _ = spawner;

    if touch_addr == 0 {
        loop {
            Timer::after(Duration::from_secs(60)).await;
        }
    }

    let mut touch = GT911Builder::new(i2c, NoPin, delay)
        .address(touch_addr)
        .size(Display::WIDTH, Display::HEIGHT)
        // M5GFX config for PaperS3 uses x_max=539 y_max=959 offset_rotation=1,
        // meaning the raw touch coordinates are rotated relative to our
        // 960x540 framebuffer. This mapping yields x in 0..960 and y in 0..540.
        .orientation(Orientation::Portrait)
        .build();

    // Best-effort read to confirm bus is alive.
    if let Ok(pid) = touch.read_product_id() {
        info!("GT911 product id: {:#x?}", pid);
    }

    let mut shutdown_armed_until: Option<Instant> = None;
    let mut refresh_armed_until: Option<Instant> = None;
    let mut last_touch_error_log: Option<Instant> = None;

    loop {
        // If shutdown is armed and the confirmation window elapsed, disarm.
        if shutdown_armed_until.is_some_and(|deadline| Instant::now() > deadline) {
            shutdown_armed_until = None;
        }
        if refresh_armed_until.is_some_and(|deadline| Instant::now() > deadline) {
            refresh_armed_until = None;
        }

        match touch.read_touch() {
            Ok(Some(tp)) => {
                info!("touch id={} x={} y={} size={}", tp.id, tp.x, tp.y, tp.size);
                last_touch_error_log = None;

                // Bottom-right corner: double-tap to power off.
                // This avoids accidental shutdowns during month navigation.
                if is_power_off_hotspot(tp.x, tp.y) {
                    let now = Instant::now();
                    match shutdown_armed_until {
                        Some(deadline) if now <= deadline => {
                            info!("Power off confirmed");
                            display.power_off();
                            Timer::after(Duration::from_millis(50)).await;
                            power_off_papers3(&mut power_hold, &delay, &mut rtc);
                        }
                        _ => {
                            info!("Power off armed (tap again within 2s to confirm)");
                            shutdown_armed_until = Some(now + Duration::from_secs(2));
                            Timer::after(Duration::from_millis(300)).await;
                            continue;
                        }
                    }
                }

                // Top-center: full refresh (panel clear + redraw) on double-tap.
                if is_full_refresh_hotspot(tp.x, tp.y) {
                    let now = Instant::now();
                    match refresh_armed_until {
                        Some(deadline) if now <= deadline => {
                            info!("Full refresh confirmed");
                            refresh_armed_until = None;
                            shutdown_armed_until = None;
                            updates_since_full_clear = 0;
                            render(&mut display, &delay, year, month, highlight_day, 1);
                            Timer::after(Duration::from_millis(600)).await;
                            continue;
                        }
                        _ => {
                            info!("Full refresh armed (tap again within 2s to confirm)");
                            refresh_armed_until = Some(now + Duration::from_secs(2));
                            Timer::after(Duration::from_millis(300)).await;
                            continue;
                        }
                    }
                }

                // Any other touch cancels pending confirmations.
                shutdown_armed_until = None;
                refresh_armed_until = None;

                // Simple navigation:
                // - touch left half -> previous month
                // - touch right half -> next month
                if tp.x < (Display::WIDTH / 2) {
                    prev_month(&mut year, &mut month);
                } else {
                    next_month(&mut year, &mut month);
                }
                highlight_day = None;
                updates_since_full_clear = updates_since_full_clear.saturating_add(1);
                let clear_passes = if updates_since_full_clear >= AUTO_FULL_REFRESH_EVERY {
                    info!(
                        "auto full refresh after {} updates",
                        updates_since_full_clear
                    );
                    updates_since_full_clear = 0;
                    1
                } else {
                    0
                };
                render(&mut display, &delay, year, month, highlight_day, clear_passes);

                // Debounce (avoid multiple redraws for a single touch)
                Timer::after(Duration::from_millis(600)).await;
            }
            Ok(None) => {
                Timer::after(Duration::from_millis(150)).await;
            }
            Err(err) => {
                // Don't spam logs if the bus is unhappy; print at most ~1/sec.
                let now = Instant::now();
                if last_touch_error_log.is_none_or(|t| now > t + Duration::from_secs(1)) {
                    info!("GT911 read error: {:?}", err);
                    last_touch_error_log = Some(now);
                }
                Timer::after(Duration::from_millis(200)).await;
            }
        }
    }

    // for inspiration have a look at the examples at https://github.com/esp-rs/esp-hal/tree/esp-hal-v1.0.0/examples
}

fn is_power_off_hotspot(x: u16, y: u16) -> bool {
    // Rough bottom-right corner hotspot.
    // Screen is 960x540; keep it small to avoid accidental taps.
    const HOTSPOT_W: u16 = 140;
    const HOTSPOT_H: u16 = 80;
    x >= (Display::WIDTH - HOTSPOT_W) && y >= (Display::HEIGHT - HOTSPOT_H)
}

fn is_full_refresh_hotspot(x: u16, y: u16) -> bool {
    // Top-center hotspot to trigger a full refresh (clear + redraw).
    // Kept small and requires a double-tap to avoid accidental activation.
    const HOTSPOT_W: u16 = 260;
    const HOTSPOT_H: u16 = 90;
    let x0 = (Display::WIDTH / 2).saturating_sub(HOTSPOT_W / 2);
    let x1 = (Display::WIDTH / 2).saturating_add(HOTSPOT_W / 2);
    x >= x0 && x <= x1 && y <= HOTSPOT_H
}

fn render(
    display: &mut Display<'_>,
    delay: &Delay,
    year: i32,
    month: u8,
    highlight_day: Option<u8>,
    clear_passes: u8,
) {
    info!("rendering {}-{:02}", year, month);

    info!("powering on panel");
    display.power_on();
    delay.delay_millis(10);
    info!("panel powered on");

    if clear_passes > 0 {
        info!("clearing panel (full refresh) passes={}", clear_passes);
        for i in 0..clear_passes {
            info!("clear pass {}/{}", i + 1, clear_passes);
            display.clear().expect("clear failed");
        }
    }

    info!("drawing framebuffer");
    calendar::draw_month(display, year, month, highlight_day).expect("draw failed");
    info!("flushing to panel");
    display.flush(DrawMode::BlackOnWhite).expect("flush failed");
    info!("flush done; settling before power-off");
    delay.delay_millis(10);
    info!("powering off panel");

    display.power_off();
    info!("panel powered off");
}

fn next_month(year: &mut i32, month: &mut u8) {
    if *month >= 12 {
        *month = 1;
        *year += 1;
    } else {
        *month += 1;
    }
}

fn prev_month(year: &mut i32, month: &mut u8) {
    if *month <= 1 {
        *month = 12;
        *year -= 1;
    } else {
        *month -= 1;
    }
}

fn detect_gt911_addr(i2c: &mut I2c<'_, esp_hal::Blocking>) -> u8 {
    for addr in [GT911_I2C_ADDR_5D, GT911_I2C_ADDR_14] {
        info!("probe GT911 @0x{:02X}", addr);
        match read_gt911_product_id(i2c, addr) {
            Ok(pid) => {
                info!(
                    "GT911 product id @0x{:02X}: {:02x} {:02x} {:02x} {:02x}",
                    addr, pid[0], pid[1], pid[2], pid[3]
                );
                return addr;
            }
            Err(err) => {
                info!("GT911 probe @0x{:02X} failed: {:?}", addr, err);
            }
        }
    }

    info!("GT911 not detected at 0x5D or 0x14; continuing without touch");
    0
}

fn read_gt911_product_id(
    i2c: &mut I2c<'_, esp_hal::Blocking>,
    addr: u8,
) -> Result<[u8; 4], esp_hal::i2c::master::Error> {
    let product_id_reg: u16 = 0x8140;
    let tx_buf: [u8; 2] = [(product_id_reg >> 8) as u8, (product_id_reg & 0xFF) as u8];
    let mut rx_buf: [u8; 4] = [0; 4];
    i2c.write_read(addr, &tx_buf, &mut rx_buf)?;
    Ok(rx_buf)
}
