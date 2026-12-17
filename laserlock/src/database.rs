use esp32c3IO::flash::{get_sector_from_address, SECTOR_SIZE, STARTING_FLASH_ADDRESS, MAX_FLASH_ADDRESS, read_flash, write_sector, esp_rom_spiflash_erase_sector};

const DB_MAGIC: u32 = 0xDB5F_C301;
const HEADER_WORDS: usize = 4; // magic, epoch, count, reserved/cycle
const MAX_WORDS_PER_SECTOR: usize = (SECTOR_SIZE as usize) / 4; // 1024 u32s
const MAX_ENTRIES: usize = (MAX_WORDS_PER_SECTOR - HEADER_WORDS) / 2; // 510 (index, value) pairs

const FIRST_SECTOR: u32 = get_sector_from_address(STARTING_FLASH_ADDRESS); // 768
const LAST_SECTOR: u32 = get_sector_from_address(MAX_FLASH_ADDRESS); // 1023
const NUM_SECTORS: u32 = LAST_SECTOR - FIRST_SECTOR + 1; // 256

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DbEntry {
    pub index: u32,
    pub value: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbError {
    Flash(i32),
    NotFound,
    Full,
    BufferTooSmall,
}

impl From<i32> for DbError {
    fn from(code: i32) -> Self {
        DbError::Flash(code)
    }
}

pub struct FlashDb {
    active_sector: Option<u32>,
    epoch: u32,
    /// Optional per-sector write/erase rotation cursor
    next_sector_offset: u32,
}

impl FlashDb {
    pub const fn new() -> Self {
        Self {
            active_sector: None,
            epoch: 0,
            next_sector_offset: 0,
        }
    }

    /// Scans the flash region (0x0030_0000..=0x003F_FFFF) to find the latest valid sector.
    /// Call once on boot before reads/writes.
    unsafe fn init(&mut self) -> Result<(), DbError> {
        let mut best_sector: Option<u32> = None;
        let mut best_epoch: u32 = 0;

        let mut header = [0u32; HEADER_WORDS];

        for sector in FIRST_SECTOR..=LAST_SECTOR {
            let addr = sector * SECTOR_SIZE;
            unsafe { read_flash(addr, &mut header)? };

            if header[0] == DB_MAGIC {
                let count = header[2] as usize;
                if count <= MAX_ENTRIES {
                    let candidate_epoch = header[1];
                    if best_sector.is_none() || candidate_epoch >= best_epoch {
                        best_epoch = candidate_epoch;
                        best_sector = Some(sector);
                    }
                }
            }
        }

        self.active_sector = best_sector;
        self.epoch = best_epoch;
        self.next_sector_offset = match best_sector {
            Some(sec) => ((sec - FIRST_SECTOR) + 1) % NUM_SECTORS,
            None => 0,
        };

        Ok(())
    }

    /// Reads the value associated with `index` from the active sector.
    unsafe fn read_from_index(&self, index: u32) -> Result<u32, DbError> {
        let sector = self.active_sector.ok_or(DbError::NotFound)?;
        let sector_addr = sector * SECTOR_SIZE;

        let mut header = [0u32; HEADER_WORDS];
        unsafe {
            read_flash(sector_addr, &mut header)?
        };

        if header[0] != DB_MAGIC {
            return Err(DbError::NotFound);
        }

        let count = (header[2] as usize).min(MAX_ENTRIES);
        if count == 0 {
            return Err(DbError::NotFound);
        }

        // Read entries in small chunks to keep stack usage minimal
        const CHUNK_ENTRIES: usize = 32;
        let mut chunk = [0u32; CHUNK_ENTRIES * 2];

        let mut remaining = count;
        let mut word_offset = HEADER_WORDS;

        while remaining > 0 {
            let batch = remaining.min(CHUNK_ENTRIES);
            let read_addr = sector_addr + (word_offset as u32) * 4;
            unsafe {
                read_flash(read_addr, &mut chunk[..batch * 2])?
            };

            for i in 0..batch {
                let entry_idx = chunk[i * 2];
                let entry_val = chunk[i * 2 + 1];
                if entry_idx == index {
                    return Ok(entry_val);
                }
            }

            word_offset += batch * 2;
            remaining -= batch;
        }

        Err(DbError::NotFound)
    }

    /// Adds a new `(index, value)` entry, or updates `value` if `index` already exists.
    /// Rotates to the next flash sector on commit.
    unsafe fn add_data(&mut self, index: u32, value: u32) -> Result<(), DbError> {
        // Static buffer avoids putting ~4 KB on the ESP32-C3 call stack repeatedly
        static mut WORK_BUF: [u32; MAX_WORDS_PER_SECTOR] = [0xFFFF_FFFF; MAX_WORDS_PER_SECTOR];

        let buf = unsafe { &mut *core::ptr::addr_of_mut!(WORK_BUF) };
        buf.fill(0xFFFF_FFFF);

        let mut entries = [DbEntry { index: 0, value: 0 }; MAX_ENTRIES];
        let mut count = unsafe { self.load_entries_into(&mut entries)? };

        if let Some(existing) = entries[..count].iter_mut().find(|e| e.index == index) {
            existing.value = value;
        } else {
            if count >= MAX_ENTRIES {
                return Err(DbError::Full);
            }
            entries[count] = DbEntry { index, value };
            count += 1;
        }

        unsafe { self.commit_entries(&entries[..count], buf) }
    }

    /// Removes the entry with `index` if present and rotates to the next sector.
    unsafe fn remove_data(&mut self, index: u32) -> Result<(), DbError> {
        static mut WORK_BUF: [u32; MAX_WORDS_PER_SECTOR] = [0xFFFF_FFFF; MAX_WORDS_PER_SECTOR];

        let buf = unsafe { &mut *core::ptr::addr_of_mut!(WORK_BUF) };
        buf.fill(0xFFFF_FFFF);

        let mut entries = [DbEntry { index: 0, value: 0 }; MAX_ENTRIES];
        let count = unsafe { self.load_entries_into(&mut entries)? };

        let pos = entries[..count]
            .iter()
            .position(|e| e.index == index)
            .ok_or(DbError::NotFound)?;

        // Swap-remove or shift to keep dense array
        entries[pos] = entries[count - 1];
        let new_count = count - 1;

        unsafe { self.commit_entries(&entries[..new_count], buf) }
    }

    /// Copies all `(index, value)` pairs into `out` and returns the number of entries written.
    unsafe fn get_all_database(&self, out: &mut [DbEntry]) -> Result<usize, DbError> {
        let sector = match self.active_sector {
            Some(s) => s,
            None => return Ok(0),
        };

        let sector_addr = sector * SECTOR_SIZE;
        let mut header = [0u32; HEADER_WORDS];
        unsafe { read_flash(sector_addr, &mut header)? };

        if header[0] != DB_MAGIC {
            return Ok(0);
        }

        let count = (header[2] as usize).min(MAX_ENTRIES);
        if out.len() < count {
            return Err(DbError::BufferTooSmall);
        }

        const CHUNK_ENTRIES: usize = 32;
        let mut chunk = [0u32; CHUNK_ENTRIES * 2];

        let mut written = 0;
        let mut word_offset = HEADER_WORDS;

        while written < count {
            let batch = (count - written).min(CHUNK_ENTRIES);
            let read_addr = sector_addr + (word_offset as u32) * 4;
            unsafe { read_flash(read_addr, &mut chunk[..batch * 2])? };

            for i in 0..batch {
                out[written + i] = DbEntry {
                    index: chunk[i * 2],
                    value: chunk[i * 2 + 1],
                };
            }

            written += batch;
            word_offset += batch * 2;
        }

        Ok(count)
    }

    unsafe fn load_entries_into(&self, dst: &mut [DbEntry; MAX_ENTRIES]) -> Result<usize, DbError> {
        let sector = match self.active_sector {
            Some(s) => s,
            None => return Ok(0),
        };

        let sector_addr = sector * SECTOR_SIZE;
        let mut header = [0u32; HEADER_WORDS];
        unsafe { read_flash(sector_addr, &mut header)? };

        if header[0] != DB_MAGIC {
            return Ok(0);
        }

        let count = (header[2] as usize).min(MAX_ENTRIES);
        let mut word_offset = HEADER_WORDS;

        for i in 0..count {
            let mut pair = [0u32; 2];
            unsafe { read_flash(sector_addr + (word_offset as u32) * 4, &mut pair)? };
            dst[i] = DbEntry {
                index: pair[0],
                value: pair[1],
            };
            word_offset += 2;
        }

        Ok(count)
    }

    unsafe fn commit_entries(
        &mut self,
        entries: &[DbEntry],
        sector_buf: &mut [u32; MAX_WORDS_PER_SECTOR],
    ) -> Result<(), DbError> {
        let prev_sector = self.active_sector;
        let target_sector = FIRST_SECTOR + (self.next_sector_offset % NUM_SECTORS);
        let target_addr = target_sector * SECTOR_SIZE;
        let next_epoch = self.epoch.wrapping_add(1);

        sector_buf[0] = DB_MAGIC;
        sector_buf[1] = next_epoch;
        sector_buf[2] = entries.len() as u32;
        sector_buf[3] = next_epoch; // Wear counter

        let mut idx = HEADER_WORDS;
        for entry in entries {
            sector_buf[idx] = entry.index;
            sector_buf[idx + 1] = entry.value;
            idx += 2;
        }

        // Write complete new sector first
        unsafe { write_sector(target_addr, sector_buf)? };

        // Update active state and rotation pointer
        self.active_sector = Some(target_sector);
        self.epoch = next_epoch;
        self.next_sector_offset = (self.next_sector_offset + 1) % NUM_SECTORS;

        // Erase previous sector so it stays clean for future reuse
        if let Some(old_sec) = prev_sector {
            if old_sec != target_sector {
                let old_addr = old_sec * SECTOR_SIZE;
                unsafe {
                    let interrupt_mask: usize;
                    core::arch::asm!("csrrci {}, mstatus, 8", out(reg) interrupt_mask);
                    let res = esp_rom_spiflash_erase_sector(old_sec);
                    core::arch::asm!("csrs mstatus, {}", in(reg) interrupt_mask & 8);
                    if res != 0 {
                        let _ = old_addr; // keep variable clear
                        return Err(DbError::Flash(res));
                    }
                }
            }
        }

        Ok(())
    }

    unsafe fn contains_value(&self, target_value: u32) -> Result<bool, DbError> {
        let sector = match self.active_sector {
            Some(s) => s,
            None => return Ok(false),
        };

        let sector_addr = sector * SECTOR_SIZE;
        let mut header = [0u32; HEADER_WORDS];
        unsafe { read_flash(sector_addr, &mut header)? };

        if header[0] != DB_MAGIC {
            return Ok(false);
        }

        let count = (header[2] as usize).min(MAX_ENTRIES);
        if count == 0 {
            return Ok(false);
        }

        const CHUNK_ENTRIES: usize = 32;
        let mut chunk = [0u32; CHUNK_ENTRIES * 2];

        let mut remaining = count;
        let mut word_offset = HEADER_WORDS;

        while remaining > 0 {
            let batch = remaining.min(CHUNK_ENTRIES);
            let read_addr = sector_addr + (word_offset as u32) * 4;
            unsafe { read_flash(read_addr, &mut chunk[..batch * 2])? };

            for i in 0..batch {
                // chunk[i * 2] is `index`; chunk[i * 2 + 1] is `value`
                if chunk[i * 2 + 1] == target_value {
                    return Ok(true);
                }
            }

            word_offset += batch * 2;
            remaining -= batch;
        }

        Ok(false)
    }
}

// API
use core::cell::UnsafeCell;

/// Wrapper providing a single global `FlashDb` instance in `no_std`.
/// Replace `enter_critical` / `exit_critical` with an RTOS mutex if accessed from multiple tasks.
pub struct GlobalFlashDb {
    inner: UnsafeCell<FlashDb>,
}

unsafe impl Sync for GlobalFlashDb {}

impl GlobalFlashDb {
    pub const fn new() -> Self {
        Self {
            inner: UnsafeCell::new(FlashDb::new()),
        }
    }

    #[inline(always)]
    unsafe fn enter_critical(&self) -> usize {
        let mask: usize;
        unsafe {
            core::arch::asm!("csrrci {}, mstatus, 8", out(reg) mask);
        }
        mask & 8
    }

    #[inline(always)]
    unsafe fn exit_critical(&self, saved_mie: usize) {
        unsafe {
            core::arch::asm!("csrs mstatus, {}", in(reg) saved_mie);
        }
    }

    /// Initializes the global database by scanning flash sectors.
    pub unsafe fn init(&self) -> Result<(), DbError> {
        let saved = unsafe { self.enter_critical() };
        let res = unsafe { (*self.inner.get()).init() };
        unsafe { self.exit_critical(saved) };
        res
    }

    /// Adds or updates `(index, value)` in the global database.
    pub unsafe fn add_data(&self, index: u32, value: u32) -> Result<(), DbError> {
        let saved = unsafe { self.enter_critical() };
        let res = unsafe { (*self.inner.get()).add_data(index, value) };
        unsafe { self.exit_critical(saved) };
        res
    }

    /// Removes the entry at `index` from the global database.
    pub unsafe fn remove_data(&self, index: u32) -> Result<(), DbError> {
        let saved = unsafe { self.enter_critical() };
        let res = unsafe { (*self.inner.get()).remove_data(index) };
        unsafe { self.exit_critical(saved) };
        res
    }

    /// Reads the `u32` value at `index` and returns it as a 4-byte little-endian array.
    pub unsafe fn read_bytes_from_index(&self, index: u32) -> Result<[u8; 4], DbError> {
        let saved = unsafe { self.enter_critical() };
        let res = unsafe { (*self.inner.get()).read_from_index(index) };
        unsafe { self.exit_critical(saved) };

        res.map(|val| val.to_le_bytes())
    }

    /// Serializes the entire database into `out_buf` as:
    /// `[count_le: 4 bytes] + [index_le: 4 bytes, value_le: 4 bytes] * count`.
    /// Returns the total number of bytes written to `out_buf`.
    pub unsafe fn get_all_database_bytes(&self, out_buf: &mut [u8]) -> Result<usize, DbError> {
        let mut entries = [DbEntry { index: 0, value: 0 }; MAX_ENTRIES];

        let saved = unsafe { self.enter_critical() };
        let count_res = unsafe { (*self.inner.get()).get_all_database(&mut entries) };
        unsafe { self.exit_critical(saved) };

        let count = count_res?;
        let needed_bytes = 4 + count * 8;
        if out_buf.len() < needed_bytes {
            return Err(DbError::BufferTooSmall);
        }

        out_buf[0..4].copy_from_slice(&(count as u32).to_le_bytes());

        let mut offset = 4;
        for entry in &entries[..count] {
            out_buf[offset..offset + 4].copy_from_slice(&entry.index.to_le_bytes());
            out_buf[offset + 4..offset + 8].copy_from_slice(&entry.value.to_le_bytes());
            offset += 8;
        }

        Ok(offset)
    }

    /// Check if the global DB contains a value
    pub unsafe fn contains_value(&self, target_value: u32) -> Result<bool, DbError> {
        let saved = unsafe { self.enter_critical() };
        let res = unsafe { (*self.inner.get()).contains_value(target_value) };
        unsafe { self.exit_critical(saved) };
        res
    }
}

/// Global static database instance.
pub static FLASH_DB: GlobalFlashDb = GlobalFlashDb::new();