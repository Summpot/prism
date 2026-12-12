//! A stop watch describes state, including the value a late subscriber sees.

use tokio::sync::watch;

/// Wait for an active stop flag or for the owning sender to disappear.
/// A false notification alone must not interrupt a listener or retry delay.
pub(super) async fn wait_for_shutdown(signal: &mut watch::Receiver<bool>) {
    let _ = signal.wait_for(|&stop| stop).await;
}

#[cfg(test)]
mod tests {
    use super::wait_for_shutdown;
    use futures_util::FutureExt;
    use tokio::sync::watch;

    #[tokio::test]
    async fn false_notifications_keep_waiting_and_a_lost_owner_stops_the_task() {
        let (owner, mut rx) = watch::channel(false);
        assert!(wait_for_shutdown(&mut rx).now_or_never().is_none());
        owner.send(false).unwrap();
        assert!(wait_for_shutdown(&mut rx).now_or_never().is_none());
        owner.send(true).unwrap();
        assert!(wait_for_shutdown(&mut rx).now_or_never().is_some());
        assert!(wait_for_shutdown(&mut rx).now_or_never().is_some());

        let (owner, mut rx) = watch::channel(false);
        drop(owner);
        assert!(wait_for_shutdown(&mut rx).now_or_never().is_some());
    }
}
