use std::sync::Mutex;

/// Tuan tu hoa cac lenh bat dau I/O voi viec dong handle.
pub(super) struct RequestHandle<T>(Mutex<Option<T>>);

impl<T> RequestHandle<T> {
    pub(super) fn new(handle: T) -> Self {
        Self(Mutex::new(Some(handle)))
    }

    pub(super) fn with_open<R>(&self, start: impl FnOnce(&T) -> R) -> Option<R> {
        let handle = self.0.lock().unwrap_or_else(|p| p.into_inner());
        handle.as_ref().map(start)
    }

    pub(super) fn close(&self) {
        let mut handle = self.0.lock().unwrap_or_else(|p| p.into_inner());
        drop(handle.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{mpsc, Arc};
    use std::thread;
    use std::time::Duration;

    #[test]
    fn ota_close_interrupts_pending_request_and_rejects_new_calls() {
        struct FakeHandle(mpsc::Sender<()>);
        impl Drop for FakeHandle {
            fn drop(&mut self) {
                self.0.send(()).unwrap();
            }
        }

        let deadline = Duration::from_secs(2);
        let (closed, interruption) = mpsc::channel();
        let (started, in_flight) = mpsc::channel();
        let request = Arc::new(RequestHandle::new(FakeHandle(closed)));
        let worker = {
            let request = Arc::clone(&request);
            thread::spawn(move || {
                request.with_open(|_| {
                    assert!(matches!(
                        request.0.try_lock(),
                        Err(std::sync::TryLockError::WouldBlock)
                    ));
                    started.send(()).unwrap();
                }).unwrap();
                // Giong WinHTTP async: cho ket qua o ngoai khoa khoi tao I/O.
                interruption.recv_timeout(deadline).unwrap();
                assert!(request.with_open(|_| panic!("handle da dong")).is_none());
                assert!(interruption.recv_timeout(deadline).is_err());
            })
        };

        in_flight.recv_timeout(deadline).unwrap();
        request.close();
        request.close();
        drop(request);
        worker.join().unwrap();
    }
}
