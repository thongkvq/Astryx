//! Dong ho gia cho test: tu tang khi `sleep` va ghi lai thoi luong ngu.

use std::sync::{Arc, Mutex};

use crate::io::Clock;

#[derive(Clone, Debug, Default)]
pub struct FakeClock {
    inner: Arc<Mutex<FakeClockState>>,
}

#[derive(Debug, Default)]
struct FakeClockState {
    wall: f64,
    monotonic: f64,
    sleeps: Vec<f64>,
}

impl FakeClock {
    pub fn new(wall: f64, monotonic: f64) -> FakeClock {
        FakeClock {
            inner: Arc::new(Mutex::new(FakeClockState {
                wall,
                monotonic,
                sleeps: Vec::new(),
            })),
        }
    }

    /// Dong ho bat dau tai `wall`, monotonic = 0.
    pub fn at(wall: f64) -> FakeClock {
        FakeClock::new(wall, 0.0)
    }

    /// Cac lan `sleep` da goi, theo thu tu.
    pub fn sleeps(&self) -> Vec<f64> {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.sleeps.clone()
    }

    /// Tong thoi gian da ngu.
    pub fn slept_total(&self) -> f64 {
        self.sleeps().iter().sum()
    }

    /// Day ca hai dong ho toi truoc (khong ghi vao `sleeps`).
    pub fn advance(&self, seconds: f64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.wall += seconds;
        g.monotonic += seconds;
    }

    /// Dat lai gio wall (monotonic giu nguyen).
    pub fn set_wall(&self, wall: f64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.wall = wall;
    }

    /// Dat lai gio monotonic (wall giu nguyen).
    pub fn set_monotonic(&self, monotonic: f64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.monotonic = monotonic;
    }
}

impl Clock for FakeClock {
    fn monotonic(&self) -> f64 {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.monotonic
    }

    fn wall(&self) -> f64 {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.wall
    }

    fn sleep(&self, seconds: f64) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.wall += seconds;
        g.monotonic += seconds;
        g.sleeps.push(seconds);
    }
}
