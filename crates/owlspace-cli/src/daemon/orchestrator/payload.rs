use std::sync::Arc;

use owlspace_types::{
    dispatch::{AutomationInput, DeliveryContext, DeliveryInput, DeliverySkillEntry},
    fleet::DeliveryPurpose,
};
use serde_json::{Value, json};

use crate::{
    daemon::runtime::TurnInput,
    state::{AttemptPlan, skills::MaterializedSkills},
};

use super::lease::Authority;

const CHANNEL_PAGES: usize = 8;

pub(super) struct PreparedInput {
    pub(super) payload: Value,
    pub(super) skill_catalog: Arc<[DeliverySkillEntry]>,
}

pub(super) async fn build_input(
    authority: &Authority,
    plan: &AttemptPlan,
    mut input: DeliveryInput,
    turn_budget: usize,
) -> Option<PreparedInput> {
    // The first page owns context. Keep it out of the budget for primary input
    // and Channel continuation, including when the catalog cannot fit inline.
    let context = match &mut input {
        DeliveryInput::Card(card) if plan.offer.card_id == Some(card.card_id) => {
            card.context.take()
        }
        DeliveryInput::Channel(channel)
            if plan.offer.channel_id == Some(channel.channel_id)
                && plan.offer.thread_epoch == Some(channel.thread_epoch) =>
        {
            let context = channel.context.take();
            // Leave room for fences and the rest of the turn envelope.
            let body_budget = turn_budget - 2048;
            let mut bytes = serde_json::to_vec(channel).ok()?.len();
            for _ in 1..CHANNEL_PAGES {
                let Some(cursor) = channel.omitted_after_seq.filter(|_| bytes < body_budget) else {
                    break;
                };
                let Ok(DeliveryInput::Channel(mut page)) = authority.input(Some(cursor)).await
                else {
                    break;
                };
                if page.channel_id != channel.channel_id
                    || page.thread_epoch != channel.thread_epoch
                    || (page.from_seq, page.to_seq) != (channel.from_seq, channel.to_seq)
                    || page.omitted_after_seq.is_some_and(|next| next <= cursor)
                {
                    return None;
                }
                bytes += serde_json::to_vec(&page.messages).ok()?.len();
                if bytes > body_budget {
                    break;
                }
                channel.messages.append(&mut page.messages);
                channel.omitted_after_seq = page.omitted_after_seq;
            }
            context
        }
        DeliveryInput::Automation(automation)
            if plan.offer.purpose == DeliveryPurpose::Automation =>
        {
            let (run, context) = match automation.as_mut() {
                AutomationInput::Schedule(schedule) => {
                    (schedule.schedule_run_id, &mut schedule.context)
                }
                AutomationInput::Trigger(trigger) => (trigger.trigger_run_id, &mut trigger.context),
            };
            if plan
                .offer
                .automation_run_id
                .is_some_and(|expected| expected != run)
            {
                return None;
            }
            context.take()
        }
        _ => return None,
    };
    with_context(serde_json::to_value(input).ok()?, context)
}

fn with_context(mut payload: Value, context: Option<DeliveryContext>) -> Option<PreparedInput> {
    let skill_catalog = if let Some(mut context) = context {
        let skills = context.skills.take().unwrap_or_default();
        let mut context = serde_json::to_value(context).ok()?;
        if !skills.is_empty() {
            context["skills"] = serde_json::to_value(&skills).ok()?;
        }
        if context.as_object().is_some_and(|fields| !fields.is_empty()) {
            payload["context"] = context;
        }
        Arc::from(skills)
    } else {
        Arc::from([])
    };
    Some(PreparedInput {
        payload,
        skill_catalog,
    })
}

fn drop_context_field(input: &mut Value, field: &str) {
    if let Some(context) = input.get_mut("context").and_then(Value::as_object_mut) {
        context.remove(field);
        if context.is_empty()
            && let Some(input) = input.as_object_mut()
        {
            input.remove("context");
        }
    }
}

