use esp32c3IO::gpio::Pin;
use esp32c3IO::simple_timer::{get_cycle_count, ms_passed};
use crate::database::FLASH_DB;
use crate::door::DOOR;

/// The amount of time it takes to read all 35 bits (plus a little extra for safety)
const WIEGAND_READ_TIME_MS: u32 = 85;

/// Instance of the Wiegand reader
pub static mut WIEGAND_STATE: WiegandBuffer = WiegandBuffer::new();

/// Implementation of a Wiegand-based HID Corporate 1000 keycard reader
pub struct WiegandBuffer {
    pub data: u64,
    pub count: u8,
    pub reading: bool,
    start_clock_cycle: u32,
}

impl WiegandBuffer {
    pub const fn new() -> Self {
        Self {
            data: 0,
            count: 0,
            reading: false,
            start_clock_cycle: 0
        }
    }

    /// Pushed by the interrupt
    #[inline(always)]
    #[allow(static_mut_refs)]
    pub fn push_bit(&mut self, bit: u64) {
        self.data = (self.data << 1) | (bit & 1);
        self.count += 1;
        if !self.reading {
            // Store starting cycle
            self.start_clock_cycle = get_cycle_count();
            self.reading = true;
            return;
        }

        // Check if the card has been fully read
        if self.is_finished_reading() {
            if self.valid_input() {
                let card_number = self.card_number();
                if unsafe { FLASH_DB.contains_value(card_number).unwrap() } {
                    // Open the door
                    unsafe {
                        DOOR.open_door();
                    }
                } else {
                    // TODO Denied lights / buzzer sequence
                }
            }
            self.reset();
        }
    }

    /// Reset called when the card is finished being read
    #[inline(always)]
    pub fn reset(&mut self) {
        self.data = 0;
        self.count = 0;
        self.reading = false;
    }

    /// Tests to see fi the correct number of bits has been read
    #[inline(always)]
    pub fn valid_input(&self) -> bool {
        self.count == 35
    }

    /// Extracts the 20-bit card number (bits 15–34).
    #[inline(always)]
    pub fn card_number(&self) -> u32 {
        ((self.data >> 1) & 0xFFFFF) as u32
    }

    /// If 85ms has passed since the first bit reading
    #[inline(always)]
    pub(crate) fn is_finished_reading(&self) -> bool {
        ms_passed(self.start_clock_cycle, get_cycle_count()) >= WIEGAND_READ_TIME_MS
    }

    /// Sets the red LED to either high or low
    pub fn set_red_led(&self, high: bool) {
        let mut pin = Pin::get_existing_output_pin(4);
        pin.set_high(high);
    }

    /// Sets the green LED to either high or low
    pub fn set_green_led(&self, high: bool) {
        let mut pin = Pin::get_existing_output_pin(3);
        pin.set_high(high);
    }

    /// Sets the buzzer to either high or low
    pub fn set_buzzer(&self, high: bool) {
        let mut pin = Pin::get_existing_output_pin(6);
        pin.set_high(high);
    }
}

#[allow(static_mut_refs)]
pub fn init_card_reader() {
    // Low pin gets pulled down to zero when a bit is 0. Normally high
    let mut low_pin = Pin::new(0, false, false);
    low_pin.set_interrupt(
        None,
        Some(|_pin: u8| {
            unsafe {
                WIEGAND_STATE.push_bit(0);
            }
        })
    );

    // Low pin gets pulled down to zero when a bit is 1. Norm0x1234_5678ally high
    let mut high_pin = Pin::new(1, false, false);
    high_pin.set_interrupt(
        None,
        Some(|_pin: u8| {
            unsafe {
                WIEGAND_STATE.push_bit(1);
            }
        }),
    );

    // Init Buzzer
    let _buzzer_pin = Pin::new(6, true, false);

    // Init LEDs
    let _green_led_pin = Pin::new(3, true, false);
    let _red_led_pin = Pin::new(4, true, false);
}