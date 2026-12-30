//! Shared deadlines and command admission for native turns. Adapters supply
//! protocol frames and decide what counts as activity, incorporation, and stop.

use std::{future::Future, io, time::Duration};

use tokio::{
    sync::oneshot,
    time::{self, Instant},
};
use uuid::Uuid;

use super::{
    Command, FIRST_ACTIVITY_TIMEOUT, STEER_TIMEOUT, SteerResult, TurnInput, TurnOutcome,
    native::{Driver, STOP_GRACE},
};

pub(super) async fn setup<T>(
    driver: &mut Driver,
    budget: Duration,
    open: impl Future<Output = io::Result<T>>,
) -> Option<Result<io::Result<T>, time::error::Elapsed>> {
    tokio::select! {
        () = driver.stop() => None,
        result = time::timeout(budget, open) => Some(result),
    }
}

pub(super) fn first_activity_deadline() -> Instant {
    Instant::now() + FIRST_ACTIVITY_TIMEOUT
}

pub(super) fn steer_deadline() -> Instant {
    Instant::now() + STEER_TIMEOUT
}

pub(super) async fn with_stop_grace<T>(
    transition: impl Future<Output = io::Result<T>>,
) -> io::Result<T> {
    time::timeout(STOP_GRACE, transition).await?
}

pub(super) async fn stop_outcome(
    transition: impl Future<Output = io::Result<TurnOutcome>>,
) -> TurnOutcome {
    with_stop_grace(transition)
        .await
        .unwrap_or(TurnOutcome::Uncertain)
}

pub(super) enum TurnEvent<T> {
    Frame(T),
    Steer(Box<TurnInput>, oneshot::Sender<SteerResult>),
    StartTimedOut,
    Stop,
}

pub(super) struct PendingSteer<E> {
    pub input_id: Uuid,
    pub evidence: E,
    reply: oneshot::Sender<SteerResult>,
    deadline: Instant,
}

pub(super) struct TurnLoop<E> {
    running: bool,
    first_activity: Instant,
    pending: Option<PendingSteer<E>>,
}

impl<E> Drop for TurnLoop<E> {
    fn drop(&mut self) {
        self.resolve_steer(SteerResult::Unknown);
    }
}

impl<E> TurnLoop<E> {
    pub(super) fn new() -> Self {
        Self {
            running: false,
            first_activity: first_activity_deadline(),
            pending: None,
        }
    }

    pub(super) fn running(&self) -> bool {
        self.running
    }

    pub(super) fn mark_running(&mut self) {
        self.running = true;
    }

    pub(super) fn pending(&self) -> Option<&PendingSteer<E>> {
        self.pending.as_ref()
    }

    pub(super) fn track_steer(
        &mut self,
        input_id: Uuid,
        evidence: E,
        reply: oneshot::Sender<SteerResult>,
        deadline: Instant,
    ) {
        debug_assert!(self.pending.is_none());
        self.pending = Some(PendingSteer {
            input_id,
            evidence,
            reply,
            deadline,
        });
    }

    pub(super) fn resolve_steer(&mut self, result: SteerResult) {
        if let Some(pending) = self.pending.take() {
            let _ = pending.reply.send(result);
        }
    }

