#![no_std]
#![no_main]

mod card_reader;
mod door;
mod wifi;
mod database;

use embassy_executor::{task, Spawner};
use embassy_time::{Duration, Timer};
use crate::card_reader::init_card_reader;
use crate::door::{DOOR, init_door};
use crate::wifi::init_wifi;

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[esp_hal::main]
async fn main(spawner: Spawner) {
    // Init GPIO clocks
    esp32c3IO::gpio::gpio_init();

    // Init database
    unsafe { database::FLASH_DB.init().unwrap() };

    // Init card reader
    init_card_reader();

    // Init door
    init_door();

    // Check door task
    spawner.spawn(check_door().unwrap());

    // Init Networking
    init_wifi(spawner).await;
}

#[allow(static_mut_refs)]
#[task]
async fn check_door() {
    loop {
        // Check if the door needs to be locked
        Timer::after(Duration::from_secs(1)).await;
        unsafe {
            DOOR.check_door();
        }
    }
}