fn json_fits(input: &impl serde::Serialize, budget: usize) -> bool {
    serde_json::to_vec(input).is_ok_and(|bytes| bytes.len() <= budget)
}

pub(super) fn fit_turn_input(turn: &mut TurnInput, budget: usize) -> bool {
    for field in ["connectors", "skills", "memory", "instructions", "self"] {
        if json_fits(turn, budget) {
            return true;
        }
        drop_context_field(&mut turn.input, field);
    }
    if json_fits(turn, budget) {
        return true;
    }
    if !turn.skills.is_empty() {
        // Prefer primary input over optional local Skill paths.
        turn.skills = MaterializedSkills::default();
        if json_fits(turn, budget) {
            return true;
        }
    }
    turn.input["kind"] == "channel" && fit_channel_messages(turn, budget).is_some()
}

pub(super) fn channel_needs_input_read(input: &Value) -> bool {
    let reference = |message: &Value| message.is_object() && message.get("body").is_none();
    input["kind"] == "channel"
        && (input["omitted_after_seq"].is_i64()
            || input["trigger_ref"].is_object()
                && !input["messages"].as_array().is_some_and(|rows| {
                    rows.iter()
                        .any(|row| row["id"] == input["trigger_ref"]["id"] && !reference(row))
                })
            || input["messages"]
                .as_array()
                .is_some_and(|messages| messages.iter().any(reference)))
}

fn message_reference(message: &Value) -> Value {
    json!({"id": message["id"], "seq": message["seq"], "revision": message["revision"]})
}

fn fit_channel_messages(turn: &mut TurnInput, budget: usize) -> Option<()> {
    let mut messages = std::mem::take(turn.input["messages"].as_array_mut()?);
    let original_len = messages.len();
    let to = turn.input["to_seq"].as_i64()?;
    // Reserve the cursor at its widest value for any prefix of the claimed range.
    let cursor = turn
        .input
        .as_object_mut()?
        .insert("omitted_after_seq".into(), json!(to));
    let size = |value: &Value| serde_json::to_vec(value).ok().map(|bytes| bytes.len());
    let first_bytes = messages.first().map_or(Some(0), size)?;
    let mut bytes = serde_json::to_vec(turn).ok()?.len();
    if bytes + first_bytes > budget
        && let Some(first) = messages.first_mut()
    {
        *first = message_reference(first);
    }
    let mut retained = 0;
    for message in &messages {
        bytes += size(message)? + usize::from(retained > 0);
        if bytes > budget {
            break;
        }
        retained += 1;
    }
    if original_len > 0 && retained == 0 {
        return None;
    }
    messages.truncate(retained);
    if retained < original_len {
        let after = messages.last()?["seq"].as_i64()?;
        turn.input["omitted_after_seq"] = json!(after);
    } else if let Some(cursor) = cursor {
        turn.input["omitted_after_seq"] = cursor;
    } else {
        turn.input.as_object_mut()?.remove("omitted_after_seq");
    }
    turn.input["messages"] = Value::Array(messages);
    json_fits(turn, budget).then_some(())
}