    pub(super) async fn next<T>(
        &mut self,
        driver: &mut Driver,
        can_steer: bool,
        receive: impl Future<Output = io::Result<T>>,
    ) -> io::Result<TurnEvent<T>> {
        tokio::pin!(receive);
        loop {
            let steer_until = self.pending.as_ref().map(|steer| steer.deadline);
            tokio::select! {
                biased;
                () = time::sleep_until(self.first_activity), if !self.running => return Ok(TurnEvent::StartTimedOut),
                () = time::sleep_until(steer_until.unwrap_or(self.first_activity)), if steer_until.is_some() => {
                    self.resolve_steer(SteerResult::Unknown);
                }
                command = Command::recv(&mut driver.commands) => match command {
                    Some(Command::Steer(input, reply)) if can_steer && self.running && self.pending.is_none() => {
                        return Ok(TurnEvent::Steer(input, reply));
                    }
                    Some(Command::Steer(_, reply)) => {
                        let _ = reply.send(SteerResult::NotIncorporatedNoLateArrival);
                    }
                    Some(Command::Stop(_)) | None => return Ok(TurnEvent::Stop),
                },
                frame = &mut receive => return frame.map(TurnEvent::Frame),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::{pending, ready};

    use serde_json::json;
    use tokio::sync::mpsc;

    use super::*;

    fn driver() -> (mpsc::Sender<Command>, Driver) {
        let (send, commands) = mpsc::channel(4);
        let (events, _) = mpsc::channel(8);
        (send, Driver { commands, events })
    }

    fn steer() -> (Command, oneshot::Receiver<SteerResult>) {
        let (reply, disposition) = oneshot::channel();
        (
            Command::Steer(Box::new(TurnInput::fixture(json!({}))), reply),
            disposition,
        )
    }

    #[tokio::test(start_paused = true)]
    async fn setup_rejects_steer_and_acknowledges_stop_without_waiting_for_timeout() {
        let (send, mut driver) = driver();
        let (steer, disposition) = steer();
        let (stop, acknowledged) = oneshot::channel();
        send.try_send(steer).ok().unwrap();
        send.try_send(Command::Stop(Some(stop))).ok().unwrap();
        let now = Instant::now();
        assert!(
            setup::<()>(&mut driver, Duration::from_secs(2), pending())
                .await
                .is_none()
        );
        assert_eq!(Instant::now(), now);
        assert_eq!(
            disposition.await.unwrap(),
            SteerResult::NotIncorporatedNoLateArrival
        );
        acknowledged.await.unwrap();
        assert!(matches!(
            setup::<()>(&mut driver, Duration::from_secs(2), pending()).await,
            Some(Err(_))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn only_marking_the_turn_running_disarms_its_first_activity_deadline() {
        let (_send, mut driver) = driver();
        let mut state = TurnLoop::<()>::new();
        let started = Instant::now();
        assert!(matches!(
            state.next(&mut driver, false, ready(Ok(1))).await.unwrap(),
            TurnEvent::Frame(1)
        ));
        assert!(matches!(
            state
                .next::<()>(&mut driver, false, pending())
                .await
                .unwrap(),
            TurnEvent::StartTimedOut
        ));
        assert_eq!(started.elapsed(), FIRST_ACTIVITY_TIMEOUT);

        let mut state = TurnLoop::<()>::new();
        state.mark_running();
        time::advance(FIRST_ACTIVITY_TIMEOUT).await;
        assert!(matches!(
            state.next(&mut driver, false, ready(Ok(2))).await.unwrap(),
            TurnEvent::Frame(2)
        ));
        assert!(matches!(
            stop_outcome(pending()).await,
            TurnOutcome::Uncertain
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn steer_is_single_flight_until_expiry_and_unknown_without_settlement() {
        let (send, mut driver) = driver();
        let mut state = TurnLoop::new();
        let (premature, premature_result) = steer();
        send.try_send(premature).ok().unwrap();
        assert!(matches!(
            state.next(&mut driver, true, ready(Ok(()))).await.unwrap(),
            TurnEvent::Frame(())
        ));
        assert_eq!(
            premature_result.await.unwrap(),
            SteerResult::NotIncorporatedNoLateArrival
        );

        state.mark_running();
        let (first, first_result) = steer();
        send.try_send(first).ok().unwrap();
        let TurnEvent::Steer(input, reply) = state
            .next::<()>(&mut driver, true, pending())
            .await
            .unwrap()
        else {
            panic!("expected the first eligible steer");
        };
        state.track_steer(input.input_id, (), reply, steer_deadline());
        let (second, second_result) = steer();
        send.try_send(second).ok().unwrap();
        assert!(matches!(
            state.next(&mut driver, true, ready(Ok(()))).await.unwrap(),
            TurnEvent::Frame(())
        ));
        assert_eq!(
            second_result.await.unwrap(),
            SteerResult::NotIncorporatedNoLateArrival
        );

        time::advance(STEER_TIMEOUT).await;
        let (third, third_result) = steer();
        send.try_send(third).ok().unwrap();
        let TurnEvent::Steer(input, reply) = state
            .next::<()>(&mut driver, true, pending())
            .await
            .unwrap()
        else {
            panic!("an expired steer must release the slot");
        };
        assert_eq!(first_result.await.unwrap(), SteerResult::Unknown);
        state.track_steer(input.input_id, (), reply, steer_deadline());
        let (stop, acknowledged) = oneshot::channel();
        send.try_send(Command::Stop(Some(stop))).ok().unwrap();
        assert!(matches!(
            state
                .next::<()>(&mut driver, true, pending())
                .await
                .unwrap(),
            TurnEvent::Stop
        ));
        acknowledged.await.unwrap();
        drop(state);
        assert_eq!(third_result.await.unwrap(), SteerResult::Unknown);
    }
}
