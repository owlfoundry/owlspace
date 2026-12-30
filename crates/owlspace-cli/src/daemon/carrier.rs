use std::time::Duration;

use owlspace_client::{ClientError, MachineClient, MachineWsEvent, MachineWsStream};
use owlspace_types::ws::{GatewayMachineFrame, MachineWsFrame, WakeupOffer};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{self, Instant},
};
use uuid::Uuid;

use super::profile::{Applied, Refresh};

const KEEPALIVE: Duration = Duration::from_secs(25);
const WRITE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub(super) struct Carrier {
    pub machine: MachineClient,
    pub machine_id: Uuid,
    pub generation: Uuid,
    pub refresh: watch::Sender<Refresh>,
    pub applied: watch::Receiver<Applied>,
    pub revoked: watch::Sender<bool>,
    pub offers: mpsc::Sender<Offer>,
}

#[derive(Clone)]
pub(super) struct CarrierLink {
    pub epoch: i64,
    pub replies: mpsc::Sender<Reply>,
}

#[cfg(test)]
pub(super) fn test_link(
    epoch: i64,
) -> (
    watch::Sender<Option<CarrierLink>>,
    watch::Receiver<Option<CarrierLink>>,
) {
    let (replies, _) = mpsc::channel(1);
    watch::channel(Some(CarrierLink { epoch, replies }))
}

pub(super) struct Offer {
    pub envelope: Box<WakeupOffer>,
    pub epoch: i64,
    // Replies can only reach the connection on which this offer arrived.
    pub reply: mpsc::Sender<Reply>,
}

pub(super) struct Reply {
    pub frame: MachineWsFrame,
    pub written: Option<oneshot::Sender<bool>>,
}

pub(super) fn unauthorized(error: &ClientError) -> bool {
    matches!(error, ClientError::Auth(status) if status.as_u16() == 401)
}

impl Carrier {
    pub(super) async fn run(mut self, workspace: Uuid, status: watch::Sender<Option<CarrierLink>>) {
        let mut backoff = Duration::from_secs(1);
        loop {
            match self.machine.connect_ws(workspace, self.generation).await {
                Ok((mut stream, epoch)) => {
                    let opened = Instant::now();
                    self.connected(&mut stream, workspace, epoch, &status).await;
                    status.send_replace(None);
                    // Immediate disconnects must not create a reconnect storm.
                    if opened.elapsed() >= KEEPALIVE {
                        backoff = Duration::from_secs(1);
                    }
                    let _ = time::timeout(WRITE_TIMEOUT, stream.close()).await;
                    Refresh::trigger(&self.refresh, None);
                }
                Err(error) if unauthorized(&error) => {
                    self.revoked.send_replace(true);
                    return;
                }
                Err(ClientError::Auth(status)) if status.as_u16() == 403 => {
                    // Keep the attachment until the authoritative snapshot removes it.
                    Refresh::trigger(&self.refresh, None);
                }
                Err(_) => (),
            }
            time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_BACKOFF);
        }
    }

    async fn connected(
        &mut self,
        stream: &mut MachineWsStream,
        workspace: Uuid,
        epoch: i64,
        status: &watch::Sender<Option<CarrierLink>>,
    ) {
        let mut pending = None::<i64>;
        let (reply, mut receipts) = mpsc::channel(32);
        // Read again after the carrier responds to its local keepalive. The Worker
        // can answer while ws_open is pending; Core schedules a durable invalidation
        // on ws_open if it observed a newer version in that interval.
        if !matches!(
            time::timeout(WRITE_TIMEOUT, stream.ping_gateway()).await,
            Ok(Ok(()))
        ) {
            return;
        }
        let mut first_pong = true;
        let mut initial = None::<u64>;
        let mut heartbeat = time::interval_at(Instant::now() + KEEPALIVE, KEEPALIVE);
        heartbeat.set_missed_tick_behavior(time::MissedTickBehavior::Delay);
        let mut awaiting_pong = true;
        loop {
            let applied = *self.applied.borrow_and_update();
            if let Some(version) = applied.version {
                let init_ack = initial.is_some_and(|ticket| applied.ticket >= ticket);
                if init_ack || pending.is_some_and(|requested| requested <= version) {
                    if !send(
                        stream,
                        &MachineWsFrame::BindingAck {
                            binding_version: version,
                        },
                    )
                    .await
                    {
                        break;
                    }
                    if init_ack {
                        initial = None;
                    }
                    pending = pending.filter(|requested| *requested > version);
                }
            }
            tokio::select! {
                frame = stream.receive_event() => match frame {
                    Ok(Some(MachineWsEvent::GatewayPong)) => {
                        awaiting_pong = false;
                        if first_pong {
                            first_pong = false;
                            status.send_replace(Some(CarrierLink { epoch, replies: reply.clone() }));
                            initial = Some(Refresh::on_connect(&self.refresh));
                        }
                    }
                    Ok(Some(MachineWsEvent::Frame(GatewayMachineFrame::BindingsChanged { binding_version }))) => {
                        if binding_version < 0 { break; }
                        if applied.version.is_some_and(|version| binding_version <= version) {
                            if !send(stream, &MachineWsFrame::BindingAck { binding_version }).await { break; }
                        } else {
                            pending = Some(pending.map_or(binding_version, |v| v.max(binding_version)));
                            Refresh::trigger(&self.refresh, Some(binding_version));
                        }
                    }
                    Ok(Some(MachineWsEvent::Frame(GatewayMachineFrame::Wakeup(offer)))) => {
                        if offer.workspace_id != workspace || offer.machine_id != self.machine_id || offer.attempt_generation <= 0 {
                            continue;
                        }
                        // If admission is backlogged, reconnect without asserting non-acceptance:
                        // only the ledger owner can know whether this attempt has a receipt.
                        if self.offers.try_send(Offer { envelope: offer, epoch, reply: reply.clone() }).is_err() { break; }
                    }
                    _ => break,
                },
                frame = receipts.recv() => {
                    if let Some(Reply { frame, written }) = frame {
                        let sent = send(stream, &frame).await;
                        if let Some(written) = written { let _ = written.send(sent); }
                        if !sent { break; }
                    }
                },
                result = self.applied.changed() => if result.is_err() { break; },
                _ = heartbeat.tick() => {
                    if awaiting_pong || !matches!(time::timeout(WRITE_TIMEOUT, stream.ping_gateway()).await, Ok(Ok(()))) {
                        break;
                    }
                    awaiting_pong = true;
                }
            }
        }
    }
}

async fn send(stream: &mut MachineWsStream, frame: &MachineWsFrame) -> bool {
    matches!(
        time::timeout(WRITE_TIMEOUT, stream.send(frame)).await,
        Ok(Ok(()))
    )
}
