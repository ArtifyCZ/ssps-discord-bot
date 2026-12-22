ALTER TABLE authenticated_users ADD COLUMN last_class_id VARCHAR(8) DEFAULT NULL;
ALTER TABLE authenticated_users ADD COLUMN last_class_seen_at TIMESTAMP WITHOUT TIME ZONE DEFAULT NULL;
ALTER TABLE authenticated_users ADD COLUMN school_account_status VARCHAR(16) NOT NULL DEFAULT 'active';
ALTER TABLE authenticated_users ADD COLUMN graduate_override BOOLEAN DEFAULT NULL;

-- Until now, the class was kept only for the users whose school account was readable
UPDATE authenticated_users
SET last_class_id = class_id, last_class_seen_at = (NOW() AT TIME ZONE 'UTC')
WHERE class_id IS NOT NULL;
