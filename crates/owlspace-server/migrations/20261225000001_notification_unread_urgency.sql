CREATE INDEX notifications_unread_anchor_urgency_idx
    ON notifications (
        organization_id, workspace_id, recipient_account_id, anchor_kind, anchor_id,
        (CASE category WHEN 'needs_action' THEN 4 WHEN 'mention' THEN 3 WHEN 'system' THEN 2 ELSE 1 END) DESC
    ) INCLUDE (category)
    WHERE read_at IS NULL AND archived_at IS NULL AND resolved_at IS NULL;
