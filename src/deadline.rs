use crate::SysGeoError;
use std::{
    future::{Future, poll_fn},
    pin::pin,
    task::Poll,
    time::Duration,
};

#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

/// Race every stage of a provider request against the same cancellable timer.
pub(crate) async fn within<T>(
    timeout: Duration,
    operation: impl Future<Output = Result<T, SysGeoError>>,
) -> Result<T, SysGeoError> {
    if timeout.is_zero() {
        return Err(SysGeoError::Timeout);
    }
    let start = Instant::now();
    let mut timer = pin!(sleep(start, timeout));
    let mut operation = pin!(operation);
    poll_fn(|cx| {
        if start.elapsed() >= timeout || timer.as_mut().poll(cx).is_ready() {
            Poll::Ready(Err(SysGeoError::Timeout))
        } else {
            let result = operation.as_mut().poll(cx);
            // A synchronous platform call may consume the remaining budget
            // inside this poll, even when it returns Ready immediately.
            if start.elapsed() >= timeout
                && !matches!(
                    result,
                    Poll::Ready(Err(
                        SysGeoError::PermissionDenied | SysGeoError::PermissionRequired
                    ))
                )
            {
                Poll::Ready(Err(SysGeoError::Timeout))
            } else {
                result
            }
        }
    })
    .await
}

async fn sleep(start: Instant, timeout: Duration) {
    // Browser timers accept signed 32-bit milliseconds. Re-read the same
    // monotonic clock after each wake, including after a suspended event loop.
    const MAX_STEP: Duration = Duration::from_millis(i32::MAX as u64);
    while let Some(remaining) = timeout.checked_sub(start.elapsed()) {
        if remaining.is_zero() {
            return;
        }
        futures_timer::Delay::new(remaining.clamp(Duration::from_millis(1), MAX_STEP)).await;
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn zero_budget_skips_setup_and_max_budget_accepts_immediate_result() {
        let never_started = async { panic!("provider started with no time remaining") };
        assert!(matches!(
            pollster::block_on(within::<()>(Duration::ZERO, never_started)),
            Err(SysGeoError::Timeout)
        ));
        assert_eq!(
            pollster::block_on(within(Duration::MAX, async { Ok(42) })).unwrap(),
            42
        );
    }

    #[test]
    fn late_completions_cannot_return_a_fix_or_enable_fallback() {
        for result in [
            Ok(Some(1)),
            Ok(None),
            Err(SysGeoError::InvalidCoordinates),
            Err(SysGeoError::BackendUnavailable("late")),
        ] {
            let late = pollster::block_on(within(Duration::from_millis(5), async {
                std::thread::sleep(Duration::from_millis(15));
                result
            }));
            assert!(matches!(late, Err(SysGeoError::Timeout)));
        }
    }

    #[test]
    fn late_denial_stays_terminal() {
        let late = pollster::block_on(within::<()>(Duration::from_millis(5), async {
            std::thread::sleep(Duration::from_millis(15));
            Err(SysGeoError::PermissionDenied)
        }));
        assert!(matches!(late, Err(SysGeoError::PermissionDenied)));
    }

    #[test]
    fn timeout_drops_an_operation_still_in_setup() {
        struct Guard<'a>(&'a Cell<bool>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.set(true);
            }
        }
        let cancelled = Cell::new(false);
        let operation = async {
            let _guard = Guard(&cancelled);
            std::future::pending::<Result<(), SysGeoError>>().await
        };
        assert!(matches!(
            pollster::block_on(within(Duration::from_millis(20), operation)),
            Err(SysGeoError::Timeout)
        ));
        assert!(cancelled.get());
    }
}