pub(super) fn incremental(input: &Value) -> Value {
    if input["kind"] != "card" {
        return input.clone();
    }
    json!({"kind": "card", "card_id": input["card_id"], "category": input["category"],
        "revision": input["revision"], "source": input["source"], "triggering_comment": input["triggering_comment"]})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::runtime::NATIVE_TURN_BYTES;
    use uuid::Uuid;

    fn input_for_test(input: PreparedInput) -> TurnInput {
        TurnInput {
            skill_catalog: input.skill_catalog,
            ..TurnInput::fixture(input.payload)
        }
    }

    #[test]
    fn large_catalog_does_not_displace_delivery_input_or_continuation() {
        use owlspace_types::skills::SkillScope;

        let payload =
            json!({"kind":"channel", "messages":[{"content":"message"}], "omitted_after_seq":21});
        let mut turn = input_for_test(
            with_context(
                payload,
                Some(DeliveryContext {
                    self_identity: None,
                    instructions: Some("<instructions>Keep this instruction</instructions>".into()),
                    memory: None,
                    skills: Some(
                        (0..200)
                            .map(|index| DeliverySkillEntry {
                                scope: if index == 199 {
                                    SkillScope::Personal
                                } else {
                                    SkillScope::Workspace
                                },
                                slug: format!("skill-{index}"),
                                digest: "a".repeat(64),
                                description: "技".repeat(1024),
                            })
                            .collect(),
                    ),
                    connectors: Vec::new(),
                }),
            )
            .unwrap(),
        );
        assert!(!json_fits(&turn, NATIVE_TURN_BYTES));
        assert!(fit_turn_input(&mut turn, NATIVE_TURN_BYTES));
        assert!(json_fits(&turn, NATIVE_TURN_BYTES));
        assert_eq!(turn.input["messages"][0]["content"], "message");
        assert_eq!(turn.input["omitted_after_seq"], 21);
        assert_eq!(
            turn.input["context"]["instructions"],
            "<instructions>Keep this instruction</instructions>"
        );
        assert!(turn.input["context"].get("skills").is_none());
        assert_eq!(turn.skill_catalog.len(), 200);
        assert!(turn.has_personal_skills());
    }

    #[test]
    fn connector_only_overflow_keeps_other_context_and_primary_input() {
        let payload = json!({"kind":"card", "card_id":"card", "context": {
            "skills":[{"slug":"skill"}], "memory":{"workspace":{}}, "instructions":"Keep these",
            "connectors":[{"slug":"warehouse", "description":"界".repeat(NATIVE_TURN_BYTES / 3)}]
        }});
        let mut turn = input_for_test(with_context(payload, None).unwrap());
        assert!(!json_fits(&turn, NATIVE_TURN_BYTES));
        assert!(fit_turn_input(&mut turn, NATIVE_TURN_BYTES));
        assert_eq!(
            turn.input,
            json!({"kind":"card", "card_id":"card", "context": {
                "skills":[{"slug":"skill"}], "memory":{"workspace":{}}, "instructions":"Keep these"
            }})
        );
    }

    #[test]
    fn oversized_first_channel_page_keeps_trigger_and_resumes_after_last_retained_message() {
        let message = |seq| json!({"id": Uuid::new_v4(), "seq": seq, "revision": 1, "body": "x".repeat(180 * 1024)});
        let trigger = message(18);
        let payload = json!({
            "kind": "channel", "from_seq": 16, "to_seq": 23,
            "trigger_ref": message_reference(&trigger), "messages": [message(17), trigger, message(20)],
            "omitted_after_seq": 20, "context": { "instructions": "<instructions>notes</instructions>" },
        });
        let mut turn = input_for_test(with_context(payload, None).unwrap());
        assert!(fit_turn_input(&mut turn, NATIVE_TURN_BYTES));
        assert_eq!(turn.input["trigger_ref"], message_reference(&trigger));
        assert_eq!(turn.input["messages"].as_array().unwrap().len(), 2);
        assert_eq!(turn.input["messages"][0]["seq"], 17);
        assert_eq!(turn.input["omitted_after_seq"], 18);
        assert!(turn.input.get("context").is_none());
    }

    #[test]
    fn oversized_channel_message_can_be_represented_by_its_reference() {
        let message = json!({"id": Uuid::new_v4(), "seq": 19, "revision": 1, "body": "x".repeat(NATIVE_TURN_BYTES)});
        let payload = json!({
            "kind": "channel", "from_seq": 16, "to_seq": 19,
            "trigger_ref": message_reference(&message), "messages": [message],
        });
        let mut turn = input_for_test(with_context(payload, None).unwrap());
        assert!(fit_turn_input(&mut turn, NATIVE_TURN_BYTES));
        assert_eq!(turn.input["trigger_ref"], message_reference(&message));
        assert_eq!(turn.input["messages"][0], message_reference(&message));
        assert!(turn.input.get("omitted_after_seq").is_none());
        assert!(channel_needs_input_read(&turn.input));
    }
}
