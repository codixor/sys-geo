#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub use pollster::block_on;

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    use dispatch2::DispatchQueue;
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
    use std::{
        pin::pin,
        sync::Arc,
        task::{Context, Poll, Wake, Waker},
    };

    // A command-line host supplies the event loop that UIKit/AppKit normally runs.
    struct MainWake;
    impl Wake for MainWake {
        fn wake(self: Arc<Self>) {
            DispatchQueue::main().exec_async(|| {});
        }
    }

    let waker = Waker::from(Arc::new(MainWake));
    let mut future = pin!(future);
    let run_loop = NSRunLoop::currentRunLoop();
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut Context::from_waker(&waker)) {
            return output;
        }
        // SAFETY: Foundation defines the default mode for the lifetime of the process.
        #[allow(unsafe_code)]
        let mode = unsafe { NSDefaultRunLoopMode };
        objc2::rc::autoreleasepool(|_| run_loop.runMode_beforeDate(mode, &NSDate::distantFuture()));
    }
}
