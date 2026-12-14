use std::time::Duration;

use owlspace_types::dispatch::DeliverySkillEntry;
use tokio::time;

use crate::state::{
    StateResult,
    integrations::AgentIntegration,
    skills::{MaterializedSkills, SkillSource},
};

const SKILL_SYNC: Duration = Duration::from_secs(30);

pub(super) async fn launch(
    integration: &AgentIntegration<'_>,
    skills: &[DeliverySkillEntry],
    source: impl FnOnce() -> StateResult<SkillSource>,
) -> MaterializedSkills {
    if skills.is_empty() {
        return MaterializedSkills::default();
    }
    match time::timeout(SKILL_SYNC, integration.delivery_skills(skills, source)).await {
        Ok(Ok(dirs)) => dirs,
        result => {
            let reason = match result {
                Ok(Err(error)) => error.to_string(),
                _ => "timeout".into(),
            };
            eprintln!(
                "owlspace daemon: local Skill sync failed ({reason}); continuing without local Skills"
            );
            MaterializedSkills::default()
        }
    }
}
