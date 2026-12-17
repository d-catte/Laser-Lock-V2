use esp32c3IO::gpio::Pin;
use esp32c3IO::simple_timer::{get_cycle_count, ms_passed};

/// The solenoid for locking the door
const SOLENOID_PIN: u8 = 7;

/// The door will stay unlocked for 10s
const MAX_DOOR_OPEN_MS: u32 = 10 * 1000;

/// Instance of the Wiegand reader
pub static mut DOOR: Door = Door::new();

pub struct Door {
    clock_cycle_opened: u32,
    open: bool
}

impl Door {
    pub const fn new() -> Self {
        Self {
            clock_cycle_opened: 0,
            open: false
        }
    }

    /// Opens or closes the door
    pub fn open_door(&mut self) {
        self.open = true;
        self.clock_cycle_opened = get_cycle_count();
        let mut solenoid_pin = Pin::get_existing_output_pin(SOLENOID_PIN);
        solenoid_pin.set_high(true);
    }

    /// Checks if 15s has passed to relock the door
    pub fn check_door(&mut self) {
        if self.open && ms_passed(self.clock_cycle_opened, get_cycle_count()) >= MAX_DOOR_OPEN_MS {
            // Close door
            self.open = false;
            let mut solenoid_pin = Pin::get_existing_output_pin(SOLENOID_PIN);
            solenoid_pin.set_high(false);
        }
    }
}

/// Sets up the solenoid pin
pub fn init_door() {
    let _solenoid_pin = Pin::new(SOLENOID_PIN, true, false);
}

