//! Power / shutdown helpers for M5PaperS3.
//!
//! M5PaperS3 uses GPIO44 as the "PWROFF_PULSE" / power-hold line.
//! The M5Stack Arduino stack (M5Unified/M5GFX) keeps it LOW to stay powered,
//! and during `M5.Power.powerOff()` it toggles this pin several times to
//! request a full power-off.
//!
//! References (for the exact pin and pulse behavior):
//! - M5GFX autodetect sets GPIO44 LOW ("PWROFF_PULSE_PIN"):
//!   https://github.com/m5stack/M5GFX/blob/53a7184601f3667b030ba141c58b87ce2acfaa2a/src/M5GFX.cpp
//! - M5Unified `Power_Class::_powerOff` pulses the `power_hold` pin:
//!   https://github.com/m5stack/M5Unified/blob/a6256725481f1bc366655fa48cf03b6095e30ad1/src/utility/Power_Class.cpp

use esp_hal::{delay::Delay, gpio::Output, rtc_cntl::Rtc};

/// Best-effort full power-off sequence for M5PaperS3.
///
/// Notes:
/// - This mirrors the pulse loop used in M5Unified. If the board successfully
///   powers off, this function will never return because the CPU loses power.
/// - If the pulse doesn't cut power (e.g. hardware revision differences), we
///   fall back to deep-sleep to minimize power draw.
pub fn power_off_papers3(power_hold: &mut Output<'_>, delay: &Delay, rtc: &mut Rtc<'_>) -> ! {
    // M5Unified pulses 5 times, 50ms per half-cycle.
    for _ in 0..5 {
        power_hold.set_low();
        delay.delay_millis(50);
        power_hold.set_high();
        delay.delay_millis(50);
    }

    // Fallback if power didn't cut: deep sleep forever.
    rtc.sleep_deep(&[])
}
