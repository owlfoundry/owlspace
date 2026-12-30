# Northbound delivery and recovery

A delivery becomes work only after Core grants the Agent a claim. The Task Manager records what it accepted locally and reconciles the exact native invocation if a reply is lost. Track three separate facts: authority to run, evidence of native execution, and the outcome committed by Core.

## Card-bound work coordination

This diagram names coordination milestones, not API states. A work claim moves the Card `ready -> active`; the [Card workflow](../04-kanban-state-machine-and-handoffs.md) owns its later category. Core expiry or a normal move that closes the claim leaves native stop unverified unless the harness supplies separate evidence. Core owns [delivery policy](../05-event-bus-wakeup-and-loop-guard.md#delivery) and the [wire contract](../09-http-ws-cli-and-mcp-contracts.md#agent-wakeup-and-claim).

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
        ClaimHeld --> Settled: authorized outcome or workflow move
        ClaimHeld --> Expired: lease expires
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

| Purpose      | Scope                                                             | Admission and lease                                                            | Terminal outcome                                                              |
| ------------ | ----------------------------------------------------------------- | ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------- |
| `work`       | Eligible Card, selected Agent                                     | Work claim with renewable lease and `run_fence`                                | Authorized workflow result, expiry, or supersession                           |
| `attention`  | Authorized input on a Card or Channel (including a DM)            | Separate renewable attention lease; active Card steer preserves the work claim | Settle incorporation or independent attention result; failure is non-blocking |
| `automation` | Schedule/trigger with authorized input and optional Board or Card | Renewable lease on the selected run                                            | Success, failure, or supersession; Core records firing-time skips             |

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
        C->>C: Settle attempt and apply same-target delivery policy
    else Admitted
        T->>T: Resolve folder keys, pin workspace, and persist receipt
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
            A-->>T: Report scoped native state
            T->>C: Refresh fenced Agent task observation
            C-->>G: Publish scoped status invalidation
            G-->>P: Forward scope and sequence only
            P->>C: Read authorized Board and Card status
            par Lease owner renews while claim remains current
                loop As needed until settled or superseded
                    T->>C: Renew current claim with optional observation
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
                else Work claim closed by normal Card move
                    P->>C: Move Card using its current revision
                    C->>C: Close claim and fence old writes
                    Note over C,T: Reconcile the old invocation before reusing its thread
                end
            end
        end
    end
```

Before receipt, check capacity and `claim_by` and [resolve the offered folder keys and pin the workspace](project-workspaces.md#resolve-and-pin-a-workspace). Revalidate the pin before claim and launch. A rejected binding version requires a fresh binding snapshot; a rejected folders revision requires a new offer. Refuse an invalid pin even after receipt, before claim, using the original attempt and folders revision. Bound concurrent invocations and outstanding receipts globally and per runtime, and share slots fairly across profiles. The default supports concurrent runs within those limits, including in the same pinned workspace.

Serialize admission by stable delivery ID. Acknowledge only after the receipt for that attempt commits. Duplicates return its recorded disposition without another launch. If admission fails without a held receipt, send `not_accepted` for that attempt. Inspect the ledger first if the write outcome is uncertain.

Core closes attempts using `attempt_generation` and `claim_by`. After a restart, a late offer can leave a local receipt for a closed attempt; settle it when Core refuses the claim. Once Core confirms the old attempt closed without execution authority, a newer attempt can take the same delivery's slot. Do not acknowledge a newer attempt with the old receipt.

Active-work attention can use a bounded control path without taking another execution slot. Persist a separate attention receipt and verify the Card, Agent, frozen route, session, and active work fence after claim and before control. A replacement inherits the work slot only after verifying stop and the work fence. Include the delta only under its current attention fence. If the match changes, use independent-attention capacity under the current lease or settle without launching.

For [Channel and DM turns](../07-daemon-and-agent-integrations.md#channel-and-dm-turns), the receipt ledger matches input to its Channel and thread epoch. Serialize admission for the Channel and Agent separately from the per-delivery receipt fence.

After [account suspension](../03-identity-permissions-and-privacy.md#account-suspension-and-restoration), stop old input, launches, renewals, and fenced writes when Core rejects the attempt or carrier. Verify the exact local invocation stopped before treating its execution slot as recovered. Core's committed denial and permanent fence invalidation do not confirm external stop or undo already-started actions. Restoration and profile reload establish fresh carrier authority only; a saved receipt, attempt, or claim from before suspension cannot replay as new work.

## Liveness and probes

| Evidence                                                                  | Proves                                              | Does not prove                                            | First action                                                       |
| ------------------------------------------------------------------------- | --------------------------------------------------- | --------------------------------------------------------- | ------------------------------------------------------------------ |
| Gateway pong and current carrier epoch                                    | Machine transport responds                          | Daemon readiness, current claim, or Agent progress        | Reconnect and reconcile on loss                                    |
| Authenticated IPC and daemon generation                                   | Selected local Task Manager responds                | Remote binding or runtime health                          | Inspect local service and profile readiness                        |
| Adapter handshake and verified capabilities                               | The selected installed protocol works for the probe | A specific model invocation is running or stopped         | Check version, profile, and runtime credential                     |
| Matching native invocation, tool/approval observation, and awake progress | Native activity at the observation time             | Current Core authorization or confirmed native quiescence | Inspect typed state before interrupting or replacing               |
| Core database lease, generation, and deadline                             | Current authority for the scoped claim              | Native process exit or third-party side-effect rollback   | Renew or query the same claim; suspend new work if not established |

Use an awake clock for local inactivity and separate it from protocol startup and in-flight tool time. On wake, revalidate the carrier, native identity, and fences before applying pending input. Silence is not exit; verified exit leaves the running state. `status` uses local observations and explicit `doctor --probe` uses bounded active checks. An idle healthy daemon does not send Core heartbeats; Gateway-local ping/pong and existing binding invalidations are sufficient outside active leases.

The daemon normally attempts claim renewal every 25 seconds. Each delivery API request has a 20-second budget. Keep renewing while an active invocation is silent or a separate attention claim awaits a control result. If renewal cannot be established, reserve time for native cleanup before Core’s lease expires.

Publish only bounded [northbound observations](../09-http-ws-cli-and-mcp-contracts.md#board-agent-and-card-execution-status) at meaningful changes or while renewing an active claim. In particular, session creation or input submission is not `running` proof; native execution and current Core claim remain independent. Reconnect reestablishes the carrier and refreshes current evidence without replaying uncertain input.

## Failure-to-action matrix

Persist receipts by `(workspace_id, delivery_id, attempt_generation)` within the profile. Record timing, selected Agent, pinned local resolution, and the disposition. Track invocation and send intent by stable delivery ID across attempts so a retry cannot launch it twice. Repeated offers preserve the original claim deadline. The adapter that confirms a claim owns renewal and settlement under its Agent identity; when it cannot establish authority, it stops queuing new input and OwlSpace writes. Before any side-effecting input or launch, persist the confirmed claim, exact input ID, and send intent. Bootstrap has no work input or authority.

The receipt ledger and native thread map use schema version 3. Upgrade only after old unresolved claims and uncertain stops are drained. Preserve settled invocation identity; v2 receipt-only attempts can be re-offered by the upgraded Core. Start the v3 thread map empty because a v2 workspace identity cannot be reused as a v3 pin.

| Evidence                           | Next action                                                                                                                   |
| ---------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `receipt_persisted`                | Acknowledge the valid attempt; acquire its claim before launch.                                                               |
| `claim_unknown`                    | Query the same logical claim; proceed only when Core confirms authority.                                                      |
| `invocation_uncertain`             | Inspect the exact input. Resend only with proven non-send and no late arrival, or durable same-ID deduplication.              |
| `clarification_or_approval_denied` | Follow [non-blocking clarification](runtime-adapters.md#non-blocking-clarification-and-approval) under the current authority. |
| `stop_unknown`                     | Reconcile the exact invocation. An authorized Card move can fence the old claim; do not reuse its unresolved session.         |
| `terminal_unreported`              | Replay the typed result with the same operation ID or reconcile its commit.                                                   |
| `lease_expired`                    | Stop new input and writes, reconcile the old invocation, and let Core settle the expired lease.                               |

Store unsent reports in a durable, secret-free `terminal_report_queue` associated with the ledger. Persist only typed outcomes, correlation IDs, and stable operation identity; obtain credentials from the active store. A stale result settles the local report as superseded and cannot change its successor. Exit zero or a native terminal event cannot fabricate Card success. Retain settled attempts for a 24-hour replay window. Each profile admits at most 128 unresolved attempts; refuse new admissions at the limit and keep reconciling existing attempts. Retention never removes unresolved attempts or pending terminal outcomes.

## Stop and fresh rebuild

Target the exact invocation in the owned runtime. Request a bounded graceful stop and escalate only within the verified owned POSIX process group or Windows Job Object if necessary. Verify non-start or native write quiescence, including owned children and background tools. Never kill by executable name or bare PID. An RPC ACK, lost relay, or leader exit with unknown children yields `stop_unknown` when related execution can continue. Keep uncertain-stop evidence on the invocation. Block replay or replacement of that invocation, not other eligible runs in the same workspace. Core fencing cannot undo external effects.

On POSIX, the daemon keeps the original group leader unreaped through signal escalation, checks that the owned group is gone, and drains both the transport and a separate inherited writer descriptor. A background child that leaves the group but retains that descriptor blocks quiescence even after redirecting its standard streams. POSIX group ownership does not contain writers that explicitly discard the descriptor or forward work to another service; an adapter needs separate evidence for such writers.

An unusable or poisoned session rebuilds under the [thread binding rules](../07-daemon-and-agent-integrations.md#native-thread-bindings) from bounded authorized scope input. Verify the old invocation cannot still write, revalidate the directory and current Core authority, and use a fresh native thread. A generic resume command does not establish those prerequisites.
