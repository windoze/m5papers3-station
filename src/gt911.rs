//! GT911 Capacitive Touch Controller Driver (no_std)
//!
//! Minimal GT911 implementation based on:
//! `/Users/chenxu/repos/esp-hal-maze-runner/src/gt911.rs`

use embedded_hal::{
    delay::DelayNs,
    digital::{ErrorType, OutputPin},
    i2c::{I2c, SevenBitAddress},
};

pub const GT911_I2C_ADDR_5D: u8 = 0x5d;
pub const GT911_I2C_ADDR_14: u8 = 0x14;

/// A dummy pin type for when a pin is not provided / not connected.
#[derive(Clone, Copy, Debug)]
pub struct NoPin;

impl ErrorType for NoPin {
    type Error = core::convert::Infallible;
}

impl OutputPin for NoPin {
    fn set_low(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn set_high(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Documented registers of the device
#[allow(dead_code)]
#[repr(u16)]
#[derive(Debug, Clone, Copy)]
enum Reg {
    ProductId = 0x8140,
    PointInfo = 0x814E,
    Point1 = 0x814F,
}

/// Represents the orientation of the device
#[allow(dead_code)]
#[derive(Copy, Clone, Debug)]
pub enum Orientation {
    Portrait,
    Landscape,
    InvertedPortrait,
    InvertedLandscape,
}

/// Represents the dimensions of the device
#[derive(Copy, Clone, Debug)]
pub struct Dimension {
    pub height: u16,
    pub width: u16,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TouchPoint {
    pub id: u8,
    pub x: u16,
    pub y: u16,
    pub size: u16,
}

#[derive(Clone, Debug)]
pub struct GT911Builder<I2C, RST, INT, DELAY>
where
    I2C: I2c<SevenBitAddress>,
    RST: OutputPin,
    INT: OutputPin,
    DELAY: DelayNs,
{
    address: u8,
    i2c: I2C,
    reset_pin: RST,
    int_pin: Option<INT>,
    delay: DELAY,
    orientation: Orientation,
    size: Dimension,
}

impl<I2C, RST, DELAY> GT911Builder<I2C, RST, NoPin, DELAY>
where
    I2C: I2c<SevenBitAddress>,
    RST: OutputPin,
    DELAY: DelayNs,
{
    pub fn new(i2c: I2C, reset_pin: RST, delay: DELAY) -> Self {
        Self {
            address: GT911_I2C_ADDR_5D,
            i2c,
            reset_pin,
            int_pin: None,
            delay,
            orientation: Orientation::Landscape,
            size: Dimension {
                height: 480,
                width: 800,
            },
        }
    }
}

impl<I2C, RST, INT, DELAY> GT911Builder<I2C, RST, INT, DELAY>
where
    I2C: I2c<SevenBitAddress>,
    RST: OutputPin,
    INT: OutputPin,
    DELAY: DelayNs,
{
    pub fn address(mut self, address: u8) -> Self {
        self.address = address;
        self
    }

    pub fn orientation(mut self, orientation: Orientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn size(mut self, width: u16, height: u16) -> Self {
        self.size = Dimension { height, width };
        self
    }

    /// Set the INT pin for proper I2C address selection during reset.
    /// - INT LOW during reset → address 0x5D
    /// - INT HIGH during reset → address 0x14
    #[allow(dead_code)]
    pub fn int_pin<NewInt: OutputPin>(
        self,
        int_pin: NewInt,
    ) -> GT911Builder<I2C, RST, NewInt, DELAY> {
        GT911Builder {
            address: self.address,
            i2c: self.i2c,
            reset_pin: self.reset_pin,
            int_pin: Some(int_pin),
            delay: self.delay,
            orientation: self.orientation,
            size: self.size,
        }
    }

    pub fn build(self) -> GT911<I2C, RST, INT, DELAY> {
        GT911 {
            address: self.address,
            i2c: self.i2c,
            reset_pin: self.reset_pin,
            int_pin: self.int_pin,
            delay: self.delay,
            orientation: self.orientation,
            size: self.size,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GT911<I2C, RST, INT, DELAY>
where
    I2C: I2c<SevenBitAddress>,
    RST: OutputPin,
    INT: OutputPin,
    DELAY: DelayNs,
{
    address: u8,
    i2c: I2C,
    reset_pin: RST,
    int_pin: Option<INT>,
    delay: DELAY,
    orientation: Orientation,
    size: Dimension,
}

#[allow(dead_code)]
impl<I2C, RST, INT, DELAY> GT911<I2C, RST, INT, DELAY>
where
    I2C: I2c<SevenBitAddress>,
    RST: OutputPin,
    INT: OutputPin,
    DELAY: DelayNs,
{
    /// Reset the GT911 touch controller.
    ///
    /// The reset sequence follows the GT911 datasheet timing:
    /// 1. Set INT pin LOW (to select address 0x5D) if available
    /// 2. Assert reset (LOW) for at least 10ms
    /// 3. Release reset (HIGH)
    /// 4. Wait 5ms then release INT pin
    /// 5. Wait at least 50ms for the controller to initialize
    ///
    /// The I2C address is determined by the INT pin state during reset:
    /// - INT LOW during reset → address 0x5D
    /// - INT HIGH during reset → address 0x14
    pub fn reset(&mut self) -> Result<(), <RST as embedded_hal::digital::ErrorType>::Error> {
        if let Some(ref mut int_pin) = self.int_pin {
            let _ = int_pin.set_low();
        }

        self.reset_pin.set_low()?;
        self.delay.delay_ms(20);

        self.reset_pin.set_high()?;
        self.delay.delay_ms(5);

        if let Some(ref mut int_pin) = self.int_pin {
            let _ = int_pin.set_high();
        }

        self.delay.delay_ms(100);
        Ok(())
    }

    /// Read the product ID from the GT911.
    /// The return bytes should be ASCII for "911".
    pub fn read_product_id(
        &mut self,
    ) -> Result<[u8; 4], <I2C as embedded_hal::i2c::ErrorType>::Error> {
        let mut rx_buf: [u8; 4] = [0; 4];

        let product_id_reg: u16 = Reg::ProductId as u16;
        let tx_buf: [u8; 2] = [(product_id_reg >> 8) as u8, (product_id_reg & 0xFF) as u8];

        self.i2c.write_read(self.address, &tx_buf, &mut rx_buf)?;
        Ok(rx_buf)
    }

    pub fn read_touch(
        &mut self,
    ) -> Result<Option<TouchPoint>, <I2C as embedded_hal::i2c::ErrorType>::Error> {
        let point_info_reg: u16 = Reg::PointInfo as u16;
        let tx_buf: [u8; 2] = [(point_info_reg >> 8) as u8, (point_info_reg & 0xFF) as u8];

        let mut rx_buf: [u8; 1] = [0xFF];
        self.i2c.write_read(self.address, &tx_buf, &mut rx_buf)?;

        let point_info = rx_buf[0];
        let buffer_status = point_info >> 7 & 1u8;
        let touches = point_info & 0x7;

        let is_touched: bool = buffer_status == 1 && touches > 0;

        let tp = if is_touched {
            Some(self.read_touch_point(Reg::Point1 as u16)?)
        } else {
            None
        };

        // Reset point_info register after reading it
        let tx_buf: [u8; 3] = [
            (point_info_reg >> 8) as u8,
            (point_info_reg & 0xFF) as u8,
            0u8,
        ];
        self.i2c.write(self.address, &tx_buf)?;

        Ok(tp)
    }

    pub fn read_touch_point(
        &mut self,
        point_register: u16,
    ) -> Result<TouchPoint, <I2C as embedded_hal::i2c::ErrorType>::Error> {
        let tx_buf: [u8; 2] = [(point_register >> 8) as u8, (point_register & 0xFF) as u8];

        let mut rx_buf: [u8; 7] = [0; 7];
        self.i2c.write_read(self.address, &tx_buf, &mut rx_buf)?;

        let id: u8 = rx_buf[0];
        let mut x: u16 = rx_buf[1] as u16 + ((rx_buf[2] as u16) << 8);
        let mut y: u16 = rx_buf[3] as u16 + ((rx_buf[4] as u16) << 8);
        let size: u16 = rx_buf[5] as u16 + ((rx_buf[6] as u16) << 8);

        match self.orientation {
            Orientation::Landscape => {}
            Orientation::Portrait => {
                let tmp: u16 = x;
                x = y;
                y = self.size.height - tmp;
            }
            Orientation::InvertedLandscape => {
                x = self.size.width - x;
                y = self.size.height - y;
            }
            Orientation::InvertedPortrait => {
                let tmp: u16 = x;
                x = self.size.width - y;
                y = tmp;
            }
        }

        Ok(TouchPoint { id, x, y, size })
    }
}
