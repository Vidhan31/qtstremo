use discord_rich_presence::{DiscordIpc, DiscordIpcClient, activity};
use std::{
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

const DISCORD_APP_ID: &str = "1452620752263319665";
const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(2);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
enum ConnectAttempt {
    IfDue,
    Force,
}

#[derive(Clone)]
struct ActivityState {
    state: String,
    details: String,
    large_image: Option<String>,
    start_timestamp: Option<i64>,
    end_timestamp: Option<i64>,
}

enum DiscordCommand {
    Connect,
    Disconnect,
    SetActivity(ActivityState),
    ClearActivity,
}

trait IpcClient {
    fn connect(&mut self) -> Result<(), Box<dyn std::error::Error>>;
    fn set_activity(
        &mut self,
        payload: activity::Activity<'_>,
    ) -> Result<(), Box<dyn std::error::Error>>;
    fn clear_activity(&mut self) -> Result<(), Box<dyn std::error::Error>>;
    fn close(&mut self) -> Result<(), Box<dyn std::error::Error>>;
}

impl IpcClient for DiscordIpcClient {
    fn connect(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        DiscordIpc::connect(self).map_err(Into::into)
    }

    fn set_activity(
        &mut self,
        payload: activity::Activity<'_>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        DiscordIpc::set_activity(self, payload).map_err(Into::into)
    }

    fn clear_activity(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        DiscordIpc::clear_activity(self).map_err(Into::into)
    }

    fn close(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        DiscordIpc::close(self).map_err(Into::into)
    }
}

struct DiscordWorker<C: IpcClient, F: Fn() -> C> {
    client: Option<C>,
    make_client: F,
    enabled: bool,
    desired_activity: Option<ActivityState>,
    next_retry_at: Instant,
    retry_delay: Duration,
    logged_connect_failure: bool,
}

impl<C: IpcClient, F: Fn() -> C> DiscordWorker<C, F> {
    fn new(make_client: F) -> Self {
        Self {
            client: None,
            make_client,
            enabled: false,
            desired_activity: None,
            next_retry_at: Instant::now(),
            retry_delay: INITIAL_RETRY_DELAY,
            logged_connect_failure: false,
        }
    }

    fn handle(&mut self, command: DiscordCommand) {
        match command {
            DiscordCommand::Connect => {
                let was_enabled = self.enabled;
                self.enabled = true;
                if !was_enabled {
                    self.next_retry_at = Instant::now();
                }
                self.connect_if_due(if was_enabled {
                    ConnectAttempt::IfDue
                } else {
                    ConnectAttempt::Force
                });
            }
            DiscordCommand::Disconnect => self.disconnect(),
            DiscordCommand::SetActivity(activity) => {
                self.desired_activity = Some(activity.clone());
                if self.client.is_some() {
                    self.publish_activity(&activity);
                } else {
                    // A media, pause, or resume transition is also a reconnect
                    // opportunity. The deadline prevents rapid state bursts from
                    // hammering Discord's IPC endpoint.
                    self.connect_if_due(ConnectAttempt::IfDue);
                }
            }
            DiscordCommand::ClearActivity => {
                self.desired_activity = None;
                let Some(current_client) = self.client.as_mut() else {
                    return;
                };
                if let Err(error) = current_client.clear_activity() {
                    tracing::error!(%error, "Discord RPC clear activity failed");
                    self.mark_connection_lost();
                }
            }
        }
    }

    fn retry_wait(&self) -> Option<Duration> {
        (self.enabled && self.client.is_none())
            .then(|| self.next_retry_at.saturating_duration_since(Instant::now()))
    }

    fn connect_if_due(&mut self, attempt: ConnectAttempt) {
        if !self.enabled || self.client.is_some() {
            return;
        }
        if matches!(attempt, ConnectAttempt::IfDue) && Instant::now() < self.next_retry_at {
            return;
        }

        let mut next_client = (self.make_client)();
        match next_client.connect() {
            Ok(()) => {
                tracing::info!("Discord RPC connected successfully");
                self.client = Some(next_client);
                self.retry_delay = INITIAL_RETRY_DELAY;
                self.next_retry_at = Instant::now();
                self.logged_connect_failure = false;
                if let Some(activity) = self.desired_activity.clone() {
                    self.publish_activity(&activity);
                }
            }
            Err(error) => {
                let retry_delay = self.schedule_retry();
                if self.logged_connect_failure {
                    tracing::debug!(
                        %error,
                        retry_in_seconds = retry_delay.as_secs(),
                        "Discord RPC connection still unavailable; retry scheduled"
                    );
                } else {
                    self.logged_connect_failure = true;
                    tracing::warn!(
                        %error,
                        retry_in_seconds = retry_delay.as_secs(),
                        "Discord RPC connection unavailable; retry scheduled"
                    );
                }
            }
        }
    }

    fn publish_activity(&mut self, activity_state: &ActivityState) {
        let Some(current_client) = self.client.as_mut() else {
            return;
        };

        let mut payload = activity::Activity::new()
            .activity_type(activity::ActivityType::Watching)
            .state(&activity_state.state)
            .details(&activity_state.details);
        payload = payload.assets(
            activity::Assets::new()
                .large_image(
                    activity_state
                        .large_image
                        .as_deref()
                        .unwrap_or("stremio_logo"),
                )
                .large_text("Stremio"),
        );

        let timestamps = match (activity_state.start_timestamp, activity_state.end_timestamp) {
            (Some(start), Some(end)) => Some(activity::Timestamps::new().start(start).end(end)),
            (Some(start), None) => Some(activity::Timestamps::new().start(start)),
            (None, Some(end)) => Some(activity::Timestamps::new().end(end)),
            (None, None) => None,
        };
        if let Some(timestamps) = timestamps {
            payload = payload.timestamps(timestamps);
        }

        if let Err(error) = current_client.set_activity(payload) {
            tracing::error!(%error, "Discord RPC set activity failed");
            self.mark_connection_lost();
        }
    }

    fn mark_connection_lost(&mut self) {
        self.client = None;
        self.schedule_retry();
    }

    fn schedule_retry(&mut self) -> Duration {
        let delay = self.retry_delay;
        self.next_retry_at = Instant::now() + delay;
        self.retry_delay = self.retry_delay.saturating_mul(2).min(MAX_RETRY_DELAY);
        delay
    }

    fn disconnect(&mut self) {
        self.enabled = false;
        self.desired_activity = None;
        self.retry_delay = INITIAL_RETRY_DELAY;
        self.next_retry_at = Instant::now();
        self.logged_connect_failure = false;
        if let Some(mut current_client) = self.client.take() {
            tracing::info!("Discord RPC disconnecting");
            if let Err(error) = current_client.close() {
                tracing::error!(%error, "Discord RPC disconnect failed");
            }
        }
    }
}

pub struct DiscordRpc {
    commands: Sender<DiscordCommand>,
}

impl_opaque_debug!(DiscordRpc);

impl Default for DiscordRpc {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscordRpc {
    pub fn new() -> Self {
        let (commands, receiver) = mpsc::channel();

        std::thread::spawn(move || {
            let mut worker = DiscordWorker::new(|| DiscordIpcClient::new(DISCORD_APP_ID));
            loop {
                let command = match worker.retry_wait() {
                    Some(wait) => match receiver.recv_timeout(wait) {
                        Ok(command) => Some(command),
                        Err(RecvTimeoutError::Timeout) => None,
                        Err(RecvTimeoutError::Disconnected) => break,
                    },
                    None => match receiver.recv() {
                        Ok(command) => Some(command),
                        Err(_) => break,
                    },
                };
                if let Some(command) = command {
                    worker.handle(command);
                }
                worker.connect_if_due(ConnectAttempt::IfDue);
            }
            worker.disconnect();
        });

        Self { commands }
    }

    pub fn connect(&self) -> Result<(), String> {
        self.send(DiscordCommand::Connect)
    }

    pub fn disconnect(&self) -> Result<(), String> {
        self.send(DiscordCommand::Disconnect)
    }

    pub fn set_activity(
        &self,
        state: &str,
        details: &str,
        large_image: Option<&str>,
        start_timestamp: Option<i64>,
        end_timestamp: Option<i64>,
    ) -> Result<(), String> {
        self.send(DiscordCommand::SetActivity(ActivityState {
            state: state.to_string(),
            details: details.to_string(),
            large_image: large_image.map(ToString::to_string),
            start_timestamp,
            end_timestamp,
        }))
    }

    pub fn clear_activity(&self) -> Result<(), String> {
        self.send(DiscordCommand::ClearActivity)
    }

    fn send(&self, command: DiscordCommand) -> Result<(), String> {
        self.commands
            .send(command)
            .map_err(|e| format!("Failed to send Discord command: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct FakeLog {
        connect_calls: usize,
        fail_connects: usize,
        set_calls: usize,
        fail_set: bool,
        clear_calls: usize,
        fail_clear: bool,
        close_calls: usize,
    }

    struct FakeIpc {
        log: Rc<RefCell<FakeLog>>,
    }

    impl IpcClient for FakeIpc {
        fn connect(&mut self) -> Result<(), Box<dyn std::error::Error>> {
            let mut log = self.log.borrow_mut();
            log.connect_calls += 1;
            if log.fail_connects > 0 {
                log.fail_connects -= 1;
                return Err("connect failed".into());
            }
            Ok(())
        }

        fn set_activity(
            &mut self,
            _payload: activity::Activity<'_>,
        ) -> Result<(), Box<dyn std::error::Error>> {
            let mut log = self.log.borrow_mut();
            log.set_calls += 1;
            if log.fail_set {
                log.fail_set = false;
                return Err("set failed".into());
            }
            Ok(())
        }

        fn clear_activity(&mut self) -> Result<(), Box<dyn std::error::Error>> {
            let mut log = self.log.borrow_mut();
            log.clear_calls += 1;
            if log.fail_clear {
                log.fail_clear = false;
                return Err("clear failed".into());
            }
            Ok(())
        }

        fn close(&mut self) -> Result<(), Box<dyn std::error::Error>> {
            self.log.borrow_mut().close_calls += 1;
            Ok(())
        }
    }

    fn make_worker() -> (
        DiscordWorker<FakeIpc, impl Fn() -> FakeIpc>,
        Rc<RefCell<FakeLog>>,
    ) {
        let log = Rc::new(RefCell::new(FakeLog::default()));
        let log_clone = Rc::clone(&log);
        let worker = DiscordWorker::new(move || FakeIpc {
            log: Rc::clone(&log_clone),
        });
        (worker, log)
    }

    fn sample_activity() -> ActivityState {
        ActivityState {
            state: "Watching".to_owned(),
            details: "Movie".to_owned(),
            large_image: None,
            start_timestamp: Some(100),
            end_timestamp: Some(200),
        }
    }

    #[test]
    fn backoff_doubles_and_caps_at_max_and_resets_on_reconnect_or_disconnect() {
        let (mut worker, log) = make_worker();
        assert_eq!(worker.retry_wait(), None);

        let expected = [2, 4, 8, 16, 30, 30].map(Duration::from_secs);
        for want in expected {
            assert_eq!(worker.schedule_retry(), want);
        }

        // Disconnect resets delay to initial 2s and disables retries.
        worker.enabled = true;
        worker.desired_activity = Some(sample_activity());
        worker.handle(DiscordCommand::Disconnect);
        assert!(!worker.enabled);
        assert!(worker.desired_activity.is_none());
        assert_eq!(worker.retry_delay, INITIAL_RETRY_DELAY);
        assert_eq!(worker.retry_wait(), None);

        // Escalate delay, then succeed connect -> resets delay back to 2s.
        worker.retry_delay = Duration::from_secs(16);
        worker.handle(DiscordCommand::Connect);
        assert!(worker.client.is_some());
        assert_eq!(worker.retry_delay, INITIAL_RETRY_DELAY);
        assert_eq!(worker.retry_wait(), None);
        assert_eq!(log.borrow().connect_calls, 1);

        // Disconnect closes active client.
        worker.handle(DiscordCommand::Disconnect);
        assert!(worker.client.is_none());
        assert_eq!(log.borrow().close_calls, 1);
    }

    #[test]
    fn connect_forces_when_newly_enabled_and_respects_backoff_afterwards() {
        let (mut worker, log) = make_worker();
        // Disabled worker must not connect even on Force.
        worker.connect_if_due(ConnectAttempt::Force);
        assert_eq!(log.borrow().connect_calls, 0);

        // Even with retry deadline in the future, first Connect forces an attempt.
        worker.next_retry_at = Instant::now() + Duration::from_secs(60);
        log.borrow_mut().fail_connects = 2;

        worker.handle(DiscordCommand::Connect);
        assert_eq!(log.borrow().connect_calls, 1);
        assert!(worker.client.is_none());
        assert!(worker.retry_wait().is_some());

        // Second Connect while already enabled must respect backoff (IfDue).
        worker.handle(DiscordCommand::Connect);
        assert_eq!(log.borrow().connect_calls, 1);

        // SetActivity while disconnected also respects backoff.
        worker.handle(DiscordCommand::SetActivity(sample_activity()));
        assert_eq!(log.borrow().connect_calls, 1);
        assert!(worker.desired_activity.is_some());

        // Already-connected worker must not open a second client even on Force.
        log.borrow_mut().fail_connects = 0;
        worker.next_retry_at = Instant::now();
        worker.connect_if_due(ConnectAttempt::Force);
        assert_eq!(log.borrow().connect_calls, 2);
        assert!(worker.client.is_some());
        worker.connect_if_due(ConnectAttempt::Force);
        assert_eq!(log.borrow().connect_calls, 2);
    }

    #[test]
    fn desired_activity_republishes_on_connect_unless_cleared_while_disconnected() {
        let (mut worker, log) = make_worker();
        log.borrow_mut().fail_connects = 1;
        worker.handle(DiscordCommand::Connect);
        assert!(worker.client.is_none());

        worker.handle(DiscordCommand::SetActivity(sample_activity()));
        worker.next_retry_at = Instant::now();
        worker.connect_if_due(ConnectAttempt::IfDue);
        assert_eq!(log.borrow().set_calls, 1);

        // Simulate set_activity error -> marks connection lost and schedules retry.
        log.borrow_mut().fail_set = true;
        worker.handle(DiscordCommand::SetActivity(sample_activity()));
        assert!(worker.client.is_none());
        assert!(worker.retry_wait().is_some());

        // ClearActivity while disconnected prevents stale republish on next connect.
        worker.handle(DiscordCommand::ClearActivity);
        worker.next_retry_at = Instant::now();
        worker.connect_if_due(ConnectAttempt::IfDue);
        assert!(worker.client.is_some());
        assert_eq!(
            log.borrow().set_calls,
            2,
            "cleared activity must not be republished on reconnect"
        );

        // ClearActivity error marks connection lost.
        log.borrow_mut().fail_clear = true;
        worker.handle(DiscordCommand::ClearActivity);
        assert!(worker.client.is_none());
        assert!(worker.retry_wait().is_some());
    }
}
