# Northbound delivery and recovery

The Local Task Manager connects to the Server over the Machine carrier and coordinates claims through the Agent API. Observe three independent axes: Core delivery and lease state, native invocation state, and the committed business outcome. Socket write, durable receipt, claim, input incorporation, native exit, and Core settlement are different evidence. The Task Manager maintains a local ledger, not another Card state machine. Core owns [delivery policy](../05-event-bus-wakeup-and-loop-guard.md#delivery) and the [wire contract](../09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim).

## Card-bound work coordination

This diagram names coordination milestones, not API states. A work claim moves the Card `ready -> active`; the [Card workflow](../04-kanban-state-machine-and-handoffs.md) owns its later category. The right-hand state machine has no transition from Core abandonment or expiry to native stop.

```mermaid
stateDiagram-v2
    state "Core work coordination" as Core {
        [*] --> Reserved
        Reserved --> Offered
        Offered --> Refused: current attempt proves non-acceptance
        Refused --> Offered: bounded same-target retry
        Refused --> Settled: no viable attempt remains
        Offered --> ReceiptAccepted: durable custody acknowledged
        Offered --> ClaimHeld: claim after local receipt when receipt ACK is delayed
        Offered --> Expired: claim deadline
        Offered --> Settled: route superseded
        ReceiptAccepted --> ClaimHeld: authorized claim
        ReceiptAccepted --> Expired: claim deadline
        ClaimHeld --> ClaimHeld: renew under current fence
        ClaimHeld --> Settled: authorized outcome or gate supersession
        ClaimHeld --> Expired: lease expires
        ClaimHeld --> Abandoned: human BFF fences work
    }
    state "Native invocation evidence" as Native {
        [*] --> NotStarted
        NotStarted --> InputUncertain: send cannot be reconciled yet
        NotStarted --> Running: matching invocation observed
        NotStarted --> Stopped: matching invocation already terminal and quiescent
        InputUncertain --> Running: stable input found
        InputUncertain --> NotStarted: non-send proved
        InputUncertain --> StopUnknown: stop requested without proof
        Running --> StopUnknown: stop requested without proof
        Running --> Stopped: write quiescence verified
        StopUnknown --> Stopped: later verification
    }
```

| Purpose        | Scope                                                             | Admission and lease                                                              | Terminal outcome                                                                |
| -------------- | ----------------------------------------------------------------- | -------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| `work`         | Eligible Card, selected Agent                                     | Work claim with renewable lease and `run_fence`                                  | Authorized workflow result, gate, expiry, supersession, or explicit abandonment |
| `attention`    | Bounded delta on a Card, optionally gated                         | Separate renewable attention lease; active steer does not replace the work claim | Settle incorporation or independent attention result; failure is non-blocking   |
| `automation`   | Schedule/trigger with authorized input and optional Board or Card | Renewable lease on the selected run and candidate                                | Success, failure, or supersession; only Core accounts for skips and fallback    |
| `notification` | Delegated alert reference                                         | Redeem under its one-time authority; no work claim or work lease                 | Record forwarding disposition separately from Card workflow                     |

## Admission through settlement

```mermaid
sequenceDiagram
    participant P as PWA
    participant C as Core
    participant G as Gateway
    participant T as Task Manager
    participant A as Agent adapter / CLI
    P->>C: Dispatch eligible Card
    C->>C: Reserve delivery and freeze logical route
    C->>G: Offer delivery at current epoch
    G->>T: Write Machine wakeup
    G-->>C: Socket write observation only
    alt Route unavailable or no slot and directory custody
        T->>T: Verify no receipt and persist refusal proof
        T-->>G: not_accepted for this attempt
        G-->>C: Forward typed refusal
        C->>C: Apply bounded same-target retry or settle
    else Admitted
        T->>T: Reserve slot and directory, then persist receipt
        T-->>G: Acknowledge durable receipt
        G-->>C: Forward receipt
        T->>C: Claim as target Agent using delivery ID
        C->>C: Verify frozen route, authorization, and fences
        alt Frozen route stale
            C-->>T: routing_stale and superseded delivery
            T->>T: Verify non-start and release custody
            Note over C,T: Fresh routing requires a new delivery, not replay of this receipt
        else Claim confirmed
            C-->>T: Claim generation, run fence, authorized delta
            T->>T: Persist input ID and send intent, then recheck local route
            T->>A: Deliver input to matching native invocation
            A-->>T: Report scoped native phase
            T->>C: Send decisive fenced phase change
            C-->>G: Publish scoped status invalidation
            G-->>P: Forward scope and sequence only
            P->>C: Read authorized Board and Card status
            par Lease owner renews while claim remains current
                loop As needed until settled or superseded
                    T->>C: Renew current claim with optional phase
                end
            and Execution, control, and settlement
                opt Matching active-work attention or owned stop
                    T->>A: Steer or interrupt under existing custody
                    A-->>T: Native incorporation or stop evidence
                end
                alt Disconnect or lost response
                    T->>G: Reconnect using a fresh carrier epoch
                    T->>C: Reconcile the same delivery and claim as Agent
                    T->>A: Inspect stable native input ID before replay
                else Matching native disposition observed
                    A-->>T: Native outcome and stop evidence
                end
                alt Terminal result to report
                    T->>T: Persist typed terminal report
                    T->>C: Complete or fail using stable operation ID
                    C-->>T: Committed disposition or stale fence
                else Claim remains active and stop is unverified
                    opt Authorized human abandons the claim
                        P->>C: Step-up and confirm Abandon/Fence
                        C->>C: End Core authority and require explicit redispatch
                        Note over C,T: Retain directory custody until verified quiescent
                    end
                end
            end
        end
    end
```

Bound the receipt store, outstanding accepted work, and concurrent invocations. Default to one managed foreground invocation across profiles; allow a global cap and lower per-runtime caps. Share available slots fairly across profiles. For managed turns, admission also requires [exclusive directory custody](project-workspaces.md#exclusive-directory-custody) and enough time to obtain the claim before `claim_by`. A bounded control path admits both live steer and interrupt-and-resume attention without another work slot. Acquire a bounded reference to the existing custody only when Card, Agent, frozen route, directory identity, and active work fence match. Persist an independent attention receipt and recheck the match after attention claim and before control. Interrupt-and-resume transfers slot and custody to a replacement only after the prior writer is verified stopped and both required fences remain current. A route mismatch never inherits custody. If the match changes or the work claim ends, re-admit under ordinary independent-attention capacity and custody checks while authorized, or settle without launching; do not send a refusal for an accepted receipt.

For a routing refusal, during saturation, or during drain, publish `not_accepted` only if serialized admission establishes that the attempt has no durable receipt and cannot subsequently accept it, including after restart. Keep a bounded refusal marker for the attempt replay window where necessary. Duplicate held deliveries return their current disposition. A failed local write permits refusal only if absence is established; if commit is uncertain, inspect the ledger first. Core's fallback rules distinguish a same-attempt refusal from an earlier uncertain offer.

## Liveness and probes

| Evidence                                                                  | Proves                                              | Does not prove                                               | First action                                                       |
| ------------------------------------------------------------------------- | --------------------------------------------------- | ------------------------------------------------------------ | ------------------------------------------------------------------ |
| Gateway pong and current carrier epoch                                    | Machine transport responds                          | Daemon readiness, current claim, or Agent progress           | Reconnect and reconcile on loss                                    |
| Authenticated IPC and daemon generation                                   | Selected local Task Manager responds                | Remote binding or runtime health                             | Inspect local service and profile readiness                        |
| Adapter handshake and verified capabilities                               | The selected installed protocol works for the probe | A specific model invocation is running or stopped            | Check version, profile, and runtime credential                     |
| Matching native invocation, tool/approval observation, and awake progress | Native activity at the observation time             | Current Core authorization or confirmed directory quiescence | Inspect typed state before interrupting or replacing               |
| Core database lease, generation, and deadline                             | Current authority for the scoped claim              | Native process exit or third-party side-effect rollback      | Renew or query the same claim; suspend new work if not established |

Use an awake clock for local inactivity and separate it from protocol startup and in-flight tool time. On wake, revalidate the carrier, native identity, and fences before applying pending input. Silence is not exit; verified exit leaves the running state. `status` uses local observations and explicit `doctor --probe` uses bounded active checks. An idle healthy daemon does not send Core heartbeats; Gateway-local ping/pong and existing binding invalidations are sufficient outside active leases.

Publish only bounded [northbound observations](../09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) at meaningful changes or while renewing an active claim. In particular, session creation or input submission is not `running` proof; native phase and current Core claim remain independent. Reconnect reestablishes the carrier and refreshes current evidence without replaying uncertain input. Browser freshness can degrade without a Core request.

## Failure-to-action matrix

Persist the receipt per profile by Workspace and stable delivery ID, with attempt, original timing, selected Agent, route custody, and durable transitions. Replays preserve first receipt and deadline and do not start a second invocation. The adapter that confirms a claim owns renewal and settlement under its Agent identity; when it cannot establish authority, it stops queuing new input and OwlSpace writes. Before any side-effecting input or launch, persist the confirmed claim, exact input ID, and send intent. Bootstrap has no work input or authority.

| Observation                        | Recorded by                  | Verification and permitted replay                                                                                                            | Lease and directory disposition                                                       |
| ---------------------------------- | ---------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| `directory_busy`                   | Task Manager, before receipt | Refuse this attempt; Core may retry or evaluate another candidate under existing rules                                                       | No claim or new custody                                                               |
| `project_unmapped`                 | Task Manager, before receipt | Refuse; operator repairs route or approves a root before new admission                                                                       | No claim or new custody                                                               |
| `receipt_persisted`                | Local ledger                 | ACK current valid attempt only; resume claim acquisition, not launch                                                                         | Hold reserved custody; release on proven non-start once no executable attempt remains |
| `claim_unknown`                    | Claim owner                  | Query same logical claim; retry same request only if Core confirms it remains claimable                                                      | Retain custody; never launch on receipt alone                                         |
| `invocation_uncertain`             | Local ledger and adapter     | Inspect exact input ID; resend only with proven non-send and no late arrival, or durable same-ID deduplication                               | Keep custody while execution is possible                                              |
| `clarification_or_approval_denied` | Adapter and authorized Agent | Deny the local prompt; use the [clarification contract](runtime-adapters.md#non-blocking-clarification-and-approval) under current authority | Hand off, settle, or fence through a gate; release custody only with native proof     |
| `stop_unknown`                     | Adapter and local ledger     | Inspect or stop the exact owned invocation; offer human Abandon/Fence for the active work claim                                              | Fencing does not release directory custody                                            |
| `terminal_unreported`              | Local terminal queue         | Replay the original typed result using the same operation ID or reconcile its commit                                                         | Core settlement is separate from verified native quiescence                           |
| `lease_expired`                    | Core                         | Stop new input/writes, inspect or stop the old invocation; do not resurrect expired authority                                                | Core lease is over; custody remains until verified quiescent                          |

Store unsent reports in a durable, secret-free `terminal_report_queue` associated with the ledger. Persist only typed outcomes, correlation IDs, and stable operation identity; obtain credentials from the active store. A stale result settles the local report as superseded and cannot change its successor. Exit zero or a native terminal event cannot fabricate Card success. Prune settled history after its replay window. If unresolved evidence exhausts local bounds, refuse new admissions rather than lose required evidence.

## Stop and fresh rebuild

Target the exact invocation. For an attached server, use only its exact session/run cancellation and verify quiescence through the scoped native protocol; never kill the shared server or desktop. For an owned subprocess, request a bounded graceful stop and escalate only within the verified owned POSIX process group or Windows Job Object if necessary. Verify non-start or native write quiescence, including owned children and background tools. Never kill by executable name or bare PID. An RPC ACK, lost relay, or leader exit with unknown children yields `stop_unknown` when related execution can continue. [Directory custody](project-workspaces.md#exclusive-directory-custody) survives uncertain native stop; Core fencing cannot undo an external action.

An unusable or poisoned session rebuilds under the [shared isolation rules](../07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates) from bounded authorized Card state. Verify the old invocation cannot still write, revalidate the directory and current Core authority, and use a fresh native thread. A generic resume command does not establish those prerequisites.
