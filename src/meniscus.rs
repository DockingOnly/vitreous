//! What Meniscus reads about this PC. Its collector, a service, keeps its newest readings in memory that other programs
//! may only look at. The layout is Meniscus's (collector/Shared.cs): when it changes, so does the number in the name.

use std::{
    io,
    sync::atomic::{AtomicI64, AtomicU8, AtomicU32, Ordering, fence},
};
use windows_sys::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            Memory::{FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile},
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
        },
    },
    w,
};

/// The readings of one kind: how many snapshots there have been, then two places which these take in turns.
struct Channel {
    at: usize,
    size: usize,        // of a snapshot
    values: [usize; 2], // where they are in it
}

// A snapshot begins with the tick at which it was read, and at 8 why there are no readings, if there are none.
const CPU_LOAD: Channel = Channel { at: 8, size: 5640, values: [128, 128] };
const CPU_HEAT: Channel = Channel { at: 11_296, size: 15_856, values: [128, 136] };
const GPU_LOAD: Channel = Channel { at: 43_016, size: 3568, values: [128, 128] };
const GPU_HEAT: Channel = Channel { at: 50_160, size: 6032, values: [128, 132] };
const SIZE: usize = 62_232; // to the end of the last of them

const TICKS: i64 = 4; // a second, of the clock that began with the PC
const OLD: i64 = 2 * TICKS;

/// Or, in a few words, why there is none.
type Reading<T> = Result<T, String>;

pub struct Part {
    pub load: Reading<f32>,       // 0 to 1
    pub heat: Reading<[f32; 2]>, // °C and watts
}

/// The memory stays when the collector ends, and the next one goes on with it: its name lasts as long as this handle.
pub struct Meniscus {
    memory: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
}

// It is only read.
unsafe impl Send for Meniscus {}

impl Drop for Meniscus {
    fn drop(&mut self) {
        unsafe {
            UnmapViewOfFile(self.view);
            CloseHandle(self.memory);
        }
    }
}

impl Meniscus {
    pub fn open() -> io::Result<Meniscus> {
        let memory = unsafe { OpenFileMappingW(FILE_MAP_READ, 0, w!("Global\\Meniscus 2")) };
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let meniscus = Meniscus { memory, view: unsafe { MapViewOfFile(memory, FILE_MAP_READ, 0, 0, SIZE) } };
        if meniscus.view.Value.is_null() { Err(io::Error::last_os_error()) } else { Ok(meniscus) }
    }

    pub fn cpu(&self) -> Part {
        Part { load: self.newest(&CPU_LOAD).map(|[load, _]| load), heat: self.newest(&CPU_HEAT) }
    }

    pub fn gpu(&self) -> Part {
        Part { load: self.newest(&GPU_LOAD).map(|[load, _]| load), heat: self.newest(&GPU_HEAT) }
    }

    /// Whether the collector has stopped. The next one may keep its readings elsewhere.
    pub fn silent(&self) -> bool {
        let (tick, _) = self.snapshot(&CPU_LOAD);
        tick >= 0 && now() - tick > 5 * OLD
    }

    fn newest(&self, channel: &Channel) -> Reading<[f32; 2]> {
        let (tick, values) = self.snapshot(channel);
        let age = now() - tick;
        match values {
            Some(_) if age > OLD => Err(format!("Stale, {} s", age / TICKS)),
            Some(values) => Ok(values),
            None => Err("Not reported".into()),
        }
    }

    /// When it was read, below 0 for never, and what, if there was anything to read.
    fn snapshot(&self, channel: &Channel) -> (i64, Option<[f32; 2]>) {
        // The collector writes while this reads, so every read is atomic.
        let place = |at: usize| unsafe { self.view.Value.cast::<u8>().add(channel.at + at) };
        let published = unsafe { &*place(0).cast::<AtomicI64>() };
        loop {
            let newest = published.load(Ordering::Acquire);
            let snapshot = 8 + (newest & 1) as usize * channel.size;
            let tick = unsafe { &*place(snapshot).cast::<AtomicI64>() }.load(Ordering::Relaxed);
            let trouble = unsafe { &*place(snapshot + 8).cast::<AtomicU8>() }.load(Ordering::Relaxed) != 0;
            let values = channel
                .values
                .map(|at| f32::from_bits(unsafe { &*place(snapshot + at).cast::<AtomicU32>() }.load(Ordering::Relaxed)));
            fence(Ordering::Acquire);
            // Unless a newer one has come out meanwhile, this one has not been written over.
            if published.load(Ordering::Relaxed) != newest {
                continue;
            }
            let tick = if newest == 0 { -1 } else { tick };
            return (tick, (tick >= 0 && !trouble && values.iter().all(|value| value.is_finite())).then_some(values));
        }
    }
}

fn now() -> i64 {
    let (mut count, mut second) = (0, 0);
    unsafe {
        QueryPerformanceCounter(&mut count);
        QueryPerformanceFrequency(&mut second);
    }
    (i128::from(count) * i128::from(TICKS) / i128::from(second)) as i64
}
