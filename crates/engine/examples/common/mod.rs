use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};

struct Signal(std::thread::Thread);
impl Wake for Signal {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}
pub fn wait<F: Future>(f: F) -> F::Output {
    let waker = Waker::from(Arc::new(Signal(std::thread::current())));
    let mut ctx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(out) = f.as_mut().poll(&mut ctx) {
            return out;
        }
        std::thread::park();
    }
}
pub fn percentile(values: &mut [u128], pct: usize) -> u128 {
    values.sort_unstable();
    values[(values.len() * pct).div_ceil(100) - 1]
}
