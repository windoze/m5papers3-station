use embedded_graphics::pixelcolor::BinaryColor;
use embedded_graphics::pixelcolor::Gray4;
use embedded_graphics::{
    image::GetPixel,
    mono_font::MonoFont,
    mono_font::ascii::{FONT_7X13_BOLD, FONT_9X15_BOLD, FONT_10X20},
    prelude::*,
    primitives::{Line, PrimitiveStyle, Rectangle},
};

use lilygo_epd47::Display;

pub fn draw_month(
    display: &mut Display<'_>,
    year: i32,
    month: u8,
    highlight_day: Option<u8>,
) -> Result<(), lilygo_epd47::Error> {
    // We want a fast "clear" for the next frame, not the full panel clear
    // routine (`Display::clear()`).
    display.fill(0xF)?;

    let header = header_text(year, month);
    draw_scaled_text(
        display,
        &header,
        Point::new(24, 8),
        &FONT_10X20,
        2,
        Gray4::new(0x0),
    )?;

    // Layout
    let grid_origin = Point::new(24, 90);
    let cell_w: i32 = 131;
    let cell_h: i32 = 70;
    let grid_w: i32 = cell_w * 7;
    let grid_h: i32 = cell_h * 6;

    // Weekday labels
    let label_y = grid_origin.y - (13 * 2) - 4;
    for (col, label) in ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
        .into_iter()
        .enumerate()
    {
        let x = grid_origin.x + col as i32 * cell_w + 8;
        draw_scaled_text(
            display,
            label,
            Point::new(x, label_y),
            &FONT_7X13_BOLD,
            2,
            Gray4::new(0x0),
        )?;
    }

    // Grid lines
    let grid_style = PrimitiveStyle::with_stroke(Gray4::new(0x0), 2);
    Rectangle::new(grid_origin, Size::new(grid_w as u32, grid_h as u32))
        .into_styled(grid_style)
        .draw(display)?;

    for col in 1..7 {
        let x = grid_origin.x + col * cell_w;
        Line::new(
            Point::new(x, grid_origin.y),
            Point::new(x, grid_origin.y + grid_h),
        )
        .into_styled(grid_style)
        .draw(display)?;
    }
    for row in 1..6 {
        let y = grid_origin.y + row * cell_h;
        Line::new(
            Point::new(grid_origin.x, y),
            Point::new(grid_origin.x + grid_w, y),
        )
        .into_styled(grid_style)
        .draw(display)?;
    }

    // Days
    let first_weekday = weekday_of_date(year, month, 1) as i32; // 0=Sun .. 6=Sat
    let dim = days_in_month(year, month) as i32;

    for row in 0..6 {
        for col in 0..7 {
            let idx = row * 7 + col;
            let day = idx - first_weekday + 1;
            if day < 1 || day > dim {
                continue;
            }

            let cell_top_left =
                Point::new(grid_origin.x + col * cell_w, grid_origin.y + row * cell_h);

            let is_highlight = highlight_day == Some(day as u8);
            if is_highlight {
                Rectangle::new(
                    cell_top_left + Point::new(1, 1),
                    Size::new((cell_w - 2) as u32, (cell_h - 2) as u32),
                )
                .into_styled(PrimitiveStyle::with_fill(Gray4::new(0x0)))
                .draw(display)?;
            }

            let mut day_buf = [0u8; 2];
            let day_str = u8_to_str(day as u8, &mut day_buf);
            draw_scaled_text(
                display,
                day_str,
                cell_top_left + Point::new(10, 10),
                &FONT_9X15_BOLD,
                2,
                if is_highlight {
                    Gray4::new(0xF)
                } else {
                    Gray4::new(0x0)
                },
            )?;
        }
    }

    Ok(())
}

fn draw_scaled_text(
    display: &mut Display<'_>,
    text: &str,
    position: Point,
    font: &MonoFont<'_>,
    scale: u32,
    color: Gray4,
) -> Result<(), lilygo_epd47::Error> {
    if scale == 0 {
        return Ok(());
    }

    let glyphs_per_row = font.image.size().width / font.character_size.width;
    if glyphs_per_row == 0 {
        return Ok(());
    }

    let scale_i32 = scale as i32;
    let mut cursor_x = position.x;

    for c in text.chars() {
        // Compute glyph origin in the font atlas. This is basically the same logic as
        // `MonoFont::glyph()` (which is crate-private in embedded-graphics).
        let glyph_index = font.glyph_mapping.index(c) as u32;
        let row = glyph_index / glyphs_per_row;
        let col = glyph_index - (row * glyphs_per_row);
        let glyph_x0 = (col * font.character_size.width) as i32;
        let glyph_y0 = (row * font.character_size.height) as i32;

        for gy in 0..(font.character_size.height as i32) {
            for gx in 0..(font.character_size.width as i32) {
                let p = Point::new(glyph_x0 + gx, glyph_y0 + gy);
                let on = font.image.pixel(p) == Some(BinaryColor::On);
                if !on {
                    continue;
                }

                // Scale each "on" pixel into a scale×scale block on the target.
                let base_x = cursor_x + gx * scale_i32;
                let base_y = position.y + gy * scale_i32;
                for sy in 0..scale_i32 {
                    for sx in 0..scale_i32 {
                        display.set_pixel(
                            (base_x + sx) as u16,
                            (base_y + sy) as u16,
                            color.luma(),
                        )?;
                    }
                }
            }
        }

        cursor_x += (font.character_size.width as i32 + font.character_spacing as i32) * scale_i32;
    }

    Ok(())
}

fn header_text(year: i32, month: u8) -> alloc::string::String {
    alloc::format!("{} {}", month_name(month), year)
}

fn month_name(month: u8) -> &'static str {
    match month {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "?",
    }
}

fn u8_to_str(n: u8, buf: &mut [u8; 2]) -> &str {
    let (len, bytes) = if n >= 10 {
        (2, [b'0' + (n / 10), b'0' + (n % 10)])
    } else {
        (1, [b'0' + n, 0])
    };

    buf.copy_from_slice(&bytes);
    // Safety: we only write ASCII digits.
    unsafe { core::str::from_utf8_unchecked(&buf[..len]) }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(year) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Returns weekday for Gregorian calendar as `0=Sun .. 6=Sat`.
fn weekday_of_date(year: i32, month: u8, day: u8) -> u8 {
    // Zeller's congruence for Gregorian calendar.
    let mut m = month as i32;
    let mut y = year;
    if m < 3 {
        m += 12;
        y -= 1;
    }

    let q = day as i32;
    let k = y % 100;
    let j = y / 100;

    // h: 0=Sat, 1=Sun, 2=Mon, ..., 6=Fri
    let h = (q + (13 * (m + 1)) / 5 + k + (k / 4) + (j / 4) + (5 * j)) % 7;

    // Convert to 0=Sun .. 6=Sat
    ((h + 6) % 7) as u8
}
