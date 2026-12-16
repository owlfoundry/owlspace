use std::{
    collections::BTreeMap,
    io,
    sync::{LazyLock, Mutex},
};

use tokio::sync::oneshot;
use uuid::Uuid;

use crate::daemon::ipc::DeliveryInputFetched;

use super::PinnedTurn;

type Notices = BTreeMap<Uuid, (DeliveryInputFetched, oneshot::Sender<()>)>;
static NOTICES: LazyLock<Mutex<Notices>> = LazyLock::new(|| Mutex::new(BTreeMap::new()));

pub(in crate::daemon) fn observed_fetch(fence: &DeliveryInputFetched) -> bool {
    let Ok(mut notices) = NOTICES.lock() else {
        return false;
    };
    let Some(id) = notices
        .iter()
        .find_map(|(id, (expected, _))| (expected == fence).then_some(*id))
    else {
        return false;
    };
    notices
        .remove(&id)
        .is_some_and(|(_, notice)| notice.send(()).is_ok())
}

pub(in crate::daemon) struct FetchNotice(Uuid);

impl FetchNotice {
    pub(super) fn register(turn: &PinnedTurn) -> io::Result<(Self, oneshot::Receiver<()>)> {
        Self::register_fence(turn.invocation.id, &turn.fetched)
    }

    pub(in crate::daemon) fn register_fence(
        id: Uuid,
        expected: &DeliveryInputFetched,
    ) -> io::Result<(Self, oneshot::Receiver<()>)> {
        let (tx, rx) = oneshot::channel();
        let mut notices = NOTICES.lock().map_err(|_| io::ErrorKind::Other)?;
        if notices.values().any(|(fence, _)| fence == expected) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        notices.insert(id, (expected.clone(), tx));
        Ok((Self(id), rx))
    }
}

impl Drop for FetchNotice {
    fn drop(&mut self) {
        if let Ok(mut notices) = NOTICES.lock() {
            notices.remove(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{DeliveryInputFetched, FetchNotice, Uuid, observed_fetch};

    #[test]
    fn adoption_requires_exact_live_fence_and_is_consumed_once() {
        let expected = DeliveryInputFetched {
            alias: "test".parse().unwrap(),
            installation_id: Uuid::new_v4(),
            workspace_id: Uuid::new_v4(),
            agent_id: Uuid::new_v4(),
            delivery_id: Uuid::new_v4(),
            attempt_generation: 1,
            claim_generation: Uuid::new_v4(),
            carrier_epoch: 2,
        };
        let (_notice, mut rx) = FetchNotice::register_fence(Uuid::new_v4(), &expected).unwrap();
        let mut wrong = expected.clone();
        wrong.carrier_epoch += 1;
        assert!(!observed_fetch(&wrong));
        assert!(observed_fetch(&expected));
        assert_eq!(rx.try_recv(), Ok(()));
        assert!(!observed_fetch(&expected));
    }
}
