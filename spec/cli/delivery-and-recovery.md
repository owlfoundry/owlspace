# Northbound delivery and recovery

A delivery becomes work only after Core grants the Agent a claim. The Task Manager records what it accepted locally and reconciles the exact native invocation if a reply is lost. Track three separate facts: authority to run, evidence of native execution, and the outcome committed by Core.

## Card-bound work coordination

This diagram names coordination milestones, not API states. A work claim moves the Card `ready -> active`; the [Card workflow](../04-kanban-state-machine-and-handoffs.md) owns its later category. Core expiry or abandonment leaves native stop unverified unless the harness supplies separate evidence. Core owns [delivery policy](../05-event-bus-wakeup-and-loop-guard.md#delivery) and the [wire contract](../09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim).

```mermaid
stateDiagram-v2
    state "Core work coordination" as Core {
        [*] --> Reserved
        Reserved --> Offered
        Offered --> Refused: current attempt proves non-acceptance
        Refused --> Offered: bounded same-target retry
        Refused --> Settled: no viable attempt remains
        Offered --> ReceiptAccepted: durable receipt acknowledged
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
    alt Route unavailable or no capacity
        T->>T: Check that no receipt is held
        T-->>G: not_accepted for this attempt
        G-->>C: Forward typed refusal
        C->>C: Settle attempt and retry or fall back by purpose
    else Admitted
        T->>T: Resolve project or allowed greenfield and persist receipt
        T-->>G: Acknowledge durable receipt
        G-->>C: Forward receipt
        T->>C: Claim as target Agent with delivery ID and attempt
        C->>C: Verify frozen route, authorization, applied settings, and fences
        alt Frozen route stale
            C-->>T: routing_stale and superseded delivery
            T->>T: Settle local receipt without launching
            Note over C,T: Fresh routing requires a new delivery, not replay of this receipt
        else Claim confirmed
            C-->>T: Claim generation, run fence, authorized delta
            T->>T: Persist input ID and send intent, then recheck local route
            T->>A: Deliver input to matching native invocation
            A-->>T: Report scoped native phase
            T->>C: Refresh fenced last-known phase
            C-->>G: Publish scoped status invalidation
            G-->>P: Forward scope and sequence only
            P->>C: Read authorized Board and Card status
            par Lease owner renews while claim remains current
                loop As needed until settled or superseded
                    T->>C: Renew current claim with optional phase
                end
            and Execution, control, and settlement
                opt Matching active-work attention or owned stop
                    T->>A: Steer or interrupt the exact active invocation
                    A-->>T: Native incorporation or stop evidence
                end
                alt Disconnect or lost response
                    T->>G: Reconnect using a fresh carrier epoch
                    T->>C: Reconcile the same delivery attempt as Agent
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
                        Note over C,T: Reconcile the old invocation before reuse
                    end
                end
            end
        end
    end
```

Before receipt, check capacity and `claim_by` and [pin the resolved project](project-workspaces.md#run-in-the-selected-project). Before claim or launch-capable redemption, revalidate that pin against the applied snapshot. After a stale-version response, refresh and check the same pin again; if it is no longer permitted, settle without launch. Bound concurrent invocations and outstanding receipts globally and per runtime, and share slots fairly across profiles. The default supports concurrent runs within those limits, including in the same project.

Serialize admission by stable delivery ID. Acknowledge only after the receipt for that attempt commits. Duplicates return its recorded disposition without another launch. If admission fails without a held receipt, send `not_accepted` for that attempt. Inspect the ledger first if the write outcome is uncertain.

Core closes attempts using `attempt_generation` and `claim_by`. After a restart, a late offer can leave a local receipt for a closed attempt; settle it when Core refuses the claim or redemption. Once Core confirms the old attempt closed without execution authority, a newer attempt can take the same delivery's slot. Do not acknowledge a newer attempt with the old receipt.

Active-work attention can use a bounded control path without taking another execution slot. Persist a separate attention receipt and verify the Card, Agent, frozen route, session, and active work fence after claim and before control. A replacement inherits the work slot only after verifying stop and both required fences. If the match changes, use independent-attention capacity under the current lease or settle without launching.

## Liveness and probes

| Evidence                                                                  | Proves                                              | Does not prove                                            | First action                                                       |
| ------------------------------------------------------------------------- | --------------------------------------------------- | --------------------------------------------------------- | ------------------------------------------------------------------ |
| Gateway pong and current carrier epoch                                    | Machine transport responds                          | Daemon readiness, current claim, or Agent progress        | Reconnect and reconcile on loss                                    |
| Authenticated IPC and daemon generation                                   | Selected local Task Manager responds                | Remote binding or runtime health                          | Inspect local service and profile readiness                        |
| Adapter handshake and verified capabilities                               | The selected installed protocol works for the probe | A specific model invocation is running or stopped         | Check version, profile, and runtime credential                     |
| Matching native invocation, tool/approval observation, and awake progress | Native activity at the observation time             | Current Core authorization or confirmed native quiescence | Inspect typed state before interrupting or replacing               |
| Core database lease, generation, and deadline                             | Current authority for the scoped claim              | Native process exit or third-party side-effect rollback   | Renew or query the same claim; suspend new work if not established |

Use an awake clock for local inactivity and separate it from protocol startup and in-flight tool time. On wake, revalidate the carrier, native identity, and fences before applying pending input. Silence is not exit; verified exit leaves the running state. `status` uses local observations and explicit `doctor --probe` uses bounded active checks. An idle healthy daemon does not send Core heartbeats; Gateway-local ping/pong and existing binding invalidations are sufficient outside active leases.

Publish only bounded [northbound observations](../09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) at meaningful changes or while renewing an active claim. In particular, session creation or input submission is not `running` proof; native phase and current Core claim remain independent. Reconnect reestablishes the carrier and refreshes current evidence without replaying uncertain input. Browser freshness can degrade without a Core request.

## Failure-to-action matrix

Persist receipts by `(workspace_id, delivery_id, attempt_generation)` within the profile. Record timing, selected Agent, pinned local resolution, and the disposition. Report a path-free `greenfield_fallback` on the execution observation when applicable. Track invocation and send intent by stable delivery ID across attempts so a retry cannot launch it twice. Repeated offers preserve the original claim deadline. The adapter that confirms a claim owns renewal and settlement under its Agent identity; when it cannot establish authority, it stops queuing new input and OwlSpace writes. Before any side-effecting input or launch, persist the confirmed claim, exact input ID, and send intent. Bootstrap has no work input or authority.

| Evidence                           | Next action                                                                                                                               |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| `project_unmapped`                 | Under `fail_unmapped`, refuse before receipt and direct the operator to repair the mapping. The default policy admits greenfield instead. |
| `receipt_persisted`                | Acknowledge the valid attempt; acquire its claim before launch.                                                                           |
| `claim_unknown`                    | Query the same logical claim; proceed only when Core confirms authority.                                                                  |
| `invocation_uncertain`             | Inspect the exact input. Resend only with proven non-send and no late arrival, or durable same-ID deduplication.                          |
| `clarification_or_approval_denied` | Follow [non-blocking clarification](runtime-adapters.md#non-blocking-clarification-and-approval) under the current authority.             |
| `stop_unknown`                     | Reconcile the exact invocation. Offer human Abandon/Fence for an active work claim; do not reuse the unresolved session.                  |
| `terminal_unreported`              | Replay the typed result with the same operation ID or reconcile its commit.                                                               |
| `lease_expired`                    | Stop new input and writes, reconcile the old invocation, and let Core settle the expired lease.                                           |

Store unsent reports in a durable, secret-free `terminal_report_queue` associated with the ledger. Persist only typed outcomes, correlation IDs, and stable operation identity; obtain credentials from the active store. A stale result settles the local report as superseded and cannot change its successor. Exit zero or a native terminal event cannot fabricate Card success. Prune settled history after its replay window. If unresolved evidence exhausts local bounds, refuse new admissions rather than lose required evidence.

## Stop and fresh rebuild

Target the exact invocation. For an attached server, use only its exact session/run cancellation and verify quiescence through the scoped native protocol; never kill the shared server or desktop. For an owned subprocess, request a bounded graceful stop and escalate only within the verified owned POSIX process group or Windows Job Object if necessary. Verify non-start or native write quiescence, including owned children and background tools. Never kill by executable name or bare PID. An RPC ACK, lost relay, or leader exit with unknown children yields `stop_unknown` when related execution can continue. Keep uncertain-stop evidence on the invocation. Block replay or replacement of that invocation, not other eligible runs in the same project. Core fencing cannot undo external effects.

An unusable or poisoned session rebuilds under the [shared isolation rules](../07-daemon-and-agent-integrations.md#card-thread-binding-and-active-updates) from bounded authorized Card state. Verify the old invocation cannot still write, revalidate the directory and current Core authority, and use a fresh native thread. A generic resume command does not establish those prerequisites.
